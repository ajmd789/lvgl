//! Periodic HTTPS reporting of fresh DHT11 readings.
//!
//! `POST https://<TEMPERATURE_SERVER>/api/temperatures/report/` every 20 s,
//! JSON body `{"device_name":"...","temperature":23.1}`.
//!
//! ## Security note (read before changing)
//!
//! The endpoint presents an **RSA-2048** certificate chain, and there is no
//! `no_std` RSA verifier available here: we use `UnsecureProvider`, which
//! supplies no verifier, so embedded-tls skips both the chain check and the
//! `CertificateVerify` signature. Traffic is still encrypted with TLS 1.3, but
//! an active MITM on the same network could impersonate the server.
//!
//! That is accepted for temperature telemetry. To close the hole: give the
//! endpoint an ECDSA P-256 certificate and plug a real `TlsVerifier` in (the
//! provider then only needs SHA-256 + ECDSA), or keep the device on a LAN and
//! let a local host do the HTTPS hop.

use core::cell::RefCell;
use core::fmt::Write;
use core::net::Ipv4Addr;

use critical_section::Mutex;
use embassy_executor::Spawner;
use embassy_net::dns::{DnsQueryType, DnsSocket};
use embassy_net::tcp::TcpSocket;
use embassy_net::{IpAddress, IpEndpoint, Ipv4Address, Stack};
use embassy_time::{with_timeout, Duration, Instant, Ticker};
use embedded_io_async::Write as AsyncWrite;
use embedded_tls::{Aes128GcmSha256, TlsConfig, TlsConnection, TlsContext, UnsecureProvider};
use esp_hal::rng::Rng;
use esp_println::println;
use heapless::String;
use static_cell::StaticCell;
use alloc::boxed::Box;
use alloc::vec;

use crate::dht11::Reading;

const REPORT_INTERVAL: Duration = Duration::from_secs(20);
const MAX_SAMPLE_AGE: Duration = Duration::from_secs(5);
const REQUEST_TIMEOUT: Duration = Duration::from_secs(15);
const DEFAULT_PORT: u16 = 443;
const PATH: &str = "/api/temperatures/report/";

/// Max TLS record is 16640 B; the server's certificate message must fit here.
const TLS_READ_BUF: usize = 16640;
/// Our request is ~300 B; the handshake only writes a ClientHello.
const TLS_WRITE_BUF: usize = 2048;

const SERVER: &str = match option_env!("TEMPERATURE_SERVER") {
    Some(value) => value,
    None => "",
};
const DEVICE_NAME: &str = match option_env!("TEMPERATURE_DEVICE_NAME") {
    Some(name) => name,
    None => "esp32-s3",
};

// These must come from the heap, NOT from .bss: the main-thread stack is
// "everything left in RWDATA after .bss" (see esp-hal's ld/sections/stack.x),
// so 18.7 KB of static buffers shrank the stack from ~85 KB to ~66 KB and the
// WiFi connect path overflowed it (InstrError, PC inside the heap array).
static DNS: StaticCell<DnsSocket<'static>> = StaticCell::new();

static LATEST_READING: Mutex<RefCell<Option<(Instant, Reading)>>> = Mutex::new(RefCell::new(None));

/// Last sample, so the reporter never sends a stale value.
pub fn remember(reading: Reading) {
    let sampled_at = Instant::now();
    critical_section::with(|cs| *LATEST_READING.borrow_ref_mut(cs) = Some((sampled_at, reading)));
}

fn latest() -> Option<(Instant, Reading)> {
    critical_section::with(|cs| *LATEST_READING.borrow_ref(cs))
}

/// `TEMPERATURE_SERVER` is a host name, optionally with `:port` (default 443).
/// A bare IPv4 literal is accepted and skips DNS.
fn parse_server() -> Option<(&'static str, u16)> {
    if SERVER.is_empty() {
        return None;
    }
    match SERVER.rsplit_once(':') {
        Some((host, port)) => port.parse().ok().map(|port| (host, port)),
        None => Some((SERVER, DEFAULT_PORT)),
    }
}

pub fn start(spawner: &Spawner, stack: Stack<'static>) {
    let Some((host, port)) = parse_server() else {
        // Say it out loud: otherwise "no TEMP: lines" is ambiguous between
        // "disabled" and "running but failing".
        println!("TEMP: reporting disabled (TEMPERATURE_SERVER not set at build time)");
        return;
    };
    if DEVICE_NAME.is_empty()
        || DEVICE_NAME.len() > 128
        || !DEVICE_NAME
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"-_.@".contains(&byte))
    {
        println!("TEMP: invalid TEMPERATURE_DEVICE_NAME");
        return;
    }

    let dns = DNS.init(DnsSocket::new(stack));
    // Leaked on purpose: one allocation for the lifetime of the firmware.
    let read_buf: &'static mut [u8] =
        Box::leak(vec![0u8; TLS_READ_BUF].into_boxed_slice());
    let write_buf: &'static mut [u8] =
        Box::leak(vec![0u8; TLS_WRITE_BUF].into_boxed_slice());
    println!("TEMP: heap free after TLS buffers = {} B", esp_alloc::HEAP.free());
    spawner.spawn(report_task(stack, host, port, dns, read_buf, write_buf).unwrap());
    println!("TEMP: reporting every 20 s to https://{}:{}{}", host, port, PATH);
}

/// Hardware RNG. `Rng` is a ZST that implements `rand_core 0.6::RngCore` but not
/// `CryptoRng`, so wrap it to satisfy `CryptoRngCore`. It is the WiFi
/// peripheral's generator, which is fine for TLS key material.
struct HwRng(Rng);

impl rand_core::RngCore for HwRng {
    fn next_u32(&mut self) -> u32 {
        self.0.random()
    }
    fn next_u64(&mut self) -> u64 {
        ((self.0.random() as u64) << 32) | self.0.random() as u64
    }
    fn fill_bytes(&mut self, dest: &mut [u8]) {
        self.0.read(dest);
    }
    fn try_fill_bytes(&mut self, dest: &mut [u8]) -> Result<(), rand_core::Error> {
        self.0.read(dest);
        Ok(())
    }
}
impl rand_core::CryptoRng for HwRng {}

#[derive(Clone, Copy)]
enum ReportError {
    Connect,
    Handshake,
    RequestTooLong,
    Write,
    Read,
    ShortResponse,
    BadStatusLine,
}

impl ReportError {
    fn as_str(self) -> &'static str {
        match self {
            ReportError::Connect => "TCP connect failed",
            ReportError::Handshake => "TLS handshake failed",
            ReportError::RequestTooLong => "request too long",
            ReportError::Write => "TLS write failed",
            ReportError::Read => "TLS read failed",
            ReportError::ShortResponse => "incomplete HTTP response",
            ReportError::BadStatusLine => "invalid HTTP status line",
        }
    }
}

#[embassy_executor::task]
async fn report_task(
    stack: Stack<'static>,
    host: &'static str,
    port: u16,
    dns: &'static DnsSocket<'static>,
    read_buf: &'static mut [u8],
    write_buf: &'static mut [u8],
) {
    let mut ticker = Ticker::every(REPORT_INTERVAL);
    loop {
        ticker.next().await;
        if !stack.is_link_up() || !stack.is_config_up() {
            continue;
        }
        let Some((sampled_at, reading)) = latest() else {
            continue;
        };
        if sampled_at.elapsed() > MAX_SAMPLE_AGE {
            continue; // no fresh sample: skip rather than report a stale value
        }

        let ip = match resolve(dns, host).await {
            Ok(ip) => ip,
            Err(message) => {
                println!("TEMP: {}", message);
                continue;
            }
        };

        // Socket buffers only need to hold TCP segments, not whole records.
        let mut rx = [0u8; 1024];
        let mut tx = [0u8; 1024];
        let mut socket = TcpSocket::new(stack, &mut rx, &mut tx);
        socket.set_timeout(Some(REQUEST_TIMEOUT));

        let outcome = with_timeout(REQUEST_TIMEOUT, async {
            socket
                .connect(IpEndpoint::new(ip, port))
                .await
                .map_err(|_| ReportError::Connect)?;

            println!("TEMP: TCP connected, starting TLS handshake");
            let mut tls = TlsConnection::new(socket, &mut read_buf[..], &mut write_buf[..]);
            let config = TlsConfig::new().with_server_name(host);
            tls.open(TlsContext::new(
                &config,
                UnsecureProvider::new::<Aes128GcmSha256>(HwRng(Rng::new())),
            ))
            .await
            .map_err(|_| ReportError::Handshake)?;
            println!("TEMP: TLS handshake ok");

            let mut body = String::<192>::new();
            write!(
                body,
                "{{\"device_name\":\"{}\",\"temperature\":{}.{}}}",
                DEVICE_NAME, reading.temperature, reading.temperature_decimal
            )
            .map_err(|_| ReportError::RequestTooLong)?;

            let mut request = String::<512>::new();
            write!(
                request,
                "POST {} HTTP/1.1\r\nHost: {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                PATH,
                host,
                body.len(),
                body
            )
            .map_err(|_| ReportError::RequestTooLong)?;

            tls.write_all(request.as_bytes())
                .await
                .map_err(|_| ReportError::Write)?;
            tls.flush().await.map_err(|_| ReportError::Write)?;

            // "HTTP/1.1 201" is the first 12 bytes; reads may be short.
            let mut head = [0u8; 12];
            let mut filled = 0;
            while filled < head.len() {
                let n = tls
                    .read(&mut head[filled..])
                    .await
                    .map_err(|_| ReportError::Read)?;
                if n == 0 {
                    return Err(ReportError::ShortResponse);
                }
                filled += n;
            }
            let _ = with_timeout(Duration::from_millis(500), tls.close()).await;

            if !matches!(&head[..9], b"HTTP/1.0 " | b"HTTP/1.1 ") {
                return Err(ReportError::BadStatusLine);
            }
            core::str::from_utf8(&head[9..])
                .ok()
                .and_then(|status| status.trim().parse().ok())
                .ok_or(ReportError::BadStatusLine)
        })
        .await;

        match outcome {
            Ok(Ok(200..=299)) => println!(
                "TEMP: reported {}.{}C via {}",
                reading.temperature, reading.temperature_decimal, ip
            ),
            Ok(Ok(status)) => println!("TEMP: HTTP status {}", status),
            Ok(Err(error)) => println!("TEMP: {}", error.as_str()),
            Err(_) => println!("TEMP: request timed out"),
        }
    }
}

async fn resolve(dns: &DnsSocket<'static>, host: &str) -> Result<IpAddress, &'static str> {
    if let Ok(v4) = host.parse::<Ipv4Addr>() {
        let octets = v4.octets();
        return Ok(IpAddress::Ipv4(Ipv4Address::new(
            octets[0], octets[1], octets[2], octets[3],
        )));
    }
    match dns.query(host, DnsQueryType::A).await {
        Ok(addresses) => addresses.first().copied().ok_or("DNS: empty answer"),
        Err(_) => Err("DNS query failed"),
    }
}
