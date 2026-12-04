//! The PSN account ID as people type it.
//!
//! Pairing a PlayStation needs the account's ID, which is a number, not the sign-in name.
//! People find it in different spellings (the plain number, or the same eight bytes as
//! base64 or hex), and many type their sign-in name first. This reads every spelling, turns
//! it into the one form every version of the PlayStation plugin understands (base64), and
//! says clearly when the text is not an account ID at all, before any pairing is tried.
//! Nothing here talks to a console; the plugin does all of that.

/// What to say when the text is no account ID. Nearly always it is the sign-in name.
pub const NOT_AN_ACCOUNT_ID: &str = "That is not a PSN account ID. It is not your sign-in name or \
     e-mail address: it is a long number, or 12 characters ending in \"=\".";

const BASE64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// Read an account ID in any accepted spelling and return it as base64 (12 characters).
/// The error is a sentence for the user.
pub fn normalize_account_id(text: &str) -> Result<String, String> {
    let text = text.trim();
    if text.is_empty() {
        return Err("Enter your PSN account ID.".into());
    }
    let decimal = |digits: &str| -> Result<String, String> {
        let n: u64 = digits
            .trim()
            .parse()
            .map_err(|_| "That number is too large to be a PSN account ID.".to_string())?;
        // The eight bytes are the number with its lowest byte first.
        Ok(encode(n.to_le_bytes()))
    };
    if let Some(number) = text.strip_prefix("dec:") {
        if number.trim().is_empty() || !number.trim().bytes().all(|b| b.is_ascii_digit()) {
            return Err(NOT_AN_ACCOUNT_ID.into());
        }
        return decimal(number);
    }
    // Only digits: the account number itself. Exactly 16 digits is read as hex (below), like
    // the plugin does; real account numbers are longer.
    if text.len() != 16 && text.bytes().all(|b| b.is_ascii_digit()) {
        return decimal(text);
    }
    let hex = text
        .strip_prefix("0x")
        .or_else(|| text.strip_prefix("0X"))
        .unwrap_or(text);
    if hex.len() == 16 && hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        let mut id = [0u8; 8];
        for (i, byte) in id.iter_mut().enumerate() {
            *byte = u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).map_err(|_| NOT_AN_ACCOUNT_ID.to_string())?;
        }
        return Ok(encode(id));
    }
    decode(text).map(encode).ok_or_else(|| NOT_AN_ACCOUNT_ID.to_string())
}

/// Base64 of eight bytes: 11 characters and one `=`.
fn encode(id: [u8; 8]) -> String {
    let mut out = String::with_capacity(12);
    for chunk in id.chunks(3) {
        let b = [chunk[0], *chunk.get(1).unwrap_or(&0), *chunk.get(2).unwrap_or(&0)];
        let n = u32::from(b[0]) << 16 | u32::from(b[1]) << 8 | u32::from(b[2]);
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(BASE64[(n >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// Eight bytes from their base64 (with or without the closing `=`), or nothing.
fn decode(text: &str) -> Option<[u8; 8]> {
    let body = text.strip_suffix('=').unwrap_or(text);
    if body.len() != 11 {
        return None;
    }
    let mut bits: u128 = 0;
    for c in body.bytes() {
        let v = BASE64.iter().position(|&b| b == c)?;
        bits = bits << 6 | v as u128;
    }
    // 11 characters carry 66 bits: 64 of data and two spare ones, which must be zero.
    if bits & 3 != 0 {
        return None;
    }
    Some(((bits >> 2) as u64).to_be_bytes())
}

/// The console's IP address as typed: a plain IPv4 address, or empty for "search for it".
pub fn normalize_host(text: &str) -> Result<String, String> {
    let text = text.trim();
    if text.is_empty() {
        return Ok(String::new());
    }
    match text.parse::<std::net::Ipv4Addr>() {
        Ok(ip) if !ip.is_unspecified() && !ip.is_broadcast() && !ip.is_multicast() => Ok(ip.to_string()),
        _ => Err("An IP address looks like 192.168.1.50. Your console shows its own in its network settings.".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_spelling_of_one_account_gives_the_same_base64() {
        // Eight bytes 01 23 45 67 89 ab cd ef.
        let b64 = "ASNFZ4mrze8=";
        let number = u64::from_le_bytes([0x01, 0x23, 0x45, 0x67, 0x89, 0xab, 0xcd, 0xef]);
        for spelling in [
            b64.to_string(),
            "ASNFZ4mrze8".to_string(),
            "  ASNFZ4mrze8=\r\n".to_string(),
            "0123456789abcdef".to_string(),
            "0x0123456789ABCDEF".to_string(),
            number.to_string(),
            format!("dec:{number}"),
        ] {
            assert_eq!(normalize_account_id(&spelling).as_deref(), Ok(b64), "{spelling:?}");
        }
        assert_eq!(normalize_account_id("1234567890123456789").as_deref(), Ok("FYHpffQQIhE="));
        assert_eq!(normalize_account_id("0").as_deref(), Ok("AAAAAAAAAAA="));
        assert_eq!(normalize_account_id(&u64::MAX.to_string()).as_deref(), Ok("//////////8="));
        // Sixteen digits are hex, as in the plugin; "dec:" says otherwise.
        assert_eq!(normalize_account_id("1234567812345678").as_deref(), Ok("EjRWeBI0Vng="));
        assert_eq!(
            normalize_account_id("dec:1234567812345678").as_deref(),
            Ok(encode(1234567812345678u64.to_le_bytes()).as_str())
        );
    }

    #[test]
    fn a_sign_in_name_is_refused_with_an_explanation() {
        for name in [
            "Cool_Gamer-99",
            "xXDragonSlayerXx",
            "some.one@example.com",
            "hello",
            "ASNF",
            "ASNFZ4mrze8=ASNFZ4mrze8=",
            "ASNFZ4mrze9=", // spare bits set: not what any tool prints
            "0123456789abcde",
            "dec:",
            "dec:-5",
            "dec:12ab",
            "ää=ö",
            "\0\0\0",
        ] {
            assert_eq!(normalize_account_id(name), Err(NOT_AN_ACCOUNT_ID.to_string()), "{name:?}");
        }
        assert!(normalize_account_id("   ").unwrap_err().contains("Enter"));
        assert!(normalize_account_id("99999999999999999999999").unwrap_err().contains("too large"));
        assert!(normalize_account_id(&"A".repeat(5000)).is_err());
    }

    #[test]
    fn base64_round_trips() {
        for id in [[0u8; 8], [0xff; 8], [0xfb, 0xff, 0xfe, 0x3e, 0x3f, 0, 1, 2], [1, 2, 3, 4, 5, 6, 7, 8]] {
            let text = encode(id);
            assert_eq!(text.len(), 12);
            assert!(text.ends_with('=') && !text.ends_with("=="));
            assert_eq!(decode(&text), Some(id));
        }
        assert_eq!(encode([1, 2, 3, 4, 5, 6, 7, 8]), "AQIDBAUGBwg=");
    }

    #[test]
    fn the_console_address_is_one_ipv4_address_or_empty() {
        assert_eq!(normalize_host(" 192.168.1.50 ").as_deref(), Ok("192.168.1.50"));
        assert_eq!(normalize_host("").as_deref(), Ok(""));
        assert_eq!(normalize_host("  ").as_deref(), Ok(""));
        for bad in ["ps5", "192.168.1", "192.168.1.256", "192.168.1.50:9302", "fe80::1", "0.0.0.0", "255.255.255.255", "224.0.0.1"] {
            assert!(normalize_host(bad).is_err(), "{bad:?}");
        }
    }
}
