//! CS2 Game State Integration. Only listen on loopback while the game is open.
use serde_json::Value;
use std::{
    fs,
    io::{self, Read, Write},
    net::{TcpListener, TcpStream},
    path::{Path, PathBuf},
    sync::mpsc::Receiver,
    time::{Duration, Instant},
};

const ADDRESS: &str = "127.0.0.1:47632";
fn path() -> io::Result<PathBuf> {
    crate::apps::steam_libs()
        .into_iter()
        .map(|lib| lib.join("steamapps/common/Counter-Strike Global Offensive/game/csgo/cfg"))
        .find(|dir| dir.is_dir())
        .map(|dir| dir.join("gamestate_integration_smooth.cfg"))
        .ok_or_else(|| io::ErrorKind::NotFound.into())
}
fn contents(key: &str) -> String {
    format!(
        r#""Smooth"
{{
    "uri" "http://{ADDRESS}/cs2"
    "timeout" "2.0"
    "buffer" "0.1"
    "throttle" "0.25"
    "heartbeat" "3.0"
    "auth"
    {{
        "token" "{key}"
    }}
    "data"
    {{
        "provider" "1"
        "map" "1"
        "round" "1"
        "player_id" "1"
        "player_state" "1"
    }}
}}
"#
    )
}
fn key(path: &Path) -> io::Result<String> {
    let s = fs::read_to_string(path)?;
    if let Some(token) = smooth_core::feeds::vdf(&s, "token").first() {
        if token.len() == 32 && token.bytes().all(|b| b.is_ascii_hexdigit()) && s == contents(token) {
            return Ok(token.to_string());
        }
    }
    Err(io::Error::other("gamestate_integration_smooth.cfg"))
}
pub fn configure(on: bool) -> io::Result<()> {
    let file = path()?;
    change(&file, on)
}
fn change(file: &Path, on: bool) -> io::Result<()> {
    if file.try_exists()? {
        key(file)?;
        if !on {
            fs::remove_file(file)?;
        }
    } else if on {
        let token = windows::core::GUID::new().map_err(io::Error::other)?;
        let text = contents(&format!("{:032x}", token.to_u128()));
        fs::File::create_new(file)?.write_all(text.as_bytes())?;
    }
    Ok(())
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Score {
    pub ct: u32,
    pub t: u32,
    pub waiting: bool,
}
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub enum Status {
    #[default]
    Connecting,
    Disconnected,
    Menu,
    Match(Score),
}
impl Status {
    pub fn from_packet(v: &Value, last: Self) -> Self {
        let old = if let Self::Match(s) = last { Some(s) } else { None };
        score(v, old).map_or(Self::Menu, Self::Match)
    }
    pub fn width(self) -> f32 {
        match self {
            Self::Match(s) => s.width(),
            Self::Menu => 72.,
            _ => 54.,
        }
    }
}
impl Score {
    pub fn width(self) -> f32 {
        if self.waiting {
            234.
        } else {
            96.
        }
    }
}
fn score(v: &Value, old: Option<Score>) -> Option<Score> {
    let map = &v["map"];
    if !matches!(map["phase"].as_str(), Some("live" | "intermission" | "warmup" | "gameover")) {
        return None;
    }
    let points = |team: &str| map[team]["score"].as_u64().filter(|n| *n <= 999).map(|n| n as u32);
    let player = &v["player"];
    let own = player["steamid"].is_string() && player["steamid"] == v["provider"]["steamid"];
    let dead = if own { player["state"]["health"].as_i64() == Some(0) } else { old.is_some_and(|s| s.waiting) };
    let rounds = matches!(map["mode"].as_str(), Some("competitive" | "casual" | "scrimcomp2v2" | "premier"));
    let waiting = map["phase"] == "live" && dead && rounds && matches!(v["round"]["phase"].as_str(), Some("live" | "over"));
    Some(Score { ct: points("team_ct")?, t: points("team_t")?, waiting })
}
fn receive(stream: &mut TcpStream, token: &str) -> Option<Value> {
    stream.set_read_timeout(Some(Duration::from_millis(500))).ok()?;
    stream.set_write_timeout(Some(Duration::from_millis(500))).ok()?;
    let mut bytes = Vec::new();
    let mut buf = [0; 4096];
    let start = Instant::now();
    loop {
        let n = stream.read(&mut buf).ok()?;
        if n == 0 || start.elapsed() > Duration::from_secs(1) {
            return None;
        }
        bytes.extend_from_slice(&buf[..n]);
        let Some(end) = bytes.windows(4).position(|w| w == b"\r\n\r\n") else {
            if bytes.len() > 8192 {
                return None;
            }
            continue;
        };
        let mut lines = std::str::from_utf8(&bytes[..end]).ok()?.lines();
        if !matches!(lines.next()?, "POST /cs2 HTTP/1.1" | "POST /cs2 HTTP/1.0") {
            return None;
        }
        let mut length = None;
        for line in lines {
            let (k, v) = line.split_once(':')?;
            if k.eq_ignore_ascii_case("transfer-encoding") {
                return None;
            }
            if k.eq_ignore_ascii_case("content-length") && length.replace(v.trim().parse::<usize>().ok()?).is_some() {
                return None;
            }
        }
        let length = length.filter(|n| *n <= 65536)?;
        let body = &bytes[end + 4..];
        if body.len() < length {
            continue;
        }
        let data: Value = serde_json::from_slice(body).ok()?;
        if data["auth"]["token"].as_str() != Some(token) || data["provider"]["appid"] != 730 {
            return None;
        }
        stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").ok()?;
        return Some(data);
    }
}
pub fn listen(stop: Receiver<()>, notify: impl Fn(Status)) -> io::Result<()> {
    let token = key(&path()?)?;
    let server = TcpListener::bind(ADDRESS)?;
    server.set_nonblocking(true)?;
    let mut last = Instant::now();
    let mut current = Status::Connecting;
    while matches!(stop.recv_timeout(Duration::from_millis(125)), Err(std::sync::mpsc::RecvTimeoutError::Timeout)) {
        let next = match server.accept() {
            Ok((mut stream, _)) => {
                stream.set_nonblocking(false)?;
                let Some(v) = receive(&mut stream, &token) else { continue };
                last = Instant::now();
                Status::from_packet(&v, current)
            }
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                if last.elapsed().as_secs() < 10 {
                    continue;
                }
                Status::Disconnected
            }
            Err(e) => return Err(e),
        };
        if next != current {
            current = next;
            notify(next);
        }
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn keeps_user_files() {
        let dir = std::env::temp_dir().join(format!("smooth-cs2-{:?}", windows::core::GUID::new().unwrap()));
        fs::create_dir(&dir).unwrap();
        let p = dir.join("test.cfg");
        change(&p, true).unwrap();
        let token = key(&p).unwrap();
        change(&p, true).unwrap();
        assert_eq!(key(&p).unwrap(), token);
        change(&p, false).unwrap();
        assert!(!p.exists());
        fs::write(&p, "user").unwrap();
        assert!(change(&p, true).is_err() && change(&p, false).is_err());
        assert_eq!(fs::read_to_string(&p).unwrap(), "user");
        fs::remove_file(p).unwrap();
        fs::remove_dir(dir).unwrap();
    }
    #[test]
    fn reject_other_tokens() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let mut s = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let body = r#"{"auth":{"token":"other"},"provider":{"appid":730}}"#;
        write!(s, "POST /cs2 HTTP/1.1\r\nContent-Length: {}\r\n\r\n{}", body.len(), body).unwrap();
        assert!(receive(&mut listener.accept().unwrap().0, "test").is_none());
    }
    #[test]
    fn game_posts_score() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let body=serde_json::json!({"auth":{"token":"test"},"provider":{"appid":730,"steamid":"me"},"map":{"mode":"competitive","phase":"live","team_ct":{"score":8},"team_t":{"score":5}},"player":{"steamid":"me","state":{"health":0}},"round":{"phase":"live"}}).to_string();
        let client = std::thread::spawn(move || {
            let mut s = TcpStream::connect(addr).unwrap();
            write!(s, "POST /cs2 HTTP/1.1\r\nContent-Length: {}\r\n\r\n{}", body.len(), body).unwrap();
            let mut reply = String::new();
            s.read_to_string(&mut reply).unwrap();
            assert!(reply.starts_with("HTTP/1.1 200"));
        });
        let mut v = receive(&mut listener.accept().unwrap().0, "test").unwrap();
        client.join().unwrap();
        let result = score(&v, None);
        assert_eq!(result, Some(Score { ct: 8, t: 5, waiting: true }));
        v["round"]["phase"] = "freezetime".into();
        assert!(!score(&v, result).unwrap().waiting);
        v["map"]["phase"] = "warmup".into();
        assert_eq!(Status::from_packet(&v, Status::Connecting), Status::Match(Score { ct: 8, t: 5, waiting: false }));
        assert_eq!(Status::from_packet(&serde_json::json!({"provider":{"appid":730}}), Status::Disconnected), Status::Menu);
    }
}
