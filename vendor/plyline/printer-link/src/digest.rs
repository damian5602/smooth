// SPDX-License-Identifier: AGPL-3.0-or-later
//! Uwierzytelnianie HTTP Digest (RFC 7616, MD5) – używa go PrusaLink.

use md5::{Digest, Md5};

#[derive(Debug, Clone, PartialEq)]
pub struct Challenge {
    pub realm: String,
    pub nonce: String,
    pub opaque: Option<String>,
    /// `auth`, jeśli serwer go oferuje.
    pub qop: Option<String>,
    /// Licznik użyć tego samego `nonce`.
    pub nc: u32,
}

/// Parsuje nagłówek `WWW-Authenticate: Digest realm="…", nonce="…", …`.
pub fn parse(header: &str) -> Option<Challenge> {
    let rest = header.trim().strip_prefix("Digest").or_else(|| header.trim().strip_prefix("digest"))?;
    let mut realm = None;
    let mut nonce = None;
    let mut opaque = None;
    let mut qop = None;
    for (k, v) in params(rest) {
        match k.to_ascii_lowercase().as_str() {
            "realm" => realm = Some(v),
            "nonce" => nonce = Some(v),
            "opaque" => opaque = Some(v),
            "qop" => qop = v.split(',').map(str::trim).find(|q| *q == "auth").map(str::to_string),
            _ => {}
        }
    }
    Some(Challenge { realm: realm?, nonce: nonce?, opaque, qop, nc: 0 })
}

/// Pary `klucz=wartość` (wartości w cudzysłowach mogą zawierać przecinki).
fn params(s: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut chars = s.chars().peekable();
    loop {
        while matches!(chars.peek(), Some(c) if c.is_whitespace() || *c == ',') {
            chars.next();
        }
        let key: String = std::iter::from_fn(|| chars.next_if(|c| *c != '=' && *c != ',')).collect();
        if key.trim().is_empty() {
            break;
        }
        if chars.next() != Some('=') {
            break;
        }
        let value = if chars.peek() == Some(&'"') {
            chars.next();
            let mut v = String::new();
            while let Some(c) = chars.next() {
                match c {
                    '\\' => v.extend(chars.next()),
                    '"' => break,
                    c => v.push(c),
                }
            }
            v
        } else {
            std::iter::from_fn(|| chars.next_if(|c| *c != ',')).collect::<String>().trim().to_string()
        };
        out.push((key.trim().to_string(), value));
    }
    out
}

fn md5_hex(s: &str) -> String {
    Md5::digest(s.as_bytes()).iter().map(|b| format!("{b:02x}")).collect()
}

/// Wartość nagłówka `Authorization` dla żądania `method uri`.
pub fn authorization(ch: &mut Challenge, user: &str, password: &str, method: &str, uri: &str, cnonce: &str) -> String {
    let ha1 = md5_hex(&format!("{user}:{}:{password}", ch.realm));
    let ha2 = md5_hex(&format!("{method}:{uri}"));
    let mut h = format!(r#"Digest username="{user}", realm="{}", nonce="{}", uri="{uri}""#, ch.realm, ch.nonce);
    let response = match &ch.qop {
        Some(qop) => {
            ch.nc += 1;
            let nc = format!("{:08x}", ch.nc);
            h.push_str(&format!(r#", qop={qop}, nc={nc}, cnonce="{cnonce}""#));
            md5_hex(&format!("{ha1}:{}:{nc}:{cnonce}:{qop}:{ha2}", ch.nonce))
        }
        None => md5_hex(&format!("{ha1}:{}:{ha2}", ch.nonce)),
    };
    h.push_str(&format!(r#", response="{response}""#));
    if let Some(o) = &ch.opaque {
        h.push_str(&format!(r#", opaque="{o}""#));
    }
    h.push_str(", algorithm=MD5");
    h
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rfc2617_example() {
        // Przykład z RFC 2617, rozdz. 3.5.
        let mut ch = parse(r#"Digest realm="testrealm@host.com", qop="auth,auth-int", nonce="dcd98b7102dd2f0e8b11d0f600bfb0c093", opaque="5ccc069c403ebaf9f0171e9517f40e41""#).unwrap();
        assert_eq!(ch.qop.as_deref(), Some("auth"));
        let h = authorization(&mut ch, "Mufasa", "Circle Of Life", "GET", "/dir/index.html", "0a4f113b");
        assert!(h.contains(r#"response="6629fae49393a05397450978507c4ef1""#), "{h}");
        assert!(h.contains("nc=00000001"));
        assert!(h.contains(r#"opaque="5ccc069c403ebaf9f0171e9517f40e41""#));
    }

    #[test]
    fn without_qop() {
        let mut ch = parse(r#"Digest realm="Printer API", nonce="abc123""#).unwrap();
        assert_eq!(ch.qop, None);
        let h = authorization(&mut ch, "maker", "pass", "GET", "/api/v1/status", "x");
        let ha1 = md5_hex("maker:Printer API:pass");
        let ha2 = md5_hex("GET:/api/v1/status");
        assert!(h.contains(&format!(r#"response="{}""#, md5_hex(&format!("{ha1}:abc123:{ha2}")))));
    }
}
