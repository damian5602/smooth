//! Browser authorization with a short-lived, loopback-only callback.
use super::{address, credential, request, scope, scoped_crypt, Assistant, Error, Request, Session};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use smooth_core::search::encode;
use std::{
    io::{BufRead, BufReader, Read, Write},
    net::{TcpListener, TcpStream},
    time::{Duration, Instant},
};
use windows::Win32::Security::Cryptography::*;

fn random() -> Result<String, Error> {
    let mut bytes = [0; 32];
    unsafe { BCryptGenRandom(None, &mut bytes, BCRYPT_USE_SYSTEM_PREFERRED_RNG).ok() }.map_err(|_| Error::Failed)?;
    Ok(URL_SAFE_NO_PAD.encode(bytes))
}

fn challenge(verifier: &str) -> Result<String, Error> {
    let mut digest = [0; 32];
    unsafe { BCryptHash(BCRYPT_SHA256_ALG_HANDLE, None, verifier.as_bytes(), &mut digest).ok() }.map_err(|_| Error::Failed)?;
    Ok(URL_SAFE_NO_PAD.encode(digest))
}

fn callback(stream: &mut TcpStream, state: &str) -> Option<String> {
    stream.set_read_timeout(Some(Duration::from_millis(500))).ok()?;
    let mut lines = BufReader::new(stream.take(8192)).lines();
    let line = lines.next()?.ok()?;
    let query = line.strip_prefix("GET /callback?")?.strip_suffix(" HTTP/1.1")?;
    let host = stream_host(&mut lines)?;
    if host != stream.local_addr().ok()?.to_string() {
        return None;
    }
    let mut code = None;
    let mut nonce = None;
    for (name, value) in url::form_urlencoded::parse(query.as_bytes()) {
        match name.as_ref() {
            "code" if code.is_none() => code = Some(value.into_owned()),
            "state" if nonce.is_none() => nonce = Some(value),
            "code" | "state" | "error" => return None,
            _ => {}
        }
    }
    code.filter(|s| nonce.as_deref() == Some(state) && credential(s))
}

fn stream_host(lines: &mut impl Iterator<Item = std::io::Result<String>>) -> Option<String> {
    let mut host = None;
    for line in lines {
        let line = line.ok()?;
        if line.is_empty() {
            return host;
        }
        let (key, value) = line.split_once(':')?;
        if key.eq_ignore_ascii_case("host") && host.replace(value.trim().to_owned()).is_some() {
            return None;
        }
    }
    None
}

#[derive(serde::Deserialize)]
struct Tokens {
    access_token: String,
    expires_in: u64,
    refresh_token: Option<String>,
}

fn exchange(url: &str, port: u16, grant: &str) -> Result<Tokens, Error> {
    let form = format!("client_id={}&{grant}", encode(&client(port)));
    let data = request(&format!("{url}/auth/token"), 65536, |_| {}, Request::Auth(&form)).map_err(|e| {
        if super::super::denied(&e) || e.code() == super::super::status(400) {
            Error::Denied
        } else {
            Error::Failed
        }
    })?;
    let tokens: Tokens = serde_json::from_slice(&data).map_err(|_| Error::Failed)?;
    if !credential(&tokens.access_token) || tokens.expires_in == 0 {
        return Err(Error::Failed);
    }
    Ok(tokens)
}

fn client(port: u16) -> String {
    format!("http://127.0.0.1:{port}/smooth")
}

pub fn revoke(a: &Assistant) {
    if address(&a.url).as_ref() != Some(&a.url) {
        return;
    }
    let Ok(data) = scoped_crypt(&scope(&a.url), &a.token, false) else { return };
    let Ok(stored) = String::from_utf8(data) else { return };
    if let Some((_, refresh)) = stored.split_once('\n') {
        let _ = request(&format!("{}/auth/revoke", a.url), 4096, |_| {}, Request::Auth(&format!("token={}", encode(refresh))));
    }
}

impl Session {
    fn cache(&mut self, tokens: Tokens) {
        self.access = Some((tokens.access_token, Instant::now() + Duration::from_secs(tokens.expires_in.min(86400).saturating_sub(30))));
    }

    pub(super) fn key(&mut self) -> Result<String, Error> {
        if let Some((key, expiry)) = &self.access {
            if *expiry > Instant::now() {
                return Ok(key.clone());
            }
        }
        let a = &self.account;
        let sealed = scoped_crypt(&scope(&a.url), &a.token, false).map_err(|_| Error::Denied)?;
        let stored = String::from_utf8(sealed).map_err(|_| Error::Denied)?;
        // Legacy long-lived tokens contain no whitespace.
        let Some((port, refresh)) = stored.split_once('\n') else {
            return credential(&stored).then_some(stored).ok_or(Error::Denied);
        };
        let tokens = exchange(&a.url, port.parse().map_err(|_| Error::Denied)?, &format!("grant_type=refresh_token&refresh_token={}", encode(refresh)))?;
        let key = tokens.access_token.clone();
        self.cache(tokens);
        Ok(key)
    }
}

pub fn login(url: &str, cancelled: impl Fn() -> bool, open: impl FnOnce(&str) -> bool) -> Result<Session, Error> {
    let url = address(url).ok_or(Error::Failed)?;
    let server = TcpListener::bind("127.0.0.1:0").map_err(|_| Error::Failed)?;
    server.set_nonblocking(true).map_err(|_| Error::Failed)?;
    let port = server.local_addr().map_err(|_| Error::Failed)?.port();
    let state = random()?;
    let verifier = random()?;
    let auth = format!(
        "{url}/auth/authorize?client_id={}&redirect_uri={}&state={state}&code_challenge={}&code_challenge_method=S256",
        encode(&client(port)),
        encode(&format!("http://127.0.0.1:{port}/callback")),
        challenge(&verifier)?
    );
    if cancelled() || !open(&auth) {
        return Err(Error::Failed);
    }
    let started = Instant::now();
    while !cancelled() && started.elapsed() < Duration::from_secs(180) {
        let mut stream = match server.accept() {
            Ok((s, _)) => s,
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(100));
                continue;
            }
            Err(_) => return Err(Error::Failed),
        };
        let _ = stream.set_write_timeout(Some(Duration::from_millis(500)));
        let Some(code) = callback(&mut stream, &state) else {
            let _ = stream.write_all(b"HTTP/1.1 400 Bad Request\r\nConnection: close\r\nContent-Length: 0\r\n\r\n");
            continue;
        };
        let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/plain; charset=utf-8\r\nCache-Control: no-store\r\nReferrer-Policy: no-referrer\r\nConnection: close\r\n\r\nReturn to Smooth. You can close this tab.");
        drop(stream);
        drop(server);
        if cancelled() {
            return Err(Error::Failed);
        }
        let tokens = exchange(&url, port, &format!("grant_type=authorization_code&code={}&code_verifier={verifier}", encode(&code)))?;
        let refresh = tokens.refresh_token.as_deref().filter(|v| credential(v)).ok_or(Error::Denied)?;
        let token = scoped_crypt(&scope(&url), format!("{port}\n{refresh}").as_bytes(), true).map_err(|_| Error::Failed)?;
        let mut session = Session::new(Assistant { url, token, entities: Vec::new() });
        session.cache(tokens);
        return Ok(session);
    }
    Err(Error::Timeout)
}
