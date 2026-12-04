//! Reaching the Xbox straight across the home network.
//!
//! The remote play service hands us the console's candidates as the console sees itself
//! from the internet: often only a Teredo (IPv6 tunnel) address whose embedded IPv4 address
//! is the router's *public* one. On a router that doesn't loop such traffic back inside, the
//! PC can't reach the console that way even though both are plugged into the same switch.
//! Knowing the console's own address on the home network lets us offer it as one more
//! candidate, and the connection then simply goes across the LAN.
//!
//! The address is the one typed into the settings, or found with the console's local
//! discovery protocol (a UDP broadcast on port 5050 that every Xbox on the network answers
//! with its name).
//!
//! This module also decides which of the console's candidates are used at all: at home only
//! the ones on the home network, away from home everything (see [`remote_candidates`]).

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, UdpSocket};
use std::time::{Duration, Instant};

use serde_json::json;

use crate::xhome::{expand_teredo, IceCandidate};

/// UDP port the console's discovery service listens on.
const DISCOVERY_PORT: u16 = 5050;
/// Port of the console's remote play socket; the same one it puts in its own candidates.
pub const STREAM_PORT: u16 = 9002;
/// Longest a discovery may take. It runs alongside the connection set-up, which takes about
/// as long by itself, so nobody waits for it in practice.
pub const DISCOVERY_WAIT: Duration = Duration::from_millis(1500);

// ---------------------------------------------------------------------------- addresses

fn private_v4(ip: Ipv4Addr) -> bool {
    ip.is_private() || ip.is_link_local()
}

fn private_v6(ip: Ipv6Addr) -> bool {
    let first = ip.segments()[0];
    (first & 0xFE00) == 0xFC00 || (first & 0xFFC0) == 0xFE80
}

fn is_teredo(ip: Ipv6Addr) -> bool {
    ip.segments()[0] == 0x2001 && ip.segments()[1] == 0
}

/// The "Xbox IP address" setting: empty means not set; otherwise it must be an address on a
/// home network (a private or link-local IPv4 or IPv6 address), so a typo or a pasted public
/// address can never send the connection attempt somewhere on the internet.
pub fn parse_console_address(text: &str) -> Result<Option<IpAddr>, &'static str> {
    let text = text.trim();
    if text.is_empty() {
        return Ok(None);
    }
    let text = text
        .strip_prefix('[')
        .and_then(|t| t.strip_suffix(']'))
        .unwrap_or(text);
    let ip: IpAddr = text
        .parse()
        .map_err(|_| "That is not an IP address. It looks like 192.168.1.20.")?;
    let private = match ip {
        IpAddr::V4(v4) => private_v4(v4),
        IpAddr::V6(v6) => private_v6(v6),
    };
    if private {
        Ok(Some(ip))
    } else {
        Err("That is not an address on a home network. It looks like 192.168.1.20.")
    }
}

/// Is `ip` on the same home network as this PC (whose own addresses are `local`)?
///
/// Private ranges always are. A public address is when it shares its subnet with one of
/// ours: home IPv6 gives every device a public address out of one /64, and a few networks do
/// the same with IPv4. Teredo addresses never are: their first 64 bits name the tunnel
/// server, not a network.
pub fn on_home_network(ip: IpAddr, local: &[IpAddr]) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            private_v4(v4)
                || v4.is_loopback()
                || local.iter().any(|l| match l {
                    IpAddr::V4(l) => l.octets()[..3] == v4.octets()[..3],
                    IpAddr::V6(_) => false,
                })
        }
        IpAddr::V6(v6) => {
            if is_teredo(v6) {
                return false;
            }
            private_v6(v6)
                || v6.is_loopback()
                || local.iter().any(|l| match l {
                    IpAddr::V6(l) => !is_teredo(*l) && l.segments()[..4] == v6.segments()[..4],
                    IpAddr::V4(_) => false,
                })
        }
    }
}

/// The connection address in an ICE candidate line (`candidate:1 1 udp 2130706431 <address> …`).
fn candidate_address(candidate: &str) -> Option<&str> {
    candidate.split_whitespace().nth(4)
}

/// The IP addresses in a list of candidates (ours, to learn which networks this PC is on).
pub fn candidate_ips(candidates: &[IceCandidate]) -> Vec<IpAddr> {
    candidates
        .iter()
        .filter_map(|c| candidate_address(&c.candidate)?.parse().ok())
        .collect()
}

/// A host candidate for the console's address on the home network, in the console's own
/// format. Highest priority, so this path wins whenever it works.
pub fn lan_candidate(ip: IpAddr) -> IceCandidate {
    IceCandidate {
        candidate: format!("a=candidate:20 1 UDP 2130706431 {ip} {STREAM_PORT} typ host "),
        sdp_mid: Some(json!("0")),
        sdp_mline_index: Some(json!("0")),
    }
}

/// The console addresses to try, from what the service signalled.
///
/// * At home (`away == false`): only the candidates on the home network. Nothing is sent
///   towards the internet, so no connection attempt depends on the router's public address.
/// * Away from home: everything, plus the public IPv4 address and port hidden in a Teredo
///   address, exactly as before there was a choice.
///
/// Either way the console's known home address (`lan`) goes first; when the PC is not at
/// home after all it simply doesn't answer and the others are used.
pub fn remote_candidates(
    signalled: Vec<IceCandidate>,
    away: bool,
    lan: Option<IpAddr>,
    local: &[IpAddr],
) -> Vec<IceCandidate> {
    let mut out = if away {
        expand_teredo(signalled)
    } else {
        signalled
            .into_iter()
            .filter(|c| match candidate_address(&c.candidate) {
                // A name the console announces on the local network only.
                Some(a) if a.ends_with(".local") => true,
                Some(a) => a
                    .parse::<IpAddr>()
                    .is_ok_and(|ip| on_home_network(ip, local)),
                None => false,
            })
            .collect()
    };
    if let Some(ip) = lan {
        let listed = out.iter().any(|c| {
            let mut parts = c.candidate.split_whitespace().skip(4);
            parts.next().and_then(|a| a.parse::<IpAddr>().ok()) == Some(ip)
                && parts.next() == Some("9002")
        });
        if !listed {
            out.insert(0, lan_candidate(ip));
        }
    }
    out
}

// ---------------------------------------------------------------------------- discovery

#[derive(Clone, Debug, PartialEq)]
pub struct LanConsole {
    pub name: String,
    pub ip: Ipv4Addr,
}

/// Discovery request: header (type 0xDD00, payload length, version 0) and payload (flags 0,
/// client type 3 = Windows desktop, protocol versions 0..=2). All big-endian.
fn discovery_request() -> Vec<u8> {
    let mut payload = Vec::new();
    payload.extend_from_slice(&0u32.to_be_bytes()); // flags
    payload.extend_from_slice(&3u16.to_be_bytes()); // client type
    payload.extend_from_slice(&0u16.to_be_bytes()); // lowest version
    payload.extend_from_slice(&2u16.to_be_bytes()); // highest version
    let mut pkt = Vec::new();
    pkt.extend_from_slice(&0xDD00u16.to_be_bytes());
    pkt.extend_from_slice(&(payload.len() as u16).to_be_bytes());
    pkt.extend_from_slice(&0u16.to_be_bytes());
    pkt.extend_from_slice(&payload);
    pkt
}

/// The console name from a discovery response (type 0xDD01), if the packet is one.
fn parse_response(b: &[u8]) -> Option<String> {
    if b.len() < 6 || u16::from_be_bytes([b[0], b[1]]) != 0xDD01 {
        return None;
    }
    // header (6) + flags (4) + client type (2), then the name: u16 length, bytes, NUL.
    let p = 6 + 4 + 2;
    let len = u16::from_be_bytes([*b.get(p)?, *b.get(p + 1)?]) as usize;
    let name = std::str::from_utf8(b.get(p + 2..p + 2 + len)?).ok()?;
    Some(name.trim().to_string())
}

/// A name from the network, safe to put in a log line: no control characters (a reply can
/// carry anything, including line breaks that would fake log entries) and not endless.
fn printable(name: &str) -> String {
    name.chars()
        .filter(|c| !c.is_control())
        .take(40)
        .collect()
}

/// The console to connect to among those that answered: the one whose name is exactly the
/// name the service lists for the chosen console. Never "the only one that answered" (that
/// could be another Xbox in the house, or anything else that speaks the protocol), and not
/// when two consoles share the name.
pub fn pick(found: &[LanConsole], name: &str) -> Option<Ipv4Addr> {
    let name = name.trim();
    if name.is_empty() {
        return None;
    }
    let mut matching = found.iter().filter(|c| c.name == name);
    let first = matching.next()?;
    match matching.next() {
        Some(_) => None,
        None => Some(first.ip),
    }
}

/// Look for the console called `name` on the home network, for at most `wait` (capped at
/// [`DISCOVERY_WAIT`]). Blocking: call it from `spawn_blocking`.
pub fn discover(name: &str, wait: Duration) -> Option<Ipv4Addr> {
    let found = match discover_all(wait.min(DISCOVERY_WAIT)) {
        Ok(found) => found,
        Err(e) => {
            log::info!("looking for the console on the home network failed: {e}");
            return None;
        }
    };
    let ip = pick(&found, name);
    match ip {
        Some(ip) => log::info!("console found on the home network at {ip}"),
        None => log::info!(
            "console not found on the home network ({} other answer(s))",
            found.len()
        ),
    }
    ip
}

fn discover_all(wait: Duration) -> std::io::Result<Vec<LanConsole>> {
    let sock = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0))?;
    sock.set_broadcast(true)?;
    sock.set_read_timeout(Some(Duration::from_millis(100)))?;
    let req = discovery_request();
    let targets: [SocketAddr; 2] = [
        (Ipv4Addr::BROADCAST, DISCOVERY_PORT).into(),
        (Ipv4Addr::new(239, 255, 255, 250), DISCOVERY_PORT).into(),
    ];
    let mut found: Vec<LanConsole> = Vec::new();
    let start = Instant::now();
    let mut next_send = start;
    let mut buf = [0u8; 2048];
    while start.elapsed() < wait {
        // A few repeats: UDP broadcasts get lost on busy Wi-Fi.
        if Instant::now() >= next_send {
            for t in &targets {
                if let Err(e) = sock.send_to(&req, t) {
                    log::debug!("console discovery: sending to {t} failed: {e}");
                }
            }
            next_send = Instant::now() + Duration::from_millis(400);
        }
        // Answers count only from addresses a home network uses, and only the first few:
        // a flood of replies must not grow the list without end.
        if let Ok((n, SocketAddr::V4(from))) = sock.recv_from(&mut buf) {
            let ip = *from.ip();
            if !private_v4(ip) || found.len() >= 16 || found.iter().any(|c| c.ip == ip) {
                continue;
            }
            if let Some(name) = parse_response(&buf[..n]) {
                log::info!("console discovery: \"{}\" at {ip}", printable(&name));
                found.push(LanConsole { name, ip });
            }
        }
    }
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cand(line: &str) -> IceCandidate {
        IceCandidate {
            candidate: line.into(),
            sdp_mid: Some(json!("0")),
            sdp_mline_index: Some(json!("0")),
        }
    }

    fn addresses(list: &[IceCandidate]) -> Vec<String> {
        list.iter()
            .map(|c| {
                let mut p = c.candidate.split_whitespace().skip(4);
                format!("{} {}", p.next().unwrap(), p.next().unwrap())
            })
            .collect()
    }

    const TEREDO: &str = "a=candidate:2 1 UDP 1 2001:0:4136:e378:8000:63bf:3fff:fdd2 9002 typ host ";

    #[test]
    fn console_address_setting() {
        assert_eq!(parse_console_address(""), Ok(None));
        assert_eq!(parse_console_address("   "), Ok(None));
        assert_eq!(
            parse_console_address(" 192.168.1.20 "),
            Ok(Some("192.168.1.20".parse().unwrap()))
        );
        for ok in ["10.0.0.7", "172.16.5.5", "169.254.10.1", "fd12:3456::9", "[fe80::1]"] {
            assert!(matches!(parse_console_address(ok), Ok(Some(_))), "{ok}");
        }
        // Public, special and malformed addresses are refused.
        for bad in [
            "8.8.8.8",
            "172.32.0.1",
            "127.0.0.1",
            "0.0.0.0",
            "255.255.255.255",
            "224.0.0.1",
            "2001:db8::1",
            "2001:0:4136:e378:8000:63bf:3fff:fdd2",
            "::1",
            "192.168.1",
            "192.168.1.20:9002",
            "xbox.local",
            "192.168.1.999",
        ] {
            assert!(parse_console_address(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn request_layout() {
        assert_eq!(
            discovery_request(),
            [0xDD, 0x00, 0, 10, 0, 0, 0, 0, 0, 0, 0, 3, 0, 0, 0, 2]
        );
    }

    fn response(name: &[u8]) -> Vec<u8> {
        let mut b = vec![0xDD, 0x01, 0, 0, 0, 2];
        b.extend_from_slice(&[0, 0, 0, 2]); // flags
        b.extend_from_slice(&[0, 1]); // client type
        b.extend_from_slice(&(name.len() as u16).to_be_bytes());
        b.extend_from_slice(name);
        b.push(0);
        b
    }

    #[test]
    fn parses_response_name() {
        assert_eq!(parse_response(&response(b"Xbox")).as_deref(), Some("Xbox"));
        assert_eq!(
            parse_response(&response("Wohnzimmer Xbox".as_bytes())).as_deref(),
            Some("Wohnzimmer Xbox")
        );
        // Not a response, cut short, a length that points past the end, not text.
        assert_eq!(parse_response(&[0xDD, 0x00, 0, 0, 0, 0]), None);
        assert_eq!(parse_response(&[0xDD, 0x01, 0, 0]), None);
        let mut long = response(b"Xbox");
        long[13] = 200;
        assert_eq!(parse_response(&long), None);
        assert_eq!(parse_response(&response(&[0xFF, 0xFE, 0xFD])), None);
    }

    #[test]
    fn names_are_safe_to_log() {
        assert_eq!(printable("Xbox\r\nERROR fake line\u{1b}[31m"), "XboxERROR fake line[31m");
        assert_eq!(printable(&"x".repeat(500)).len(), 40);
    }

    #[test]
    fn picks_only_an_exact_and_unique_name() {
        let a = LanConsole {
            name: "Living room".into(),
            ip: Ipv4Addr::new(192, 168, 1, 10),
        };
        let b = LanConsole {
            name: "Bedroom".into(),
            ip: Ipv4Addr::new(192, 168, 1, 11),
        };
        assert_eq!(pick(&[a.clone(), b.clone()], "Bedroom"), Some(b.ip));
        assert_eq!(pick(&[a.clone(), b.clone()], " Bedroom "), Some(b.ip));
        // Not a near match, and never just because it is the only one there.
        assert_eq!(pick(&[a.clone(), b.clone()], "bedroom"), None);
        assert_eq!(pick(&[a.clone()], "Other"), None);
        assert_eq!(pick(&[a.clone()], ""), None);
        assert_eq!(pick(&[], "Living room"), None);
        // Two consoles with the same name: no way to tell which is meant.
        let twin = LanConsole {
            name: "Living room".into(),
            ip: Ipv4Addr::new(192, 168, 1, 12),
        };
        assert_eq!(pick(&[a, twin], "Living room"), None);
    }

    #[test]
    fn home_network_test() {
        let local: Vec<IpAddr> = vec![
            "192.168.1.5".parse().unwrap(),
            "2a02:1234:5678:9a00::5".parse().unwrap(),
            "198.51.100.20".parse().unwrap(),
        ];
        for home in [
            "192.168.50.2",
            "10.9.9.9",
            "fe80::1",
            "fd00::2",
            "2a02:1234:5678:9a00:aaaa:bbbb:cccc:dddd",
            "198.51.100.77",
        ] {
            assert!(on_home_network(home.parse().unwrap(), &local), "{home}");
        }
        for away in [
            "203.0.113.4",
            "198.51.101.77",
            "2a02:1234:5678:9a01::1",
            "2001:0:4136:e378:8000:63bf:3fff:fdd2",
        ] {
            assert!(!on_home_network(away.parse().unwrap(), &local), "{away}");
        }
        // Two Teredo addresses share their first half without sharing a network.
        let teredo_pc: Vec<IpAddr> = vec!["2001:0:4136:e378:1111:2222:3333:4444".parse().unwrap()];
        assert!(!on_home_network(
            "2001:0:4136:e378:8000:63bf:3fff:fdd2".parse().unwrap(),
            &teredo_pc
        ));
    }

    #[test]
    fn at_home_only_home_network_candidates_are_used() {
        let signalled = vec![
            cand(TEREDO),
            cand("a=candidate:1 1 UDP 2122194687 192.168.1.61 9002 typ host "),
            cand("a=candidate:3 1 UDP 1685987071 203.0.113.80 3074 typ srflx raddr 192.168.1.61 rport 9002"),
            cand("a=candidate:4 1 UDP 100 2a02:1234:5678:9a00::61 9002 typ host "),
            cand("a=candidate:5 1 UDP 100 2a02:9999::61 9002 typ host "),
            cand("a=candidate:6 1 UDP 100 abcd1234.local 9002 typ host "),
            cand("a=end-of-candidates"),
        ];
        let local: Vec<IpAddr> = vec![
            "192.168.1.5".parse().unwrap(),
            "2a02:1234:5678:9a00::5".parse().unwrap(),
        ];
        let out = remote_candidates(signalled.clone(), false, None, &local);
        assert_eq!(
            addresses(&out),
            ["192.168.1.61 9002", "2a02:1234:5678:9a00::61 9002", "abcd1234.local 9002"]
        );
        // The known console address goes first; no Teredo guesses are made.
        let lan: IpAddr = "192.168.1.70".parse().unwrap();
        let out = remote_candidates(signalled.clone(), false, Some(lan), &local);
        assert_eq!(out.len(), 4);
        assert_eq!(out[0], lan_candidate(lan));
        assert!(out[0].candidate.contains(" 2130706431 192.168.1.70 9002 typ host"));
        // Already listed by the console itself: not added twice.
        let listed: IpAddr = "192.168.1.61".parse().unwrap();
        assert_eq!(remote_candidates(signalled, false, Some(listed), &local).len(), 3);
        // A console that only signals its internet-side addresses leaves nothing to try
        // at home unless its address is known.
        assert!(remote_candidates(vec![cand(TEREDO)], false, None, &local).is_empty());
        assert_eq!(
            addresses(&remote_candidates(vec![cand(TEREDO)], false, Some(lan), &local)),
            ["192.168.1.70 9002"]
        );
    }

    #[test]
    fn away_from_home_everything_is_used() {
        let signalled = vec![
            cand(TEREDO),
            cand("a=candidate:1 1 UDP 2122194687 192.168.1.61 9002 typ host "),
            cand("a=candidate:3 1 UDP 1685987071 203.0.113.80 3074 typ srflx raddr 192.168.1.61 rport 9002"),
        ];
        // The Teredo guesses are made even though the console lists IPv4 addresses: a private
        // one says nothing about being reachable from outside.
        let out = remote_candidates(signalled.clone(), true, None, &[]);
        assert_eq!(
            addresses(&out),
            [
                "192.0.2.45 9002",
                "192.0.2.45 40000",
                "2001:0:4136:e378:8000:63bf:3fff:fdd2 9002",
                "192.168.1.61 9002",
                "203.0.113.80 3074",
            ]
        );
        assert_eq!(out, expand_teredo(signalled.clone()));
        let lan: IpAddr = "192.168.1.70".parse().unwrap();
        let out = remote_candidates(signalled, true, Some(lan), &[]);
        assert_eq!(out.len(), 6);
        assert_eq!(out[0], lan_candidate(lan));
    }

    #[test]
    fn local_addresses_from_our_candidates() {
        let ours = vec![
            cand("candidate:1 1 udp 2130706431 192.168.1.5 50000 typ host"),
            cand("candidate:2 1 udp 2130706431 fd00::5 50000 typ host"),
            cand("candidate:3 1 udp 2130706431 abc.local 50000 typ host"),
        ];
        assert_eq!(
            candidate_ips(&ours),
            vec!["192.168.1.5".parse::<IpAddr>().unwrap(), "fd00::5".parse().unwrap()]
        );
    }
}
