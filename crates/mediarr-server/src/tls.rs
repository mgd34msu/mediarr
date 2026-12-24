//! HTTPS: the second socket the application listens on, when the host settings turn it on.
//!
//! The certificate and its key are PEM files the user names in the host settings; they are
//! read through the filesystem gate when the server starts. Handshakes run side by side, each
//! with a time limit, so a client that stalls cannot hold up the others.

// The listening socket for HTTPS, beside the one `serve` binds for HTTP, and the connections
// it accepts. Nothing here connects anywhere.
#![allow(clippy::disallowed_types)]

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use mediarr_core::host::HostSettings;
use mediarr_fs::Fs;
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, PrivateKeyDer};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc;
use tokio_rustls::TlsAcceptor;
use tokio_rustls::server::TlsStream;

/// How long a client has to finish the TLS handshake.
const HANDSHAKE_LIMIT: Duration = Duration::from_secs(15);

/// Reads the certificate and key the settings name and makes the server's TLS configuration.
pub async fn acceptor(fs: &Fs, settings: &HostSettings, password: &str) -> Result<TlsAcceptor, String> {
    let cert_path = std::path::Path::new(settings.ssl_cert_path.trim());
    let key_path = std::path::Path::new(settings.ssl_key_path.trim());
    let cert_pem = fs
        .read(cert_path)
        .await
        .map_err(|e| format!("the certificate {} cannot be read: {e}", cert_path.display()))?;
    let key_pem =
        fs.read(key_path).await.map_err(|e| format!("the key {} cannot be read: {e}", key_path.display()))?;
    let chain: Vec<CertificateDer<'static>> = CertificateDer::pem_slice_iter(&cert_pem)
        .collect::<Result<_, _>>()
        .map_err(|e| format!("the certificate {} is not a PEM certificate: {e}", cert_path.display()))?;
    if chain.is_empty() {
        return Err(format!("{} holds no certificate", cert_path.display()));
    }
    let key = match encrypted_section(&key_pem) {
        Some(body) => {
            if password.is_empty() {
                return Err(format!(
                    "the key {} is encrypted and no password is set for it",
                    key_path.display()
                ));
            }
            decrypt_pkcs8(&body, password.as_bytes())
                .map_err(|e| format!("the key {} cannot be opened: {e}", key_path.display()))?
        }
        None => PrivateKeyDer::from_pem_slice(&key_pem).map_err(|e| {
            format!(
                "the key {} is not a PEM private key (PKCS#8, encrypted PKCS#8, PKCS#1 or SEC1): {e}",
                key_path.display()
            )
        })?,
    };
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let mut config = rustls::ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(|e| format!("TLS cannot be set up: {e}"))?
        .with_no_client_auth()
        .with_single_cert(chain, key)
        .map_err(|e| format!("the certificate and key cannot be used together: {e}"))?;
    // Offer only HTTP/1.1. The program is built without HTTP/2, so offering `h2` here would let
    // a browser agree on a protocol the server cannot then speak, and the connection would be
    // closed with no page shown. The realtime channel is a WebSocket, which runs over HTTP/1.1
    // just as it does on the plain HTTP port.
    config.alpn_protocols = vec![b"http/1.1".to_vec()];
    Ok(TlsAcceptor::from(Arc::new(config)))
}

/// The DER inside an `ENCRYPTED PRIVATE KEY` PEM section, if the file holds one.
fn encrypted_section(pem: &[u8]) -> Option<Vec<u8>> {
    use base64::Engine as _;
    const BEGIN: &str = "-----BEGIN ENCRYPTED PRIVATE KEY-----";
    const END: &str = "-----END ENCRYPTED PRIVATE KEY-----";
    let text = std::str::from_utf8(pem).ok()?;
    let start = text.find(BEGIN)? + BEGIN.len();
    let end = start + text[start..].find(END)?;
    let body: String = text[start..end].chars().filter(|c| !c.is_whitespace()).collect();
    base64::engine::general_purpose::STANDARD.decode(body).ok()
}

/// One DER element: its tag and its contents, and what follows it.
fn der(input: &[u8]) -> Result<(u8, &[u8], &[u8]), String> {
    let malformed = || "the key is not well-formed DER".to_string();
    let (&tag, rest) = input.split_first().ok_or_else(malformed)?;
    let (&first, mut rest) = rest.split_first().ok_or_else(malformed)?;
    let length = if first < 0x80 {
        usize::from(first)
    } else {
        let count = usize::from(first & 0x7f);
        if count == 0 || count > 4 || rest.len() < count {
            return Err(malformed());
        }
        let length = rest[..count].iter().fold(0usize, |n, b| (n << 8) | usize::from(*b));
        rest = &rest[count..];
        length
    };
    if rest.len() < length {
        return Err(malformed());
    }
    Ok((tag, &rest[..length], &rest[length..]))
}

/// The contents of a DER element with this tag, and what follows it.
fn expect(input: &[u8], tag: u8) -> Result<(&[u8], &[u8]), String> {
    let (found, contents, rest) = der(input)?;
    if found != tag {
        return Err("the key is not an encrypted PKCS#8 key".into());
    }
    Ok((contents, rest))
}

const SEQUENCE: u8 = 0x30;
const OID: u8 = 0x06;
const OCTETS: u8 = 0x04;
const INTEGER: u8 = 0x02;
const PBES2: &[u8] = &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x05, 0x0d];
const PBKDF2: &[u8] = &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x05, 0x0c];

/// Opens an encrypted PKCS#8 key (PBES2 with PBKDF2 and AES-CBC, what OpenSSL makes).
fn decrypt_pkcs8(der_bytes: &[u8], password: &[u8]) -> Result<PrivateKeyDer<'static>, String> {
    use aws_lc_rs::cipher::{
        AES_128, AES_192, AES_256, DecryptionContext, PaddedBlockDecryptingKey, UnboundCipherKey,
    };
    use aws_lc_rs::iv::FixedLength;
    use aws_lc_rs::pbkdf2;

    let (info, _) = expect(der_bytes, SEQUENCE)?;
    let (algorithm, rest) = expect(info, SEQUENCE)?;
    let (encrypted, _) = expect(rest, OCTETS)?;
    let (scheme, parameters) = expect(algorithm, OID)?;
    if scheme != PBES2 {
        return Err("only keys encrypted with PBES2 (as OpenSSL makes them) can be opened".into());
    }
    let (parameters, _) = expect(parameters, SEQUENCE)?;
    let (derivation, rest) = expect(parameters, SEQUENCE)?;
    let (encryption, _) = expect(rest, SEQUENCE)?;
    let (kdf, kdf_parameters) = expect(derivation, OID)?;
    if kdf != PBKDF2 {
        return Err("only keys whose password is derived with PBKDF2 can be opened".into());
    }
    let (kdf_parameters, _) = expect(kdf_parameters, SEQUENCE)?;
    let (salt, rest) = expect(kdf_parameters, OCTETS)?;
    let (iterations, mut rest) = expect(rest, INTEGER)?;
    let iterations = iterations.iter().fold(0u64, |n, b| (n << 8) | u64::from(*b));
    let iterations = u32::try_from(iterations)
        .ok()
        .and_then(std::num::NonZeroU32::new)
        .ok_or("the key's iteration count is out of range")?;
    // An optional key length, then an optional PRF; HMAC-SHA1 when none is named.
    if let Ok((_, after)) = expect(rest, INTEGER) {
        rest = after;
    }
    let prf = match expect(rest, SEQUENCE) {
        Ok((prf, _)) => match expect(prf, OID)?.0 {
            [0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x02, last] => *last,
            _ => 0,
        },
        Err(_) => 7,
    };
    let prf = match prf {
        7 => pbkdf2::PBKDF2_HMAC_SHA1,
        9 => pbkdf2::PBKDF2_HMAC_SHA256,
        10 => pbkdf2::PBKDF2_HMAC_SHA384,
        11 => pbkdf2::PBKDF2_HMAC_SHA512,
        _ => return Err("the key's password is derived with a hash that is not supported".into()),
    };
    let (cipher, iv) = expect(encryption, OID)?;
    let (iv, _) = expect(iv, OCTETS)?;
    let (cipher, key_length) = match cipher {
        [0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x01, 0x02] => (&AES_128, 16),
        [0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x01, 0x16] => (&AES_192, 24),
        [0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x01, 0x2a] => (&AES_256, 32),
        _ => return Err("the key is encrypted with a cipher other than AES-CBC".into()),
    };
    let iv: [u8; 16] = iv.try_into().map_err(|_| "the key's IV is not 16 bytes".to_string())?;
    let mut secret = vec![0u8; key_length];
    pbkdf2::derive(prf, iterations, salt, password, &mut secret);
    let key = UnboundCipherKey::new(cipher, &secret).map_err(|_| "the key cannot be derived".to_string())?;
    let decrypting =
        PaddedBlockDecryptingKey::cbc_pkcs7(key).map_err(|_| "the key cannot be derived".to_string())?;
    let mut data = encrypted.to_vec();
    let plain = decrypting
        .decrypt(&mut data, DecryptionContext::Iv128(FixedLength::from(iv)))
        .map_err(|_| "the password is wrong".to_string())?;
    // What comes out is a PKCS#8 key: a sequence.
    expect(plain, SEQUENCE).map_err(|_| "the password is wrong".to_string())?;
    Ok(PrivateKeyDer::Pkcs8(plain.to_vec().into()))
}

/// Accepted HTTPS connections, handshake done.
#[derive(Debug)]
pub struct TlsListener {
    ready: mpsc::Receiver<(TlsStream<TcpStream>, SocketAddr)>,
    local: SocketAddr,
}

impl TlsListener {
    /// Listens on `address`. Connections are accepted and their handshakes made in the
    /// background from now on.
    pub async fn bind(address: SocketAddr, acceptor: TlsAcceptor) -> std::io::Result<Self> {
        let tcp = TcpListener::bind(address).await?;
        let local = tcp.local_addr()?;
        let (sender, ready) = mpsc::channel(64);
        tokio::spawn(async move {
            loop {
                let (stream, peer) = match tcp.accept().await {
                    Ok(accepted) => accepted,
                    Err(error) => {
                        // Out of file handles and the like: wait a moment and go on.
                        tracing::debug!(%error, "an HTTPS connection could not be accepted");
                        tokio::time::sleep(Duration::from_millis(100)).await;
                        continue;
                    }
                };
                let (acceptor, handshake_sender) = (acceptor.clone(), sender.clone());
                tokio::spawn(async move {
                    let sender = handshake_sender;
                    match tokio::time::timeout(HANDSHAKE_LIMIT, acceptor.accept(stream)).await {
                        Ok(Ok(tls)) => {
                            let _ = sender.send((tls, peer)).await;
                        }
                        Ok(Err(error)) => tracing::debug!(%peer, %error, "a TLS handshake failed"),
                        Err(_) => tracing::debug!(%peer, "a TLS handshake took too long"),
                    }
                });
                if sender.is_closed() {
                    return;
                }
            }
        });
        Ok(Self { ready, local })
    }
}

impl axum::serve::Listener for TlsListener {
    type Io = TlsStream<TcpStream>;
    type Addr = SocketAddr;

    async fn accept(&mut self) -> (Self::Io, Self::Addr) {
        match self.ready.recv().await {
            Some(accepted) => accepted,
            // The accepting task is gone; no connection will come any more.
            None => std::future::pending().await,
        }
    }

    fn local_addr(&self) -> std::io::Result<Self::Addr> {
        Ok(self.local)
    }
}

/// The address an HTTPS connection comes from, as handlers find it in the request.
#[derive(Debug, Clone, Copy)]
pub struct TlsPeer(pub SocketAddr);

impl axum::extract::connect_info::Connected<axum::serve::IncomingStream<'_, TlsListener>> for TlsPeer {
    fn connect_info(stream: axum::serve::IncomingStream<'_, TlsListener>) -> Self {
        TlsPeer(*stream.remote_addr())
    }
}
