//! IPv4 LAN discovery for PlayStation consoles.
//!
//! Discovery only identifies consoles on the local network. It does not wake,
//! pair with, authenticate to, or start a Remote Play session.

use std::{
    collections::BTreeMap,
    io,
    net::{Ipv4Addr, SocketAddr, SocketAddrV4, UdpSocket},
    time::{Duration, Instant},
};

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum Model {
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

    pub fn label(self) -> &'static str {
        match self {
            Self::Ps4 => "PS4",
            Self::Ps5 => "PS5",
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Console {
    pub model: Model,
    pub id: String,
    pub name: String,
    /// `on` or `standby`, as reported by the LAN discovery service.
    pub state: &'static str,
    pub address: Ipv4Addr,
}

pub fn parse_reply(packet: &[u8], address: Ipv4Addr) -> Option<Console> {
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
        address,
    })
}

fn is_local_address(addr: Ipv4Addr) -> bool {
    addr.is_private() || addr.is_link_local() || addr.is_loopback()
}

/// Search the local IPv4 broadcast domain for PS4 and PS5 consoles.
pub fn discover() -> io::Result<Vec<Console>> {
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0))?;
    socket.set_broadcast(true)?;
    socket.set_read_timeout(Some(Duration::from_millis(250)))?;

    for model in [Model::Ps4, Model::Ps5] {
        let (port, version) = model.wire();
        let request = format!(
            "SRCH * HTTP/1.1\ndevice-discovery-protocol-version:{version}\n\0"
        );
        socket.send_to(
            request.as_bytes(),
            SocketAddrV4::new(Ipv4Addr::BROADCAST, port),
        )?;
    }

    let deadline = Instant::now() + Duration::from_millis(1600);
    let mut found = BTreeMap::new();
    let mut buffer = [0; 4096];
    loop {
        if Instant::now() >= deadline {
            break;
        }
        match socket.recv_from(&mut buffer) {
            Ok((size, SocketAddr::V4(peer))) => {
                if !is_local_address(*peer.ip()) {
                    continue;
                }
                if let Some(console) = parse_reply(&buffer[..size], *peer.ip()) {
                    found.insert(
                        (console.model, console.id.clone()),
                        console,
                    );
                }
            }
            Ok(_) => {}
            Err(err)
                if matches!(
                    err.kind(),
                    io::ErrorKind::TimedOut
                        | io::ErrorKind::WouldBlock
                        | io::ErrorKind::ConnectionReset
                        | io::ErrorKind::Interrupted
                ) => {}
            Err(err) => return Err(err),
        }
    }
    Ok(found.into_values().collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_only_valid_ps_discovery_replies() {
        let reply = b"HTTP/1.1 200 OK\r\nHost-id: 012345ABCDEF\r\nHost-name: Living Room\r\nDevice-discovery-protocol-version: 00030010\r\n\r\n\0";
        let parsed = parse_reply(reply, Ipv4Addr::new(192, 168, 1, 20)).unwrap();
        assert_eq!(parsed.model, Model::Ps5);
        assert_eq!(parsed.id, "012345ABCDEF");
        assert_eq!(parsed.name, "Living Room");
        assert_eq!(parsed.state, "on");
        assert_eq!(parsed.address, Ipv4Addr::new(192, 168, 1, 20));
    }

    #[test]
    fn rejects_non_console_malformed_and_unsafe_names() {
        let not_console = b"HTTP/1.1 500 Error\r\nHost-id: 012345ABCDEF\r\nDevice-discovery-protocol-version: 00030010\r\n\r\n";
        assert!(parse_reply(not_console, Ipv4Addr::LOCALHOST).is_none());
        let bad_id = b"HTTP/1.1 200 OK\r\nHost-id: not-a-host\r\nDevice-discovery-protocol-version: 00030010\r\n\r\n";
        assert!(parse_reply(bad_id, Ipv4Addr::LOCALHOST).is_none());
        let unknown = b"HTTP/1.1 200 OK\r\nHost-id: 012345ABCDEF\r\nDevice-discovery-protocol-version: 00030011\r\n\r\n";
        assert!(parse_reply(unknown, Ipv4Addr::LOCALHOST).is_none());
    }
}
