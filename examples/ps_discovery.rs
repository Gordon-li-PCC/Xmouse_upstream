//! Standalone diagnostic for IPv4 PlayStation discovery on a home LAN.
//! Uses only the Rust standard library. No account or pairing data is needed.

use std::collections::BTreeMap;
use std::io;
use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4, UdpSocket};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
enum Model {
    Ps4,
    Ps5,
}

impl Model {
    fn wire(self) -> (u16, &'static str) {
        match self {
            Self::Ps4 => (987, "00020020"),
            Self::Ps5 => (9302, "00030010"),
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Ps4 => "PS4",
            Self::Ps5 => "PS5",
        }
    }
}

#[derive(Debug)]
struct Console {
    model: Model,
    id: String,
    name: String,
    state: &'static str,
}

fn parse_reply(packet: &[u8]) -> Option<Console> {
    let text = std::str::from_utf8(packet.strip_suffix(&[0]).unwrap_or(packet)).ok()?;
    let mut lines = text.lines();
    let mut status = lines.next()?.split_ascii_whitespace();
    if status.next()? != "HTTP/1.1" {
        return None;
    }
    let state = match status.next()? {
        "200" => "on",
        "620" => "standby",
        _ => return None,
    };

    let mut id = None;
    let mut name = None;
    let mut version = None;
    for (key, value) in lines.filter_map(|line| line.split_once(':')) {
        match key.trim().to_ascii_lowercase().as_str() {
            "host-id" => id = Some(value.trim()),
            "host-name" => name = Some(value.trim()),
            "device-discovery-protocol-version" => version = Some(value.trim()),
            _ => {}
        }
    }

    let model = [Model::Ps4, Model::Ps5]
        .into_iter()
        .find(|model| Some(model.wire().1) == version)?;
    let id = id?;
    if id.len() != 12 || !id.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    let name = name
        .filter(|name| !name.is_empty())
        .unwrap_or(model.label())
        .chars()
        .filter(|c| !c.is_control())
        .take(80)
        .collect();
    Some(Console {
        model,
        id: id.to_ascii_uppercase(),
        name,
        state,
    })
}

fn is_local_address(addr: Ipv4Addr) -> bool {
    addr.is_private() || addr.is_link_local() || addr.is_loopback()
}

fn discover(target: Ipv4Addr) -> io::Result<()> {
    let socket = if target.is_loopback() {
        UdpSocket::bind((Ipv4Addr::LOCALHOST, 0))?
    } else {
        UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0))?
    };
    let broadcast = target.is_broadcast();
    socket.set_broadcast(broadcast)?;
    for model in [Model::Ps4, Model::Ps5] {
        let (port, version) = model.wire();
        let request = format!("SRCH * HTTP/1.1\ndevice-discovery-protocol-version:{version}\n\0");
        socket.send_to(request.as_bytes(), SocketAddrV4::new(target, port))?;
        println!("sent {} to {target}:{port}", model.label());
    }

    let deadline = Instant::now() + Duration::from_millis(1500);
    let mut found = BTreeMap::new();
    let mut buffer = [0; 4096];
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            break;
        }
        socket.set_read_timeout(Some(left))?;
        match socket.recv_from(&mut buffer) {
            Ok((size, SocketAddr::V4(peer))) => {
                let ip = *peer.ip();
                if (broadcast && !is_local_address(ip)) || (!broadcast && ip != target) {
                    continue;
                }
                if let Some(console) = parse_reply(&buffer[..size]) {
                    let key = (console.model, console.id.clone());
                    found.insert(key, (ip, console));
                }
            }
            Ok(_) => {}
            Err(err) if matches!(err.kind(), io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock) => {
                break;
            }
            Err(err) if matches!(err.kind(), io::ErrorKind::ConnectionReset | io::ErrorKind::Interrupted) => {
                continue;
            }
            Err(err) => return Err(err),
        }
    }

    for (ip, console) in found.values() {
        println!(
            "found {} {} {} {} {}",
            console.model.label(), ip, console.state, console.id, console.name
        );
    }
    println!("found_count {}", found.len());
    Ok(())
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let target = match args.next().as_deref() {
        None | Some("--broadcast") => Ipv4Addr::BROADCAST,
        Some(address) => {
            let address: Ipv4Addr = address.parse()?;
            if !is_local_address(address) {
                return Err("Specify a private, link-local or loopback IPv4 address.".into());
            }
            address
        }
    };
    if args.next().is_some() {
        return Err("Usage: ps_discovery [--broadcast | local IPv4 address]".into());
    }
    discover(target)?;
    Ok(())
}
