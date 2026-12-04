//! The UDP sockets the connection to the console runs on.
//!
//! Left to itself the WebRTC library opens one socket per network address and stops reading
//! a socket at its first receive error. On Windows a datagram that is answered with an ICMP
//! error makes a *later* receive on the same socket fail: "port unreachable" comes back as
//! WSAECONNRESET, "host unreachable" or an expired TTL as WSAENETRESET. One connectivity
//! check to a dead address was enough to silently kill the socket; the console's answers
//! were never read again and the connection failed although a working path existed.
//!
//! The library has no hook for the sockets it opens itself, but it accepts one connection
//! of our own to run everything over. So the socket here is ours:
//!
//! * with those two error reports switched off at the socket ([`harden`]), and any that
//!   still arrive skipped instead of ending the read loop ([`IceSocket`]);
//! * and, because the library does not look up the public ("server reflexive") address for a
//!   connection it was handed, a small STUN query of our own ([`IceSocket::public_address`])
//!   so the console still learns where to reach this PC from outside the home network.
//!
//! It is an IPv4 socket only, and has to be. The library reads a connection it was handed
//! with one loop per local address and throws away what a loop of the other address family
//! picks up, so IPv4 and IPv6 on one such connection lose packets at random (tried: the
//! connection came up and then starved). IPv6 stays with the library's own sockets, which
//! `stream` falls back to when this way doesn't get through.

use std::io;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::time::Duration;

use async_trait::async_trait;
use tokio::net::UdpSocket;
use webrtc::util::{Conn, Error as ConnError};

type ConnResult<T> = std::result::Result<T, ConnError>;

/// `_WSAIOW(IOC_VENDOR, code)`: a Windows socket control code with a 4-byte input.
const fn wsaiow_vendor(code: u32) -> u32 {
    const IOC_IN: u32 = 0x8000_0000;
    const IOC_VENDOR: u32 = 0x1800_0000;
    IOC_IN | IOC_VENDOR | code
}

/// Report ICMP "port unreachable" as WSAECONNRESET on the next receive (on by default).
pub const SIO_UDP_CONNRESET: u32 = wsaiow_vendor(12);
/// Report ICMP "host/network unreachable" and "TTL expired" as WSAENETRESET.
pub const SIO_UDP_NETRESET: u32 = wsaiow_vendor(15);

/// Switch off the ICMP error reports that would otherwise poison later receives.
#[cfg(windows)]
pub fn harden(socket: &std::net::UdpSocket) {
    use std::os::windows::io::AsRawSocket;
    use windows_sys::Win32::Networking::WinSock::{WSAIoctl, SOCKET};
    for (code, name) in [
        (SIO_UDP_CONNRESET, "connection resets"),
        (SIO_UDP_NETRESET, "network resets"),
    ] {
        let off: u32 = 0;
        let mut returned: u32 = 0;
        // SAFETY: a valid socket handle that outlives the call, a 4-byte input buffer, no
        // output buffer and no overlapped I/O.
        let rc = unsafe {
            WSAIoctl(
                socket.as_raw_socket() as SOCKET,
                code,
                &off as *const u32 as *const core::ffi::c_void,
                std::mem::size_of::<u32>() as u32,
                std::ptr::null_mut(),
                0,
                &mut returned,
                std::ptr::null_mut(),
                None,
            )
        };
        if rc != 0 {
            // Not fatal: `is_icmp_noise` still skips the errors when they arrive.
            log::warn!(
                "could not turn off UDP {name} on the connection socket: {}",
                io::Error::last_os_error()
            );
        }
    }
}

#[cfg(not(windows))]
pub fn harden(_socket: &std::net::UdpSocket) {}

/// A receive error that only reports an earlier datagram's fate and says nothing about the
/// socket itself: reading simply goes on.
pub fn is_icmp_noise(e: &io::Error) -> bool {
    const WSAEMSGSIZE: i32 = 10040;
    const WSAENETRESET: i32 = 10052;
    const WSAECONNRESET: i32 = 10054;
    matches!(
        e.kind(),
        io::ErrorKind::ConnectionReset | io::ErrorKind::ConnectionRefused
    ) || (cfg!(windows)
        && matches!(
            e.raw_os_error(),
            Some(WSAEMSGSIZE | WSAENETRESET | WSAECONNRESET)
        ))
}

/// Our public address as a STUN server saw it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PublicAddress {
    pub mapped: SocketAddr,
    /// The local port the query went out from (the candidate's related port).
    pub local_port: u16,
}

/// The IPv4 socket everything to and from the console goes through.
pub struct IceSocket {
    socket: UdpSocket,
}

impl IceSocket {
    /// Open the socket. Must be called inside the tokio runtime.
    pub fn bind() -> io::Result<Self> {
        let socket = std::net::UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0))?;
        socket.set_nonblocking(true)?;
        harden(&socket);
        let socket = UdpSocket::from_std(socket)?;
        log::info!("connection socket: port {}", socket.local_addr()?.port());
        Ok(Self { socket })
    }

    pub fn port(&self) -> u16 {
        self.socket.local_addr().map(|a| a.port()).unwrap_or(0)
    }

    /// The next datagram. ICMP error reports are skipped.
    async fn receive(&self, buf: &mut [u8]) -> io::Result<(usize, SocketAddr)> {
        let mut noise = 0u32;
        loop {
            match self.socket.recv_from(buf).await {
                Ok(got) => return Ok(got),
                Err(e) if is_icmp_noise(&e) => {
                    noise += 1;
                    if noise == 1 {
                        log::debug!("connection socket: skipped an ICMP error report ({e})");
                    }
                    // A socket that does nothing but fail must not spin a CPU core.
                    if noise % 64 == 0 {
                        tokio::time::sleep(Duration::from_millis(5)).await;
                    }
                }
                Err(e) => return Err(e),
            }
        }
    }

    /// Ask STUN servers (`stun:host:port`) what this socket looks like from outside. The
    /// first answer counts; gives up after `budget`.
    ///
    /// Call this before handing the socket to the library: the answer is read here directly.
    pub async fn public_address(&self, servers: &[String], budget: Duration) -> Option<PublicAddress> {
        let id = *uuid::Uuid::new_v4().as_bytes();
        let request = stun::binding_request(&id[..12]);
        let deadline = tokio::time::Instant::now() + budget;
        let mut asked = false;
        for server in servers {
            let Some(host) = stun::server_host(server) else {
                continue;
            };
            let Ok(Ok(mut addrs)) =
                tokio::time::timeout_at(deadline, tokio::net::lookup_host(host)).await
            else {
                continue;
            };
            if let Some(addr) = addrs.find(SocketAddr::is_ipv4) {
                asked |= self.socket.send_to(&request, addr).await.is_ok();
            }
        }
        let mut buf = [0u8; 1500];
        while asked {
            let Ok(Ok((n, _from))) = tokio::time::timeout_at(deadline, self.receive(&mut buf)).await
            else {
                break;
            };
            if let Some(mapped) = stun::mapped_address(&buf[..n], &id[..12]) {
                return Some(PublicAddress {
                    mapped,
                    local_port: self.port(),
                });
            }
        }
        None
    }
}

/// Whether one of this PC's addresses, as the library lists them, may be announced.
///
/// On Windows the list also has the addresses of unplugged adapters. With its own sockets
/// the library never announces those, because it fails to open a socket on them; a
/// connection it was handed is trusted for every address. So the same test is made here.
pub fn address_usable(ip: IpAddr, can_bind: impl Fn(IpAddr) -> bool) -> bool {
    ip.is_ipv4() && !ip.is_loopback() && !ip.is_unspecified() && can_bind(ip)
}

/// [`address_usable`] for this PC as it is now.
pub fn address_usable_now(ip: IpAddr) -> bool {
    address_usable(ip, |ip| std::net::UdpSocket::bind((ip, 0)).is_ok())
}

/// The local ICE candidate line for a public address, in the shape the library itself writes
/// them (`candidate:… typ srflx raddr … rport …`).
pub fn reflexive_candidate(p: &PublicAddress) -> String {
    // Type preference 100 (server reflexive), highest local preference, component 1.
    const PRIORITY: u32 = (100 << 24) | (0xFFFF << 8) | 255;
    let (foundation, any) = match p.mapped.ip() {
        IpAddr::V4(_) => (9004, "0.0.0.0"),
        IpAddr::V6(_) => (9006, "::"),
    };
    format!(
        "candidate:{foundation} 1 udp {PRIORITY} {} {} typ srflx raddr {any} rport {}",
        p.mapped.ip(),
        p.mapped.port(),
        p.local_port
    )
}

#[async_trait]
impl Conn for IceSocket {
    async fn connect(&self, _addr: SocketAddr) -> ConnResult<()> {
        Err(io::Error::other("not a connected socket").into())
    }

    async fn recv(&self, buf: &mut [u8]) -> ConnResult<usize> {
        Ok(self.receive(buf).await?.0)
    }

    async fn recv_from(&self, buf: &mut [u8]) -> ConnResult<(usize, SocketAddr)> {
        Ok(self.receive(buf).await?)
    }

    async fn send(&self, _buf: &[u8]) -> ConnResult<usize> {
        Err(io::Error::other("not a connected socket").into())
    }

    async fn send_to(&self, buf: &[u8], target: SocketAddr) -> ConnResult<usize> {
        Ok(self.socket.send_to(buf, target).await?)
    }

    fn local_addr(&self) -> ConnResult<SocketAddr> {
        Ok(self.socket.local_addr()?)
    }

    fn remote_addr(&self) -> Option<SocketAddr> {
        None
    }

    async fn close(&self) -> ConnResult<()> {
        Ok(())
    }

    fn as_any(&self) -> &(dyn std::any::Any + Send + Sync) {
        self
    }
}

/// Just enough STUN (RFC 8489) for one binding request and its answer.
pub mod stun {
    use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};

    const MAGIC: [u8; 4] = [0x21, 0x12, 0xA4, 0x42];
    const BINDING_REQUEST: u16 = 0x0001;
    const BINDING_SUCCESS: u16 = 0x0101;
    const ATTR_MAPPED_ADDRESS: u16 = 0x0001;
    const ATTR_XOR_MAPPED_ADDRESS: u16 = 0x0020;

    /// `host:port` from a `stun:host[:port]` URL (3478 when no port is given).
    pub fn server_host(url: &str) -> Option<String> {
        let rest = url.trim().strip_prefix("stun:")?;
        let rest = rest.split('?').next()?.trim_start_matches("//");
        if rest.is_empty() {
            return None;
        }
        let has_port = match rest.rfind(':') {
            // A bare IPv6 literal has colons but no port.
            Some(i) => !rest[i + 1..].is_empty()
                && rest[i + 1..].bytes().all(|b| b.is_ascii_digit())
                && (rest.starts_with('[') || rest.matches(':').count() == 1),
            None => false,
        };
        Some(if has_port {
            rest.to_string()
        } else {
            format!("{rest}:3478")
        })
    }

    /// A binding request with the given 12-byte transaction id and no attributes.
    pub fn binding_request(id: &[u8]) -> Vec<u8> {
        let mut m = Vec::with_capacity(20);
        m.extend_from_slice(&BINDING_REQUEST.to_be_bytes());
        m.extend_from_slice(&0u16.to_be_bytes());
        m.extend_from_slice(&MAGIC);
        m.extend_from_slice(&id[..12]);
        m
    }

    /// The address in a binding success response to our transaction; `None` for anything else.
    pub fn mapped_address(m: &[u8], id: &[u8]) -> Option<SocketAddr> {
        if m.len() < 20
            || u16::from_be_bytes([m[0], m[1]]) != BINDING_SUCCESS
            || m[4..8] != MAGIC
            || m[8..20] != id[..12]
        {
            return None;
        }
        let len = u16::from_be_bytes([m[2], m[3]]) as usize;
        let body = m.get(20..20 + len)?;
        let mut plain = None;
        let mut at = 0;
        while at + 4 <= body.len() {
            let kind = u16::from_be_bytes([body[at], body[at + 1]]);
            let size = u16::from_be_bytes([body[at + 2], body[at + 3]]) as usize;
            let value = body.get(at + 4..at + 4 + size)?;
            match kind {
                ATTR_XOR_MAPPED_ADDRESS => return address(value, Some(&m[4..20])),
                ATTR_MAPPED_ADDRESS => plain = address(value, None),
                _ => {}
            }
            // Attributes are padded to a multiple of four bytes.
            at += 4 + size.div_ceil(4) * 4;
        }
        plain
    }

    /// An address attribute; `xor` is the magic cookie followed by the transaction id.
    fn address(v: &[u8], xor: Option<&[u8]>) -> Option<SocketAddr> {
        let family = *v.get(1)?;
        let mut port = u16::from_be_bytes([*v.get(2)?, *v.get(3)?]);
        let mut ip = match family {
            1 => v.get(4..8)?.to_vec(),
            2 => v.get(4..20)?.to_vec(),
            _ => return None,
        };
        if let Some(key) = xor {
            port ^= u16::from_be_bytes([key[0], key[1]]);
            for (b, k) in ip.iter_mut().zip(key) {
                *b ^= k;
            }
        }
        let ip = if ip.len() == 4 {
            IpAddr::V4(Ipv4Addr::new(ip[0], ip[1], ip[2], ip[3]))
        } else {
            IpAddr::V6(Ipv6Addr::from(<[u8; 16]>::try_from(ip).ok()?))
        };
        Some(SocketAddr::new(ip, port))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn socket_control_codes() {
        // The documented values of the two Windows control codes.
        assert_eq!(SIO_UDP_CONNRESET, 0x9800_000C);
        assert_eq!(SIO_UDP_NETRESET, 0x9800_000F);
    }

    #[test]
    fn icmp_reports_are_noise_and_real_errors_are_not() {
        assert!(is_icmp_noise(&io::Error::from(io::ErrorKind::ConnectionReset)));
        #[cfg(windows)]
        {
            assert!(is_icmp_noise(&io::Error::from_raw_os_error(10054)));
            assert!(is_icmp_noise(&io::Error::from_raw_os_error(10052)));
            // WSAENOTSOCK: the socket is gone, reading must stop.
            assert!(!is_icmp_noise(&io::Error::from_raw_os_error(10038)));
        }
        assert!(!is_icmp_noise(&io::Error::from(io::ErrorKind::PermissionDenied)));
    }

    #[test]
    fn only_addresses_that_really_exist_are_announced() {
        let ip = |s: &str| s.parse::<IpAddr>().unwrap();
        let exists = |a: IpAddr| a == ip("192.168.0.84") || a.is_loopback();
        assert!(address_usable(ip("192.168.0.84"), exists));
        // An unplugged adapter's address, this machine itself, and IPv6 (see the module notes).
        assert!(!address_usable(ip("169.254.223.31"), exists));
        assert!(!address_usable(ip("127.0.0.1"), exists));
        assert!(!address_usable(ip("fd00::7"), |_| true));
    }

    #[test]
    fn stun_server_urls() {
        assert_eq!(
            stun::server_host("stun:stun.example.org:19302").as_deref(),
            Some("stun.example.org:19302")
        );
        assert_eq!(
            stun::server_host("stun:stun.example.org").as_deref(),
            Some("stun.example.org:3478")
        );
        assert_eq!(stun::server_host("turn:relay.example.org:3478"), None);
        assert_eq!(stun::server_host("stun:"), None);
    }

    #[test]
    fn stun_request_and_answers() {
        let id = [7u8; 12];
        let req = stun::binding_request(&id);
        assert_eq!(req.len(), 20);
        assert_eq!(&req[..8], &[0, 1, 0, 0, 0x21, 0x12, 0xA4, 0x42]);

        // RFC 5769-style answer: XOR-MAPPED-ADDRESS 192.0.2.1:32853.
        let mut ok = vec![0x01, 0x01, 0, 12, 0x21, 0x12, 0xA4, 0x42];
        ok.extend_from_slice(&id);
        ok.extend_from_slice(&[0, 0x20, 0, 8, 0, 1, 0xA1, 0x47, 0xE1, 0x12, 0xA6, 0x43]);
        assert_eq!(
            stun::mapped_address(&ok, &id),
            Some("192.0.2.1:32853".parse().unwrap())
        );
        // Someone else's transaction, or not an answer at all.
        assert_eq!(stun::mapped_address(&ok, &[8u8; 12]), None);
        assert_eq!(stun::mapped_address(&req, &id), None);
        assert_eq!(stun::mapped_address(&ok[..25], &id), None);

        // An old server that only sends the plain MAPPED-ADDRESS, after an unknown attribute
        // with padding.
        let mut old = vec![0x01, 0x01, 0, 20, 0x21, 0x12, 0xA4, 0x42];
        old.extend_from_slice(&id);
        old.extend_from_slice(&[0x80, 0x22, 0, 2, b'x', b'y', 0, 0]);
        old.extend_from_slice(&[0, 1, 0, 8, 0, 1, 0x1F, 0x90, 198, 51, 100, 4]);
        assert_eq!(
            stun::mapped_address(&old, &id),
            Some("198.51.100.4:8080".parse().unwrap())
        );
    }

    #[test]
    fn stun_ipv6_answer() {
        let id = [1u8, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12];
        let ip: std::net::Ipv6Addr = "2001:db8::7".parse().unwrap();
        let mut key = vec![0x21, 0x12, 0xA4, 0x42];
        key.extend_from_slice(&id);
        let mut m = vec![0x01, 0x01, 0, 24, 0x21, 0x12, 0xA4, 0x42];
        m.extend_from_slice(&id);
        m.extend_from_slice(&[0, 0x20, 0, 20, 0, 2]);
        m.extend_from_slice(&(5000u16 ^ 0x2112).to_be_bytes());
        m.extend(ip.octets().iter().zip(&key).map(|(b, k)| b ^ k));
        assert_eq!(
            stun::mapped_address(&m, &id),
            Some(SocketAddr::new(ip.into(), 5000))
        );
    }

    #[test]
    fn reflexive_candidate_line() {
        let c = reflexive_candidate(&PublicAddress {
            mapped: "203.0.113.9:40123".parse().unwrap(),
            local_port: 51000,
        });
        assert_eq!(
            c,
            "candidate:9004 1 udp 1694498815 203.0.113.9 40123 typ srflx raddr 0.0.0.0 rport 51000"
        );
    }

    /// The socket delivers, replies leave from the same port, and a public-address query is
    /// answered by a STUN server (here: one of our own on loopback).
    #[tokio::test]
    async fn socket_carries_traffic_and_finds_the_public_address() {
        let socket = IceSocket::bind().unwrap();
        let port = socket.port();
        assert_ne!(port, 0);

        let peer = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        peer.send_to(b"four", (Ipv4Addr::LOCALHOST, port)).await.unwrap();
        let mut buf = [0u8; 64];
        let (n, from) = Conn::recv_from(&socket, &mut buf).await.unwrap();
        assert_eq!((&buf[..n], from), (&b"four"[..], peer.local_addr().unwrap()));
        Conn::send_to(&socket, b"back", from).await.unwrap();
        let (n, from) = peer.recv_from(&mut buf).await.unwrap();
        assert_eq!((&buf[..n], from.port()), (&b"back"[..], port));

        // A stand-in STUN server: answers with the sender's address, XOR-ed as the RFC says.
        let server = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let url = format!("stun:127.0.0.1:{}", server.local_addr().unwrap().port());
        tokio::spawn(async move {
            let mut buf = [0u8; 64];
            let (_, from) = server.recv_from(&mut buf).await.unwrap();
            let SocketAddr::V4(v4) = from else { return };
            let mut m = vec![0x01, 0x01, 0, 12];
            m.extend_from_slice(&buf[4..20]);
            m.extend_from_slice(&[0, 0x20, 0, 8, 0, 1]);
            m.extend_from_slice(&(v4.port() ^ 0x2112).to_be_bytes());
            m.extend(v4.ip().octets().iter().zip(&buf[4..8]).map(|(b, k)| b ^ k));
            server.send_to(&m, from).await.unwrap();
        });
        let found = socket
            .public_address(&[url], Duration::from_secs(2))
            .await;
        assert_eq!(
            found,
            Some(PublicAddress {
                mapped: SocketAddr::new(Ipv4Addr::LOCALHOST.into(), port),
                local_port: port,
            })
        );
        // No server, or none that answers: nothing, and within the time allowed.
        assert_eq!(socket.public_address(&[], Duration::from_secs(2)).await, None);
        let silent = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let url = format!("stun:127.0.0.1:{}", silent.local_addr().unwrap().port());
        let started = std::time::Instant::now();
        assert_eq!(socket.public_address(&[url], Duration::from_millis(200)).await, None);
        assert!(started.elapsed() < Duration::from_secs(2));
    }

    /// The failure this module exists for: a datagram sent to a closed port must not stop the
    /// socket from receiving afterwards.
    #[tokio::test]
    async fn a_dead_destination_does_not_stop_receiving() {
        let sockets = IceSocket::bind().unwrap();
        let port = sockets.port();
        // A port that was just open and is closed again: sending there draws an ICMP error.
        let dead = {
            let s = std::net::UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
            s.local_addr().unwrap()
        };
        for _ in 0..5 {
            let _ = Conn::send_to(&sockets, b"anyone?", dead).await;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;

        let peer = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        peer.send_to(b"still here", (Ipv4Addr::LOCALHOST, port))
            .await
            .unwrap();
        let mut buf = [0u8; 64];
        let got = tokio::time::timeout(Duration::from_secs(2), Conn::recv_from(&sockets, &mut buf))
            .await
            .expect("the socket went deaf")
            .unwrap();
        assert_eq!(&buf[..got.0], b"still here");
    }
}
