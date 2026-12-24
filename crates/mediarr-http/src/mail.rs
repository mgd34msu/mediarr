//! Sending a message by SMTP, through the same gate as every other outbound request.
//!
//! The destination is judged as an HTTP `POST` to the same host and port would be: refused in
//! safe mode unless the host is registered, refused for guarded hosts and for hosts that
//! belong to the Servarr projects, and written to the audit log before anything is sent. The
//! connection then goes to the addresses the policy resolved, never to a second lookup.
//!
//! Certificates are checked as for HTTPS: against the system's authorities, and not at all
//! where the application's certificate validation setting says so.
//!
//! The protocol is spoken here: `EHLO`, `STARTTLS` (or TLS from the first byte on port 465),
//! `AUTH PLAIN` or `AUTH LOGIN`, `MAIL FROM`, one `RCPT TO` for every recipient (to, cc and
//! bcc), `DATA` with dot-stuffing, `QUIT`. A message is `multipart/alternative` with a plain
//! text and, when there is one, an HTML part; subjects and display names that are not ASCII
//! are written as RFC 2047 encoded words.

use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::CryptoProvider;
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{DigitallySignedStruct, SignatureScheme};
use rustls_platform_verifier::BuilderVerifierExt as _;
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::net::TcpStream;
use tokio_rustls::TlsConnector;

use crate::cert::{CertificateValidation, certificate_validation, is_local};
use crate::{Error, HttpClient, Request};

/// How long connecting, or waiting for one answer of the server, may take.
const STEP_TIMEOUT: Duration = Duration::from_secs(30);

/// Whether the connection to the server is encrypted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Encryption {
    /// Encrypt when the server offers it (`STARTTLS`), and go on without when it does not.
    /// Port 465 is for TLS from the first byte, so there it is encrypted as with `Always`.
    Preferred,
    /// Always encrypt: TLS from the first byte on port 465, `STARTTLS` on any other port.
    Always,
    /// Never encrypt.
    Never,
}

/// The SMTP server to send through.
#[derive(Debug, Clone)]
pub struct MailServer {
    pub host: String,
    pub port: u16,
    pub encryption: Encryption,
    /// Left empty, the server is not signed in to.
    pub username: String,
    pub password: String,
}

/// One message.
#[derive(Debug, Clone, Default)]
pub struct Mail {
    /// `address` or `Name <address>`.
    pub from: String,
    pub to: Vec<String>,
    pub cc: Vec<String>,
    /// Receive the message without being named in it.
    pub bcc: Vec<String>,
    pub subject: String,
    pub text: String,
    pub html: Option<String>,
}

#[derive(Debug, thiserror::Error)]
pub enum MailError {
    /// The gate did not let the connection be made. Nothing was sent.
    #[error("{0}")]
    Refused(String),
    /// The message or the server settings cannot be sent as they are.
    #[error("{0}")]
    Invalid(String),
    #[error("cannot connect to {host}:{port}: {message}")]
    Connect { host: String, port: u16, message: String },
    #[error("the secure connection to the mail server failed: {0}")]
    Tls(String),
    /// The server answered with something that is not what the step needs.
    #[error("the mail server answered {code}: {message}")]
    Server { code: u16, message: String },
    #[error("the mail server broke the protocol: {0}")]
    Protocol(String),
    #[error("the mail server did not answer in time")]
    Timeout,
    #[error("connection to the mail server lost: {0}")]
    Io(String),
}

impl MailError {
    pub fn is_refused(&self) -> bool {
        matches!(self, MailError::Refused(_))
    }

    /// The server refused the credentials.
    pub fn is_authentication(&self) -> bool {
        matches!(self, MailError::Server { code: 535 | 534 | 530 | 454, .. })
    }
}

type Result<T> = std::result::Result<T, MailError>;

impl HttpClient {
    /// Sends `mail` through `server`.
    pub async fn send_mail(&self, server: &MailServer, mail: &Mail) -> Result<()> {
        let message = Prepared::new(mail)?;
        if server.host.trim().is_empty() {
            return Err(MailError::Invalid("the mail server needs a host".into()));
        }
        if server.port == 0 {
            return Err(MailError::Invalid("the mail server needs a port".into()));
        }
        let host = server.host.trim();
        let shown =
            if host.contains(':') && !host.starts_with('[') { format!("[{host}]") } else { host.to_string() };
        let mut judged = Request::post(&format!("https://{shown}:{}/", server.port))
            .map_err(|_| MailError::Invalid(format!("{host:?} is not a host name or address")))?;
        self.admit(&mut judged).await.map_err(|error| match error {
            Error::Refused { .. } => MailError::Refused(error.to_string()),
            other => MailError::Invalid(other.to_string()),
        })?;
        let addresses = self.mail_addresses(host, server.port).await?;
        let stream = connect(&addresses, host, server.port).await?;
        // Where the connection went decides, not what the name of the server says.
        let waived = self.transport.accept_invalid_certs
            || match certificate_validation() {
                CertificateValidation::Enabled => false,
                CertificateValidation::Disabled => true,
                CertificateValidation::DisabledForLocalAddresses => {
                    stream.peer_addr().is_ok_and(|peer| is_local(peer.ip()))
                }
            };
        let implicit_tls = server.encryption != Encryption::Never && server.port == 465;
        let io: Box<dyn Io> =
            if implicit_tls { upgrade(stream, host, waived).await? } else { Box::new(stream) };
        let mut session = Session { io: BufReader::new(io), tls: implicit_tls, waived };
        let outcome = session.run(server, &message).await;
        if outcome.is_err() {
            // The server may already be gone; there is nobody to be polite to.
            let _ = session.write_line("QUIT").await;
        }
        outcome
    }

    async fn mail_addresses(&self, host: &str, port: u16) -> Result<Vec<SocketAddr>> {
        let bare = host.trim_start_matches('[').trim_end_matches(']');
        if let Ok(ip) = bare.parse::<IpAddr>() {
            return Ok(vec![SocketAddr::new(ip, port)]);
        }
        let found = self.policy.connect_addresses(host).await.map_err(MailError::Refused)?;
        Ok(found.into_iter().map(|a| SocketAddr::new(a.ip(), port)).collect())
    }
}

async fn connect(addresses: &[SocketAddr], host: &str, port: u16) -> Result<TcpStream> {
    let mut last = "no address".to_string();
    for address in addresses {
        match tokio::time::timeout(STEP_TIMEOUT, TcpStream::connect(address)).await {
            Ok(Ok(stream)) => return Ok(stream),
            Ok(Err(error)) => last = error.to_string(),
            Err(_) => last = "timed out".into(),
        }
    }
    Err(MailError::Connect { host: host.to_string(), port, message: last })
}

trait Io: AsyncRead + AsyncWrite + Unpin + Send {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send> Io for T {}

/// Takes whatever certificate the server shows: the connection is encrypted, but who is at
/// the other end is not checked.
#[derive(Debug)]
struct AnyCertificate(Arc<CryptoProvider>);

impl ServerCertVerifier for AnyCertificate {
    fn verify_server_cert(
        &self,
        _end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        _now: UnixTime,
    ) -> std::result::Result<ServerCertVerified, rustls::Error> {
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        _message: &[u8],
        _cert: &CertificateDer<'_>,
        _dss: &DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, rustls::Error> {
        Ok(HandshakeSignatureValid::assertion())
    }

    fn verify_tls13_signature(
        &self,
        _message: &[u8],
        _cert: &CertificateDer<'_>,
        _dss: &DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, rustls::Error> {
        Ok(HandshakeSignatureValid::assertion())
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.0.signature_verification_algorithms.supported_schemes()
    }
}

fn tls_config(waived: bool) -> Result<Arc<rustls::ClientConfig>> {
    let failed = |error: rustls::Error| MailError::Tls(error.to_string());
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let builder = rustls::ClientConfig::builder_with_provider(provider.clone())
        .with_safe_default_protocol_versions()
        .map_err(failed)?;
    let builder = if waived {
        builder.dangerous().with_custom_certificate_verifier(Arc::new(AnyCertificate(provider)))
    } else {
        builder.with_platform_verifier().map_err(failed)?
    };
    Ok(Arc::new(builder.with_no_client_auth()))
}

async fn upgrade<S: Io + 'static>(stream: S, host: &str, waived: bool) -> Result<Box<dyn Io>> {
    let bare = host.trim_start_matches('[').trim_end_matches(']').to_string();
    let name = ServerName::try_from(bare).map_err(|error| MailError::Tls(error.to_string()))?;
    let connector = TlsConnector::from(tls_config(waived)?);
    match tokio::time::timeout(STEP_TIMEOUT, connector.connect(name, stream)).await {
        Ok(Ok(secured)) => Ok(Box::new(secured)),
        Ok(Err(error)) => Err(MailError::Tls(error.to_string())),
        Err(_) => Err(MailError::Timeout),
    }
}

struct Reply {
    code: u16,
    lines: Vec<String>,
}

impl Reply {
    fn text(&self) -> String {
        self.lines.join(" ")
    }

    fn expect(self, codes: &[u16]) -> Result<Reply> {
        if codes.contains(&self.code) {
            Ok(self)
        } else {
            Err(MailError::Server { code: self.code, message: self.text() })
        }
    }

    fn offers(&self, keyword: &str) -> bool {
        self.lines.iter().any(|line| {
            let upper = line.to_ascii_uppercase();
            upper == keyword
                || upper.starts_with(&format!("{keyword} "))
                || upper.starts_with(&format!("{keyword}="))
        })
    }

    fn auth_methods(&self) -> Vec<String> {
        self.lines
            .iter()
            .filter_map(|line| {
                let upper = line.to_ascii_uppercase();
                upper.strip_prefix("AUTH ").or_else(|| upper.strip_prefix("AUTH=")).map(str::to_string)
            })
            .flat_map(|methods| methods.split_whitespace().map(str::to_string).collect::<Vec<_>>())
            .collect()
    }
}

struct Session {
    io: BufReader<Box<dyn Io>>,
    tls: bool,
    /// The server's certificate is not checked.
    waived: bool,
}

impl Session {
    async fn write_line(&mut self, line: &str) -> Result<()> {
        self.write_raw(format!("{line}\r\n").as_bytes()).await
    }

    async fn write_raw(&mut self, bytes: &[u8]) -> Result<()> {
        let io = self.io.get_mut();
        match tokio::time::timeout(STEP_TIMEOUT, async {
            io.write_all(bytes).await?;
            io.flush().await
        })
        .await
        {
            Ok(Ok(())) => Ok(()),
            Ok(Err(error)) => Err(MailError::Io(error.to_string())),
            Err(_) => Err(MailError::Timeout),
        }
    }

    async fn read_reply(&mut self) -> Result<Reply> {
        let mut lines = Vec::new();
        loop {
            let mut line = String::new();
            let read = match tokio::time::timeout(STEP_TIMEOUT, self.io.read_line(&mut line)).await {
                Ok(Ok(read)) => read,
                Ok(Err(error)) => return Err(MailError::Io(error.to_string())),
                Err(_) => return Err(MailError::Timeout),
            };
            if read == 0 {
                return Err(MailError::Protocol("the server closed the connection".into()));
            }
            if line.len() > 8192 {
                return Err(MailError::Protocol("an answer line is too long".into()));
            }
            let line = line.trim_end_matches(['\r', '\n']);
            let (code, rest) = line
                .split_at_checked(3)
                .ok_or_else(|| MailError::Protocol(format!("unexpected answer {line:?}")))?;
            let code: u16 =
                code.parse().map_err(|_| MailError::Protocol(format!("unexpected answer {line:?}")))?;
            let (more, text) = match rest.chars().next() {
                Some('-') => (true, &rest[1..]),
                Some(' ') => (false, &rest[1..]),
                None => (false, ""),
                Some(_) => return Err(MailError::Protocol(format!("unexpected answer {line:?}"))),
            };
            lines.push(text.to_string());
            if !more {
                return Ok(Reply { code, lines });
            }
        }
    }

    async fn command(&mut self, line: &str) -> Result<Reply> {
        self.write_line(line).await?;
        self.read_reply().await
    }

    async fn ehlo(&mut self) -> Result<Reply> {
        let reply = self.command("EHLO mediarr").await?;
        if reply.code / 100 == 5 {
            return self.command("HELO mediarr").await?.expect(&[250]);
        }
        reply.expect(&[250])
    }

    async fn run(&mut self, server: &MailServer, message: &Prepared) -> Result<()> {
        self.read_reply().await?.expect(&[220])?;
        let mut capabilities = self.ehlo().await?;
        if server.encryption != Encryption::Never && !self.tls {
            if capabilities.offers("STARTTLS") {
                self.command("STARTTLS").await?.expect(&[220])?;
                let placeholder: Box<dyn Io> = Box::new(tokio::io::duplex(1).0);
                let plain = std::mem::replace(&mut self.io, BufReader::new(placeholder)).into_inner();
                self.io = BufReader::new(upgrade(plain, &server.host, self.waived).await?);
                self.tls = true;
                capabilities = self.ehlo().await?;
            } else if server.encryption == Encryption::Always {
                return Err(MailError::Invalid(
                    "the mail server does not offer STARTTLS, and encryption is required".into(),
                ));
            }
        }
        if !server.username.is_empty() {
            self.authenticate(server, &capabilities).await?;
        }
        self.command(&format!("MAIL FROM:<{}>", message.sender)).await?.expect(&[250])?;
        for recipient in &message.recipients {
            self.command(&format!("RCPT TO:<{recipient}>")).await?.expect(&[250, 251])?;
        }
        self.command("DATA").await?.expect(&[354])?;
        self.write_raw(&message.data).await?;
        self.read_reply().await?.expect(&[250])?;
        self.write_line("QUIT").await?;
        // The answer to QUIT is not worth failing a delivered message for.
        let _ = self.read_reply().await;
        Ok(())
    }

    async fn authenticate(&mut self, server: &MailServer, capabilities: &Reply) -> Result<()> {
        let methods = capabilities.auth_methods();
        if methods.iter().any(|m| m == "PLAIN") {
            let token = BASE64.encode(format!("\0{}\0{}", server.username, server.password));
            self.command(&format!("AUTH PLAIN {token}")).await?.expect(&[235])?;
        } else if methods.iter().any(|m| m == "LOGIN") {
            self.command("AUTH LOGIN").await?.expect(&[334])?;
            self.command(&BASE64.encode(&server.username)).await?.expect(&[334])?;
            self.command(&BASE64.encode(&server.password)).await?.expect(&[235])?;
        } else {
            return Err(MailError::Invalid(
                "the mail server offers neither AUTH PLAIN nor AUTH LOGIN, so it cannot be signed in to"
                    .into(),
            ));
        }
        Ok(())
    }
}

// ----- the message --------------------------------------------------------------------------

/// A message ready to be written after `DATA`.
struct Prepared {
    sender: String,
    recipients: Vec<String>,
    data: Vec<u8>,
}

struct Mailbox {
    name: Option<String>,
    address: String,
}

impl Mailbox {
    fn parse(raw: &str) -> Result<Self> {
        let raw = raw.trim();
        let (name, address) = match (raw.rfind('<'), raw.ends_with('>')) {
            (Some(open), true) => {
                let name = unquoted(raw[..open].trim());
                ((!name.is_empty()).then_some(name), raw[open + 1..raw.len() - 1].trim().to_string())
            }
            _ => (None, raw.to_string()),
        };
        let bad = |why: &str| MailError::Invalid(format!("{raw:?} is not an email address: {why}"));
        if address
            .chars()
            .any(|c| c.is_control() || c.is_whitespace() || matches!(c, '<' | '>' | ',' | ';' | '"'))
        {
            return Err(bad("it has characters an address cannot have"));
        }
        let Some((local, domain)) = address.split_once('@') else { return Err(bad("it has no @")) };
        if local.is_empty() || domain.is_empty() || domain.contains('@') {
            return Err(bad("it needs one name, one @ and one domain"));
        }
        if !address.is_ascii() {
            return Err(bad("only ASCII addresses are supported"));
        }
        if name.as_deref().is_some_and(|n| n.chars().any(char::is_control)) {
            return Err(bad("the name has control characters"));
        }
        Ok(Self { name, address })
    }

    fn header(&self) -> String {
        match &self.name {
            None => self.address.clone(),
            Some(name) => format!("{} <{}>", encode_phrase(name), self.address),
        }
    }
}

static COUNTER: AtomicU64 = AtomicU64::new(0);

/// Something unique enough for a boundary or a message id: the time, the process, a count.
fn unique() -> String {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or_default();
    format!("{nanos:x}.{:x}.{:x}", std::process::id(), COUNTER.fetch_add(1, Ordering::Relaxed))
}

/// A word that is not ASCII, as RFC 2047 encoded words on folded lines.
fn encode_words(text: &str) -> String {
    if text.is_ascii() && !text.chars().any(char::is_control) && text.len() <= 900 {
        return text.to_string();
    }
    let mut words: Vec<String> = Vec::new();
    let mut chunk = String::new();
    for c in text.chars().map(|c| if c.is_control() { ' ' } else { c }) {
        if chunk.len() + c.len_utf8() > 42 {
            words.push(std::mem::take(&mut chunk));
        }
        chunk.push(c);
    }
    if !chunk.is_empty() {
        words.push(chunk);
    }
    words.iter().map(|w| format!("=?UTF-8?B?{}?=", BASE64.encode(w))).collect::<Vec<_>>().join("\r\n ")
}

/// A display name as it was meant: without the quotes around it, if it was written with them.
fn unquoted(name: &str) -> String {
    let Some(inside) = name.strip_prefix('"').and_then(|rest| rest.strip_suffix('"')) else {
        return name.to_string();
    };
    let mut out = String::new();
    let mut chars = inside.chars();
    while let Some(c) = chars.next() {
        out.push(if c == '\\' { chars.next().unwrap_or(c) } else { c });
    }
    out.trim().to_string()
}

/// A display name in an address header. Anything but letters, digits and spaces could be read
/// as the syntax of the header (a comma ends an address), so such a name is quoted.
fn encode_phrase(name: &str) -> String {
    if name.chars().all(|c| c.is_ascii_alphanumeric() || c == ' ') {
        name.to_string()
    } else if name.is_ascii() && !name.chars().any(char::is_control) && name.len() <= 900 {
        format!("\"{}\"", name.replace('\\', "\\\\").replace('"', "\\\""))
    } else {
        encode_words(name)
    }
}

fn base64_lines(text: &str) -> String {
    let encoded = BASE64.encode(text.as_bytes());
    let mut out = String::with_capacity(encoded.len() + encoded.len() / 76 * 2 + 2);
    for chunk in encoded.as_bytes().chunks(76) {
        out.push_str(std::str::from_utf8(chunk).unwrap_or_default());
        out.push_str("\r\n");
    }
    out
}

impl Prepared {
    fn new(mail: &Mail) -> Result<Self> {
        let from = Mailbox::parse(&mail.from)?;
        let parse_all = |list: &[String]| list.iter().map(|a| Mailbox::parse(a)).collect::<Result<Vec<_>>>();
        let (to, cc, bcc) = (parse_all(&mail.to)?, parse_all(&mail.cc)?, parse_all(&mail.bcc)?);
        if to.is_empty() && cc.is_empty() && bcc.is_empty() {
            return Err(MailError::Invalid("the message has no recipient".into()));
        }
        let join = |list: &[Mailbox]| list.iter().map(Mailbox::header).collect::<Vec<_>>().join(", ");
        let boundary = format!("=_mediarr_{}", unique());
        let domain =
            from.address.split_once('@').map(|(_, d)| d.to_string()).unwrap_or_else(|| "localhost".into());
        let mut head = String::new();
        head.push_str(&format!("From: {}\r\n", from.header()));
        if !to.is_empty() {
            head.push_str(&format!("To: {}\r\n", join(&to)));
        }
        if !cc.is_empty() {
            head.push_str(&format!("Cc: {}\r\n", join(&cc)));
        }
        head.push_str(&format!("Subject: {}\r\n", encode_words(&mail.subject)));
        head.push_str(&format!("Date: {}\r\n", chrono::Utc::now().to_rfc2822()));
        head.push_str(&format!("Message-ID: <{}@{domain}>\r\n", unique()));
        head.push_str("MIME-Version: 1.0\r\n");
        head.push_str(&format!("Content-Type: multipart/alternative; boundary=\"{boundary}\"\r\n\r\n"));
        let mut body = String::new();
        body.push_str(&format!("--{boundary}\r\n"));
        body.push_str("Content-Type: text/plain; charset=utf-8\r\nContent-Transfer-Encoding: base64\r\n\r\n");
        body.push_str(&base64_lines(&mail.text));
        if let Some(html) = &mail.html {
            body.push_str(&format!("--{boundary}\r\n"));
            body.push_str(
                "Content-Type: text/html; charset=utf-8\r\nContent-Transfer-Encoding: base64\r\n\r\n",
            );
            body.push_str(&base64_lines(html));
        }
        body.push_str(&format!("--{boundary}--\r\n"));
        // Every line of the whole message is stuffed: a line that starts with a dot gets a
        // second one, so that the server cannot take it for the end of the data. The
        // encoded body has no such line, but the headers are written by callers' text.
        let mut data = Vec::new();
        for line in (head + &body).split("\r\n") {
            if line.starts_with('.') {
                data.push(b'.');
            }
            data.extend_from_slice(line.as_bytes());
            data.extend_from_slice(b"\r\n");
        }
        // The split leaves one empty line after the final break; the terminator follows it.
        data.truncate(data.len() - 2);
        data.extend_from_slice(b".\r\n");
        let recipients = to.iter().chain(&cc).chain(&bcc).map(|m| m.address.clone()).collect();
        Ok(Self { sender: from.address, recipients, data })
    }
}
