//! Logging: the usual stderr log, plus an optional connection log file for bug reports.
//!
//! The release build has no console window, so when a connection fails there is nothing to
//! send along with a report. The file is strictly opt-in (a switch under *More → Picture and
//! connection*), starts afresh each time it is switched on or XMouse starts, stops growing at
//! [`MAX_LOG_BYTES`], and everything written to it goes through [`redact`] first: the session's
//! ICE credentials and certificate fingerprints, anything that looks like a token, and public
//! internet addresses are taken out. Addresses on the home network stay, because they are what
//! a connection problem at home is diagnosed with.

use std::io::Write;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use log::{Level, LevelFilter, Log, Metadata, Record};

/// The log file stops growing here; one line saying so is the last thing written.
pub const MAX_LOG_BYTES: u64 = 2 * 1024 * 1024;

pub const LOG_FILE_NAME: &str = "xmouse.log";

/// Where the connection log is written, for a given config folder.
pub fn log_path(config_dir: &Path) -> PathBuf {
    config_dir.join(LOG_FILE_NAME)
}

/// The same place as the user sees it in the settings (without their real folder names).
pub fn log_path_hint() -> String {
    if std::env::var_os("XMOUSE_CONFIG_DIR").is_some() {
        format!("{LOG_FILE_NAME} in the config folder")
    } else if cfg!(windows) {
        format!("%APPDATA%\\XMouse\\config\\{LOG_FILE_NAME}")
    } else {
        format!("{LOG_FILE_NAME} in XMouse's config folder")
    }
}

// ---------------------------------------------------------------------------- redaction

/// Public addresses seen so far. Each is replaced by a numbered tag, so a log still shows
/// which lines talk about the same address without saying what it is.
#[derive(Default)]
pub struct Redactor {
    public: Vec<IpAddr>,
}

/// More distinct addresses than this in one log are not told apart any more.
const MAX_TAGGED_ADDRESSES: usize = 64;

impl Redactor {
    fn tag(&mut self, ip: IpAddr) -> String {
        let n = match self.public.iter().position(|p| *p == ip) {
            Some(i) => i + 1,
            None if self.public.len() < MAX_TAGGED_ADDRESSES => {
                self.public.push(ip);
                self.public.len()
            }
            None => return "[public-ip]".into(),
        };
        format!("[public-ip-{n}]")
    }

    /// One log message, made safe to write to the file.
    pub fn redact(&mut self, msg: &str) -> String {
        let s = strip_secrets(msg);
        let s = strip_long_tokens(&s);
        let s = self.mask_addresses(&s);
        strip_user_folder(&s)
    }

    fn mask_addresses(&mut self, s: &str) -> String {
        let b = s.as_bytes();
        let part = |c: u8| c.is_ascii_hexdigit() || c == b':' || c == b'.';
        let word = |c: u8| c.is_ascii_alphanumeric() || c == b'_';
        let mut out = String::with_capacity(s.len());
        let mut i = 0;
        let mut copied = 0;
        while i < b.len() {
            if !part(b[i]) || (i > 0 && word(b[i - 1])) {
                i += 1;
                continue;
            }
            let mut end = i;
            while end < b.len() && part(b[end]) {
                end += 1;
            }
            // Not an address when it runs straight on into a word ("deadbeef_x", "1.2.3.4x").
            if end < b.len() && word(b[end]) {
                i = end;
                continue;
            }
            if let Some((ip, len)) = address_at(&s[i..end]) {
                if !is_home_network(ip) {
                    out.push_str(&s[copied..i]);
                    out.push_str(&self.tag(ip));
                    copied = i + len;
                }
            }
            i = end;
        }
        out.push_str(&s[copied..]);
        out
    }
}

/// An address at the start of `run` (characters of addresses only) and how long it is there.
/// The rest of the run is then a port (`1.2.3.4:9002`) or sentence punctuation.
fn address_at(run: &str) -> Option<(IpAddr, usize)> {
    let trimmed = run.trim_end_matches(['.', ':']);
    if trimmed.contains('.') && !trimmed.contains("::") {
        let host = trimmed.split(':').next()?;
        if let Ok(v4) = host.parse::<Ipv4Addr>() {
            return Some((IpAddr::V4(v4), host.len()));
        }
    }
    if trimmed.matches(':').count() >= 2 {
        if let Ok(v6) = trimmed.parse::<Ipv6Addr>() {
            return Some((IpAddr::V6(v6), trimmed.len()));
        }
    }
    None
}

/// Addresses that say nothing about where the user lives: the home network's private ranges,
/// this machine, link-local and multicast.
pub fn is_home_network(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            let o = v4.octets();
            v4.is_private()
                || v4.is_loopback()
                || v4.is_link_local()
                || v4.is_unspecified()
                || v4.is_broadcast()
                || v4.is_multicast()
                // 100.64.0.0/10: carrier-grade NAT, private to the provider's network.
                || (o[0] == 100 && (o[1] & 0xC0) == 64)
        }
        IpAddr::V6(v6) => {
            if let Some(v4) = v6.to_ipv4_mapped() {
                return is_home_network(IpAddr::V4(v4));
            }
            let first = v6.segments()[0];
            v6.is_loopback()
                || v6.is_unspecified()
                || v6.is_multicast()
                || (first & 0xFFC0) == 0xFE80 // link-local
                || (first & 0xFE00) == 0xFC00 // unique local
        }
    }
}

/// Session secrets in SDP and candidate lines: ICE user name and password (with them a third
/// party on the path could answer connectivity checks) and the DTLS certificate fingerprints.
fn strip_secrets(msg: &str) -> String {
    let mut s = msg.to_string();
    // The value runs to the end of the SDP line: a real line break, or an escaped one when
    // the SDP is logged inside JSON.
    for key in ["ice-pwd:", "ice-ufrag:", "fingerprint:"] {
        s = replace_values(&s, key, |c| matches!(c, '\r' | '\n' | '\\' | '"'));
    }
    // "… generation 0 ufrag AbCd network-cost 999" in candidate lines.
    replace_values(&s, " ufrag ", |c| c.is_whitespace() || matches!(c, '\\' | '"'))
}

fn replace_values(s: &str, key: &str, ends: impl Fn(char) -> bool) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(at) = rest.find(key) {
        let value = &rest[at + key.len()..];
        let len = value.find(&ends).unwrap_or(value.len());
        out.push_str(&rest[..at + key.len()]);
        if len > 0 {
            out.push_str("[removed]");
        }
        rest = &value[len..];
    }
    out.push_str(rest);
    out
}

/// A token is never logged on purpose; this makes sure one that slips into a message (an
/// error body, a URL) is useless: any long unbroken run of token characters is cut out.
fn strip_long_tokens(s: &str) -> String {
    const LONGEST_KEPT: usize = 31;
    let token = |c: char| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '+' | '=');
    let mut out = String::with_capacity(s.len());
    let mut run_start = None;
    for (i, c) in s.char_indices() {
        match (token(c), run_start) {
            (true, None) => run_start = Some(i),
            (false, Some(start)) => {
                push_token_run(&mut out, &s[start..i], LONGEST_KEPT);
                run_start = None;
                out.push(c);
            }
            (false, None) => out.push(c),
            (true, Some(_)) => {}
        }
    }
    if let Some(start) = run_start {
        push_token_run(&mut out, &s[start..], LONGEST_KEPT);
    }
    out
}

fn push_token_run(out: &mut String, run: &str, longest_kept: usize) {
    if run.len() > longest_kept {
        out.push_str("[removed]");
    } else {
        out.push_str(run);
    }
}

/// `C:\Users\<name>\…` → `C:\Users\[user]\…`: the Windows account name is often a real name.
fn strip_user_folder(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    loop {
        let lower = rest.to_ascii_lowercase();
        let Some(at) = ["\\users\\", "/users/"]
            .iter()
            .filter_map(|k| lower.find(k))
            .min()
        else {
            break;
        };
        let name_start = at + "\\users\\".len();
        let name = &rest[name_start..];
        let len = name.find(['\\', '/', '"', '\'']).unwrap_or(name.len());
        out.push_str(&rest[..name_start]);
        out.push_str("[user]");
        rest = &name[len..];
    }
    out.push_str(rest);
    out
}

// ---------------------------------------------------------------------------- the file

/// A writer that stops at a size limit. The line that would cross it is dropped whole, a
/// note is written in its place, and nothing follows.
pub struct Capped<W: Write> {
    out: W,
    written: u64,
    limit: u64,
    full: bool,
}

const FULL_NOTE: &str = "(the log is full; switch it off and on again to start a new one)\n";

impl<W: Write> Capped<W> {
    pub fn new(out: W, limit: u64) -> Self {
        Self {
            out,
            written: 0,
            limit,
            full: false,
        }
    }

    pub fn write_line(&mut self, line: &str) {
        if self.full {
            return;
        }
        let size = line.len() as u64 + 1;
        // Room for the note is kept back, so the file never passes the limit.
        if self.written + size + FULL_NOTE.len() as u64 > self.limit {
            self.full = true;
            let _ = self.out.write_all(FULL_NOTE.as_bytes());
            let _ = self.out.flush();
            return;
        }
        if self
            .out
            .write_all(line.as_bytes())
            .and_then(|_| self.out.write_all(b"\n"))
            .and_then(|_| self.out.flush())
            .is_ok()
        {
            self.written += size;
        }
    }

    pub fn into_inner(self) -> W {
        self.out
    }
}

struct Sink {
    path: PathBuf,
    file: Option<Capped<std::fs::File>>,
    redactor: Redactor,
}

static SINK: OnceLock<Mutex<Sink>> = OnceLock::new();

/// What goes into the file: XMouse's own messages and the ICE library's at info level (which
/// address pairs were tried), warnings and errors from everything else.
fn file_wants(level: Level, target: &str) -> bool {
    if target.starts_with("xmouse") || target.starts_with("webrtc_ice") {
        level <= Level::Info
    } else {
        level <= Level::Warn
    }
}

struct Logger {
    stderr: env_logger::Logger,
}

impl Log for Logger {
    fn enabled(&self, m: &Metadata) -> bool {
        self.stderr.enabled(m) || file_wants(m.level(), m.target())
    }

    fn log(&self, record: &Record) {
        if self.stderr.matches(record) {
            self.stderr.log(record);
        }
        if !file_wants(record.level(), record.target()) {
            return;
        }
        let Some(sink) = SINK.get() else { return };
        let mut sink = sink.lock().unwrap_or_else(|e| e.into_inner());
        let Sink { file, redactor, .. } = &mut *sink;
        if let Some(file) = file {
            let msg = redactor.redact(&record.args().to_string());
            file.write_line(&format!(
                "{} {:5} {}: {msg}",
                clock(),
                record.level(),
                record.target()
            ));
        }
    }

    fn flush(&self) {
        self.stderr.flush();
    }
}

/// UTC time of day, enough to line a log up with what the user saw.
fn clock() -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default();
    let s = now.as_secs() % 86_400;
    format!(
        "{:02}:{:02}:{:02}.{:03}",
        s / 3600,
        s / 60 % 60,
        s % 60,
        now.subsec_millis()
    )
}

/// Install the logger: stderr exactly as before (filter from `RUST_LOG`, or our default), and
/// the connection log file if the user has switched it on.
pub fn init(config_dir: &Path, file_enabled: bool) {
    let stderr = env_logger::Builder::from_env(
        env_logger::Env::default()
            .default_filter_or("info,webrtc=warn,webrtc_ice=warn,webrtc_sctp=warn"),
    )
    .build();
    let stderr_level = stderr.filter();
    let _ = SINK.set(Mutex::new(Sink {
        path: log_path(config_dir),
        file: None,
        redactor: Redactor::default(),
    }));
    if log::set_boxed_logger(Box::new(Logger { stderr })).is_ok() {
        log::set_max_level(stderr_level.max(LevelFilter::Info));
    }
    set_file_enabled(file_enabled);
}

/// Start or stop the connection log. Starting always begins a new, empty file.
pub fn set_file_enabled(on: bool) {
    let Some(sink) = SINK.get() else { return };
    {
        let mut sink = sink.lock().unwrap_or_else(|e| e.into_inner());
        if on == sink.file.is_some() {
            return;
        }
        sink.redactor = Redactor::default();
        sink.file = if on {
            if let Some(dir) = sink.path.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            std::fs::File::create(&sink.path)
                .ok()
                .map(|f| Capped::new(f, MAX_LOG_BYTES))
        } else {
            None
        };
    }
    if on {
        log::info!(
            "XMouse {} connection log (public addresses and session secrets are left out)",
            env!("CARGO_PKG_VERSION")
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sdp_secrets_are_removed() {
        let sdp = "v=0\r\na=ice-ufrag:AbCd\r\na=ice-pwd:0123456789abcdefghijkl\r\n\
                   a=fingerprint:sha-256 AA:BB:CC:DD:EE:FF:00:11\r\na=setup:actpass\r\n";
        let out = Redactor::default().redact(sdp);
        assert!(!out.contains("AbCd") && !out.contains("0123456789abcdefghijkl"));
        assert!(!out.contains("AA:BB") && !out.contains("sha-256"));
        assert!(out.contains("a=ice-ufrag:[removed]\r\n"));
        assert!(out.contains("a=ice-pwd:[removed]\r\n"));
        assert!(out.contains("a=fingerprint:[removed]\r\na=setup:actpass"));

        // The same SDP inside JSON, line breaks escaped.
        let json = r#"{"sdp":"v=0\r\na=ice-pwd:secretsecretsecret\r\na=mid:0"}"#;
        let out = Redactor::default().redact(json);
        assert_eq!(out, r#"{"sdp":"v=0\r\na=ice-pwd:[removed]\r\na=mid:0"}"#);

        let cand = "candidate:1 1 udp 2130706431 192.168.1.20 50000 typ host ufrag XyZ9 network-cost 10";
        let out = Redactor::default().redact(cand);
        assert!(!out.contains("XyZ9"));
        assert!(out.contains("192.168.1.20 50000 typ host ufrag [removed] network-cost"));
    }

    #[test]
    fn tokens_are_removed() {
        let token = "eyJhbGciOiJSUzI1NiIsInR5cCI6IkpXVCJ9abcdefghijklmnop";
        let out = Redactor::default().redact(&format!("HTTP 401 {{\"userToken\":\"{token}\"}}"));
        assert_eq!(out, "HTTP 401 {\"userToken\":\"[removed]\"}");
        let out = Redactor::default().redact(&format!("Authorization: Bearer {token}"));
        assert!(!out.contains("eyJ"));
        // Ordinary words and numbers are not long enough to be taken for one.
        let plain = "transceiver mid=Some(\"1\") kind=video direction=recvonly bytes=123456";
        assert_eq!(Redactor::default().redact(plain), plain);
    }

    #[test]
    fn public_addresses_are_masked_and_home_ones_kept() {
        let mut r = Redactor::default();
        let line = "pair 192.168.1.20:50000 -> 203.0.113.7:9002, also 10.0.0.5, 172.16.4.1, \
                    169.254.3.3 and 203.0.113.7.";
        assert_eq!(
            r.redact(line),
            "pair 192.168.1.20:50000 -> [public-ip-1]:9002, also 10.0.0.5, 172.16.4.1, \
             169.254.3.3 and [public-ip-1]."
        );
        // A second address gets its own number; the first keeps its own.
        assert_eq!(
            r.redact("a=candidate:1 1 UDP 1 198.51.100.9 9002 typ host"),
            "a=candidate:1 1 UDP 1 [public-ip-2] 9002 typ host"
        );
        assert_eq!(r.redact("again 203.0.113.7"), "again [public-ip-1]");
    }

    #[test]
    fn ipv6_addresses() {
        let mut r = Redactor::default();
        // Teredo carries the home's public IPv4 address inside it.
        let teredo = "a=candidate:2 1 UDP 1 2001:0:4136:e378:8000:63bf:3fff:fdd2 9002 typ host";
        assert_eq!(
            r.redact(teredo),
            "a=candidate:2 1 UDP 1 [public-ip-1] 9002 typ host"
        );
        assert_eq!(
            r.redact("from [2a02:1234::1]:3074"),
            "from [[public-ip-2]]:3074"
        );
        let home = "fe80::1c2d:3e4f:5a6b:7c8d and fd12:3456:789a::1 and ::1";
        assert_eq!(r.redact(home), home);
        // Things with colons that are not addresses.
        let other = "webrtc_ice::agent::agent_internal at 12:34:56 mac aa:bb:cc:dd:ee:ff";
        assert_eq!(r.redact(other), other);
    }

    #[test]
    fn not_everything_with_dots_is_an_address() {
        let mut r = Redactor::default();
        let line = "XMouse 1.2.0 starting, took 3.5 ms, clientSdkVersion 8.5.3";
        assert_eq!(r.redact(line), line);
    }

    #[test]
    fn user_folder_is_masked() {
        let out = Redactor::default().redact(r"could not open C:\Users\Jane Doe\AppData\x.json");
        assert_eq!(out, r"could not open C:\Users\[user]\AppData\x.json");
    }

    #[test]
    fn home_network_ranges() {
        for ip in ["192.168.0.61", "10.1.2.3", "172.31.0.1", "100.64.0.1", "127.0.0.1", "fe80::1", "fd00::1"] {
            assert!(is_home_network(ip.parse().unwrap()), "{ip}");
        }
        for ip in ["8.8.8.8", "172.32.0.1", "100.128.0.1", "2001:db8::1", "2001:0:4136:e378::1"] {
            assert!(!is_home_network(ip.parse().unwrap()), "{ip}");
        }
    }

    #[test]
    fn the_log_stops_at_its_limit() {
        let mut log = Capped::new(Vec::new(), 200);
        for i in 0..100 {
            log.write_line(&format!("line number {i}"));
        }
        let text = String::from_utf8(log.into_inner()).unwrap();
        assert!(text.len() <= 200, "{} bytes", text.len());
        assert!(text.starts_with("line number 0\nline number 1\n"));
        assert!(text.ends_with(FULL_NOTE));
        assert_eq!(text.matches("the log is full").count(), 1);
        // Whole lines only.
        assert!(text.lines().all(|l| l.starts_with("line number ") || l.starts_with('(')));
    }

    #[test]
    fn file_gets_ice_details_but_not_other_chatter() {
        assert!(file_wants(Level::Info, "xmouse::stream"));
        assert!(file_wants(Level::Info, "webrtc_ice::agent"));
        assert!(!file_wants(Level::Debug, "xmouse::stream"));
        assert!(!file_wants(Level::Info, "webrtc_sctp::association"));
        assert!(file_wants(Level::Warn, "reqwest"));
    }
}
