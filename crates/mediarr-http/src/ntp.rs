//! Asking a time server how far this machine's clock is off (SNTP, RFC 4330), through the same
//! gate as every other outbound request.
//!
//! The server is judged as a read of that host would be: refused for guarded hosts and for
//! hosts of the Servarr projects, refused in safe mode unless the host is registered, and
//! written to the audit log. The question then goes to the addresses the policy resolved.
//! One packet goes out and one comes back; nothing else is sent.

use std::net::{IpAddr, SocketAddr};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use tokio::net::UdpSocket;

use crate::{Error, HttpClient, Request};

/// The time server asked when none is configured.
pub const DEFAULT_SERVER: &str = "pool.ntp.org";

/// How long one server address may take to answer.
const WAIT: Duration = Duration::from_secs(5);

/// Seconds between 1900-01-01 (where NTP counts from) and 1970-01-01.
const NTP_TO_UNIX: u64 = 2_208_988_800;

/// What a time server said.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ClockReading {
    /// How far this machine's clock is behind (positive) or ahead (negative) of the server's,
    /// in seconds.
    pub offset: f64,
    /// How long the question and the answer took together, in seconds.
    pub round_trip: f64,
    /// The address that answered.
    pub server: SocketAddr,
}

#[derive(Debug, thiserror::Error)]
pub enum NtpError {
    #[error("{0}")]
    Refused(String),
    #[error("{0}")]
    Invalid(String),
    #[error("the time server {host} did not answer: {message}")]
    NoAnswer { host: String, message: String },
}

impl HttpClient {
    /// Asks the time server `server` (a host name or address, with `:port` when it is not
    /// 123) how far this machine's clock is off.
    pub async fn clock_offset(&self, server: &str) -> Result<ClockReading, NtpError> {
        let (host, port) = split_server(server)?;
        let shown = if host.contains(':') { format!("[{host}]") } else { host.clone() };
        // The policy knows web hosts by name; the read is judged as a read of that host.
        let mut judged = Request::get(&format!("https://{shown}/"))
            .map_err(|_| NtpError::Invalid(format!("{host:?} is not a host name or address")))?;
        self.admit(&mut judged).await.map_err(|error| match error {
            Error::Refused { .. } => NtpError::Refused(error.to_string()),
            other => NtpError::Invalid(other.to_string()),
        })?;
        let addresses = match host.parse::<IpAddr>() {
            Ok(ip) => vec![SocketAddr::new(ip, port)],
            Err(_) => self
                .policy
                .connect_addresses(&host)
                .await
                .map_err(NtpError::Refused)?
                .into_iter()
                .map(|a| SocketAddr::new(a.ip(), port))
                .collect(),
        };
        let mut last = "no address".to_string();
        for address in addresses {
            match ask(address).await {
                Ok(reading) => return Ok(reading),
                Err(message) => last = message,
            }
        }
        Err(NtpError::NoAnswer { host, message: last })
    }
}

fn split_server(server: &str) -> Result<(String, u16), NtpError> {
    let server = server.trim();
    if server.is_empty() {
        return Err(NtpError::Invalid("no time server is given".into()));
    }
    // [v6]:port, [v6], v6, host:port, host
    if let Some(rest) = server.strip_prefix('[') {
        let (host, after) =
            rest.split_once(']').ok_or_else(|| NtpError::Invalid(format!("{server:?} is not a server")))?;
        let port = match after.strip_prefix(':') {
            Some(port) => port.parse().map_err(|_| NtpError::Invalid(format!("{port:?} is not a port")))?,
            None => 123,
        };
        return Ok((host.to_string(), port));
    }
    if server.parse::<IpAddr>().is_ok() {
        return Ok((server.to_string(), 123));
    }
    match server.rsplit_once(':') {
        Some((host, port)) => {
            let port = port.parse().map_err(|_| NtpError::Invalid(format!("{port:?} is not a port")))?;
            Ok((host.to_string(), port))
        }
        None => Ok((server.to_string(), 123)),
    }
}

/// Seconds since 1970 as an NTP timestamp (seconds since 1900 and a binary fraction).
fn to_ntp(time: SystemTime) -> u64 {
    let since = time.duration_since(UNIX_EPOCH).unwrap_or_default();
    let seconds = since.as_secs() + NTP_TO_UNIX;
    let fraction = (u64::from(since.subsec_nanos()) << 32) / 1_000_000_000;
    (seconds << 32) | fraction
}

fn from_ntp(stamp: u64) -> f64 {
    // The 32 bits of the seconds start again at zero on 7 February 2036. A count with the top
    // bit clear is of the time after that; before it, such a count meant a date before 1968.
    let mut counted = stamp >> 32;
    if counted < 1 << 31 {
        counted += 1 << 32;
    }
    let seconds = counted as f64 - NTP_TO_UNIX as f64;
    let fraction = (stamp & 0xffff_ffff) as f64 / 4_294_967_296.0;
    seconds + fraction
}

fn unix_seconds(time: SystemTime) -> f64 {
    match time.duration_since(UNIX_EPOCH) {
        Ok(since) => since.as_secs_f64(),
        Err(before) => -before.duration().as_secs_f64(),
    }
}

async fn ask(address: SocketAddr) -> Result<ClockReading, String> {
    let local: SocketAddr = if address.is_ipv4() {
        SocketAddr::from(([0, 0, 0, 0], 0))
    } else {
        SocketAddr::from(([0u16; 8], 0))
    };
    let socket = UdpSocket::bind(local).await.map_err(|e| e.to_string())?;
    socket.connect(address).await.map_err(|e| e.to_string())?;
    let mut packet = [0u8; 48];
    // No leap warning, version 4, mode 3 (client).
    packet[0] = (4 << 3) | 3;
    let sent_at = SystemTime::now();
    let origin = to_ntp(sent_at);
    packet[40..48].copy_from_slice(&origin.to_be_bytes());
    socket.send(&packet).await.map_err(|e| e.to_string())?;
    let mut answer = [0u8; 512];
    let read = match tokio::time::timeout(WAIT, socket.recv(&mut answer)).await {
        Ok(Ok(read)) => read,
        Ok(Err(error)) => return Err(error.to_string()),
        Err(_) => return Err(format!("no answer within {} seconds", WAIT.as_secs())),
    };
    let received_at = SystemTime::now();
    if read < 48 {
        return Err("the answer was too short".into());
    }
    let mode = answer[0] & 0x7;
    let leap = answer[0] >> 6;
    let stratum = answer[1];
    if mode != 4 {
        return Err("the answer was not a server's".into());
    }
    if leap == 3 || stratum == 0 || stratum > 15 {
        return Err("the server says its own clock is not set".into());
    }
    let stamp = |at: usize| {
        let mut bytes = [0u8; 8];
        bytes.copy_from_slice(&answer[at..at + 8]);
        u64::from_be_bytes(bytes)
    };
    if stamp(24) != origin {
        return Err("the answer was not to this question".into());
    }
    let t1 = unix_seconds(sent_at);
    let t2 = from_ntp(stamp(32));
    let t3 = from_ntp(stamp(40));
    let t4 = unix_seconds(received_at);
    Ok(ClockReading {
        offset: ((t2 - t1) + (t3 - t4)) / 2.0,
        round_trip: (t4 - t1) - (t3 - t2),
        server: address,
    })
}
