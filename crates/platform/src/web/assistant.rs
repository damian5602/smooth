//! Home Assistant setup, readings and controls for selected lights.
use super::{request, Request};
use crate::crypt::scoped_crypt;
use mdns_sd::{ServiceDaemon, ServiceEvent, ServiceInfo};
use serde::Deserialize;
use smooth_core::config::Assistant;
use std::net::Ipv4Addr;
use std::time::{Duration, Instant};

mod oauth;
pub use oauth::{login, revoke};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Error {
    Failed,
    Denied,
    Timeout,
}

pub fn address(url: &str) -> Option<String> {
    let url = url.trim().trim_end_matches('/');
    if url.contains(['?', '"', '<', '>']) {
        return None;
    }
    if let Some(host) = url.strip_prefix("http://") {
        let (host, port) = host.split_once(':')?;
        let ip = host.parse::<Ipv4Addr>().ok()?;
        if !(ip.is_private() || ip == Ipv4Addr::LOCALHOST) || port.parse::<u16>().ok()? == 0 {
            return None;
        }
    } else if !url.starts_with("https://") {
        return None;
    }
    super::printer::address(url)
}

fn short(s: &str) -> String {
    s.chars().filter(|c| !c.is_control() && !matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}')).take(64).collect()
}

const SERVICE: &str = "_home-assistant._tcp.local.";

fn server(info: &ServiceInfo) -> Option<(String, String)> {
    let name = short(info.get_property_val_str("location_name").unwrap_or_else(|| info.get_fullname().split("._home-assistant.").next().unwrap_or("Home Assistant")));
    let ips = info.get_addresses_v4();
    for field in ["internal_url", "base_url"] {
        let Some(value) = info.get_property_val_str(field) else { continue };
        if value.starts_with("https://") && address(value).is_none() {
            return None;
        }
        if let Some(url) = address(value) {
            let parsed = url::Url::parse(&url).ok()?;
            if parsed.scheme() == "https" {
                return (parsed.path() == "/" && parsed.host_str().is_some()).then(|| (name, parsed.origin().ascii_serialization()));
            }
            if parsed.host_str().and_then(|s| s.parse::<Ipv4Addr>().ok()).is_some_and(|ip| ip.is_private() && ips.contains(&ip)) {
                return Some((name, url));
            }
        }
    }
    let ip = ips.into_iter().filter(|ip| ip.is_private()).min()?;
    Some((name, address(&format!("http://{ip}:{}", info.get_port()))?))
}

pub fn discover() -> Result<Vec<(String, String)>, Error> {
    let mdns = ServiceDaemon::new().map_err(|_| Error::Failed)?;
    let result = mdns.browse(SERVICE).map(|events| {
        let mut found = Vec::new();
        let end = Instant::now() + Duration::from_secs(4);
        while Instant::now() < end && found.len() < 24 {
            let Ok(event) = events.recv_deadline(end) else { break };
            if let ServiceEvent::ServiceResolved(info) = event {
                if let Some(row) = server(&info) {
                    if !found.iter().any(|(_, url)| url == &row.1) {
                        found.push(row);
                    }
                }
            }
        }
        found.sort();
        found
    });
    let _ = mdns.shutdown();
    result.map_err(|_| Error::Failed)
}

fn valid(id: &str) -> bool {
    id.len() <= 255
        && id.split_once('.').is_some_and(|(domain, name)| [domain, name].iter().all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')))
}
fn credential(key: &str) -> bool {
    !key.is_empty() && key.len() <= 16384 && key.bytes().all(|b| b.is_ascii_graphic())
}
fn scope(url: &str) -> String {
    format!("Smooth Home Assistant\n{url}")
}

pub fn configure(url: &str, ids: &str, secret: &str, old: Option<&Assistant>) -> Option<Assistant> {
    let url = address(url)?;
    let entities: Vec<_> = ids.split([',', ' ']).filter(|s| !s.is_empty()).map(String::from).collect();
    if entities.len() > 6 || !entities.iter().all(|id| valid(id)) {
        return None;
    }
    let token = if secret.is_empty() {
        old.filter(|o| o.url == url)?.token.clone()
    } else {
        if !credential(secret) {
            return None;
        }
        scoped_crypt(&scope(&url), secret.as_bytes(), true).ok()?
    };
    Some(Assistant { url, entities, token })
}

#[derive(Clone)]
pub struct Session {
    account: Assistant,
    access: Option<(String, Instant)>,
    denied: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Light {
    pub on: bool,
    pub dimmable: bool,
    pub percent: Option<u8>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    On,
    Off,
    Level(u8),
}

impl Light {
    pub fn apply(&mut self, target: Target) {
        self.on = !matches!(target, Target::Off);
        self.percent = match target {
            Target::Level(v) => Some(v),
            _ => None,
        };
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Entity {
    pub id: String,
    pub name: String,
    pub value: String,
    pub light: Option<Light>,
}

#[derive(Deserialize)]
struct Reading {
    entity_id: String,
    state: String,
    attributes: Attributes,
}

#[derive(Deserialize)]
struct Attributes {
    friendly_name: Option<String>,
    unit_of_measurement: Option<String>,
    brightness: Option<u8>,
    supported_color_modes: Option<Vec<String>>,
    color_mode: Option<String>,
}

impl Reading {
    fn entity(self) -> Entity {
        let name = short(self.attributes.friendly_name.as_deref().unwrap_or(&self.entity_id));
        let value = format!("{} {}", short(&self.state), short(self.attributes.unit_of_measurement.as_deref().unwrap_or(""))).trim().to_owned();
        let light = (self.entity_id.starts_with("light.") && self.entity_id != "light.all" && matches!(self.state.as_str(), "on" | "off")).then(|| {
            let dim = |mode: &str| matches!(mode, "brightness" | "color_temp" | "hs" | "rgb" | "rgbw" | "rgbww" | "xy" | "white");
            let dimmable = self
                .attributes
                .supported_color_modes
                .as_ref()
                .map_or_else(|| self.attributes.brightness.is_some() || self.attributes.color_mode.as_deref().is_some_and(dim), |modes| modes.iter().any(|mode| dim(mode)));
            let on = self.state == "on";
            let percent = self.attributes.brightness.filter(|_| on && dimmable).map(|b| ((u16::from(b) * 100 + 127) / 255).max(1) as u8);
            Light { on, dimmable, percent }
        });
        Entity { id: self.entity_id, name, value, light }
    }
}

impl Session {
    pub fn new(account: Assistant) -> Self {
        Self { account, access: None, denied: false }
    }

    pub fn denied(&self) -> bool {
        self.denied
    }

    pub fn account(&self) -> &Assistant {
        &self.account
    }

    pub fn select(&mut self, ids: Vec<String>) {
        self.account.entities = ids;
    }

    pub fn set_light(&mut self, id: &str, target: Target) -> Result<(), Error> {
        if !valid(id) || !id.starts_with("light.") || id == "light.all" || !self.account.entities.iter().any(|item| item == id) {
            return Err(Error::Failed);
        }
        let mut body = serde_json::json!({"entity_id":id});
        let action = match target {
            Target::Off => "turn_off",
            Target::On => "turn_on",
            Target::Level(value) if (1..=100).contains(&value) => {
                body["brightness_pct"] = value.into();
                "turn_on"
            }
            _ => return Err(Error::Failed),
        };
        self.api(&format!("services/light/{action}"), Some(&body.to_string()), 1 << 20).map(|_| ())
    }

    fn api(&mut self, path: &str, body: Option<&str>, limit: usize) -> Result<Vec<u8>, Error> {
        if address(&self.account.url).as_ref() != Some(&self.account.url) {
            return Err(Error::Failed);
        }
        // Avoid repeated failed logins until the user reconnects.
        if self.denied {
            return Err(Error::Denied);
        }
        let endpoint = format!("{}/api/{path}", self.account.url);
        let cached = self.access.as_ref().is_some_and(|(_, expiry)| *expiry > Instant::now());
        for attempt in 0..=1 {
            let key = self.key().inspect_err(|error| self.denied = *error == Error::Denied)?;
            match request(&endpoint, limit, |_| {}, Request::Assistant(&key, body)) {
                Ok(data) => return Ok(data),
                // A user with read access may not be allowed to control this lamp.
                Err(e) if body.is_some() && e.code() == super::status(403) => return Err(Error::Denied),
                Err(e) if super::denied(&e) => {
                    self.access = None;
                    if !cached || attempt == 1 || e.code() != super::status(401) {
                        break;
                    }
                }
                Err(_) => return Err(Error::Failed),
            }
        }
        self.denied = true;
        Err(Error::Denied)
    }

    pub fn catalog(&mut self) -> Result<Vec<Entity>, Error> {
        let bytes = self.api("states", None, 16 << 20)?;
        let rows: Vec<Reading> = serde_json::from_slice(&bytes).map_err(|_| Error::Failed)?;
        let mut entities: Vec<_> = rows.into_iter().filter(|r| valid(&r.entity_id)).map(Reading::entity).collect();
        entities.sort_unstable_by(|a, b| a.id.cmp(&b.id));
        entities.dedup_by(|a, b| a.id == b.id);
        entities.sort_by_cached_key(|e| e.name.to_lowercase());
        Ok(entities)
    }

    pub fn states(&mut self) -> Result<Vec<Entity>, Error> {
        let ids = self.account.entities.clone();
        if !(1..=6).contains(&ids.len()) || !ids.iter().all(|id| valid(id)) {
            return Err(Error::Failed);
        }
        let mut rows = vec![];
        for id in ids {
            let bytes = self.api(&format!("states/{id}"), None, 256 * 1024)?;
            let reading: Reading = serde_json::from_slice(&bytes).map_err(|_| Error::Failed)?;
            if reading.entity_id != id {
                return Err(Error::Failed);
            }
            rows.push(reading.entity());
        }
        Ok(rows)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reads_selected_entity_on_loopback() {
        use std::{
            io::{Read, Write},
            net::TcpListener,
        };
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", l.local_addr().unwrap());
        let a = configure(&url, "sensor.room", "example", None).unwrap();
        assert!(configure("https://other", "sensor.room", "", Some(&a)).is_none());
        assert!(!valid("sensor../x"));
        let worker = std::thread::spawn(move || {
            let mut s = l.accept().unwrap().0;
            let mut b = [0; 4096];
            let n = s.read(&mut b).unwrap();
            let req = String::from_utf8_lossy(&b[..n]);
            assert!(req.starts_with("GET /api/states/sensor.room ") && req.contains("Bearer example"));
            let body = r#"{"entity_id":"sensor.room","state":"23","attributes":{"friendly_name":"Room","unit_of_measurement":"°C"}}"#;
            write!(s, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}", body.len(), body).unwrap();
        });
        assert_eq!(Session::new(a).states().unwrap()[0].value, "23 °C");
        worker.join().unwrap();
    }

    #[test]
    fn reads_light_capabilities_even_when_off() {
        let read = |state: &str, attrs: serde_json::Value| serde_json::from_value::<Reading>(serde_json::json!({"state":state,"entity_id":"light.desk","attributes":attrs})).unwrap().entity().light;
        let off = read("off", serde_json::json!({"brightness":null,"supported_color_modes":["brightness"]})).unwrap();
        assert!(off.dimmable && !off.on && off.percent.is_none());
        let binary = read("on", serde_json::json!({"supported_color_modes":["onoff"]})).unwrap();
        assert!(!binary.dimmable && binary.on);
        assert!(read("unavailable", serde_json::json!({})).is_none());
        assert_eq!(read("on", serde_json::json!({"supported_color_modes":["rgb"],"brightness":128})).unwrap().percent, Some(50));
    }

    #[test]
    fn service_calls_target_only_the_selected_light() {
        use std::{
            io::{BufRead, BufReader, Read, Write},
            net::TcpListener,
        };
        let api = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", api.local_addr().unwrap());
        let mut session = Session::new(configure(&base, "light.desk,sensor.power,light.all", "test", None).unwrap());
        for id in ["light.other", "sensor.power", "light.all", "light../bad"] {
            assert!(session.set_light(id, Target::Off).is_err());
        }
        assert!(session.set_light("light.desk", Target::Level(101)).is_err());
        let worker = std::thread::spawn(move || {
            for (endpoint, level) in [("turn_on", None), ("turn_on", Some(65)), ("turn_off", None)] {
                let mut stream = api.accept().unwrap().0;
                stream.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
                let mut reader = BufReader::new(&stream);
                let mut headers = String::new();
                while !headers.ends_with("\r\n\r\n") {
                    assert_ne!(reader.read_line(&mut headers).unwrap(), 0);
                }
                assert!(headers.starts_with(&format!("POST /api/services/light/{endpoint} ")));
                assert!(headers.contains("Bearer test") && headers.contains("application/json"));
                let len = headers.lines().find_map(|s| s.to_lowercase().strip_prefix("content-length: ").and_then(|n| n.parse::<usize>().ok())).unwrap();
                let mut data = vec![0; len];
                reader.read_exact(&mut data).unwrap();
                let json: serde_json::Value = serde_json::from_slice(&data).unwrap();
                assert_eq!(json["entity_id"], "light.desk");
                assert_eq!(json["brightness_pct"].as_u64(), level);
                stream.write_all(b"HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Length: 2\r\n\r\n[]").unwrap();
            }
        });
        for target in [Target::On, Target::Level(65), Target::Off] {
            session.set_light("light.desk", target).unwrap();
        }
        worker.join().unwrap();
    }

    #[test]
    fn denied_token_stops_background_requests() {
        use std::{
            io::{Read, Write},
            net::TcpListener,
        };
        let api = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", api.local_addr().unwrap());
        let mut session = Session::new(configure(&base, "sensor.room", "invalid", None).unwrap());
        let worker = std::thread::spawn(move || {
            let mut s = api.accept().unwrap().0;
            let mut buf = [0; 4096];
            assert!(s.read(&mut buf).unwrap() > 0);
            s.write_all(b"HTTP/1.1 401 Unauthorized\r\nConnection: close\r\nContent-Length: 0\r\n\r\n").unwrap();
        });
        assert_eq!(session.states(), Err(Error::Denied));
        worker.join().unwrap();
        assert!(session.denied());
        assert_eq!(session.states(), Err(Error::Denied));
    }

    #[test]
    fn only_offers_an_announced_private_address_or_https() {
        let props = [("location_name", "Office"), ("base_url", "http://10.0.0.88:8123")];
        let info = ServiceInfo::new(SERVICE, "Home", "ha.local.", "192.168.10.8", 8123, &props[..]).unwrap();
        assert_eq!(server(&info), Some(("Office".into(), "http://192.168.10.8:8123".into())));
        let props = [("internal_url", "https://ha.example.org")];
        let info = ServiceInfo::new(SERVICE, "Home", "ha.local.", "192.168.10.8", 8123, &props[..]).unwrap();
        assert_eq!(server(&info).unwrap().1, "https://ha.example.org");
        for bad in ["http://10.0.0.8:8123@other", "http://203.0.113.1:8123", "http://10.0.0.8:0", "https://user:pass@home", "http://10.0.0.1:8123/path", "https://example.net?x"] {
            assert!(address(bad).is_none());
        }
    }

    #[test]
    #[ignore = "Uses multicast DNS on the current network"]
    fn detect_instances() {
        println!("Home Assistant instances: {}", discover().unwrap().len());
    }

    #[test]
    #[ignore = "Uses the current user's configured Home Assistant in read-only mode"]
    fn saved_entities_and_catalog() {
        let config = smooth_core::config::Config::load(&crate::util::data_dir().join("config.toml"));
        let mut session = Session::new(config.feeds.assistant.expect("No Home Assistant configured"));
        let selected = session.states().unwrap();
        let lights = selected.iter().filter_map(|e| e.light).collect::<Vec<_>>();
        println!("{} selected, {} lights, {} dimmable", selected.len(), lights.len(), lights.iter().filter(|l| l.dimmable).count());
        let catalog = session.catalog().unwrap();
        assert!(selected.iter().all(|e| catalog.iter().any(|entry| entry.id == e.id)));
    }

    #[test]
    fn browser_callback_catalog_and_refresh_after_restart() {
        use std::{
            io::{BufRead, BufReader, Read, Write},
            net::{TcpListener, TcpStream},
        };
        let api = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", api.local_addr().unwrap());
        let worker = std::thread::spawn(move || {
            let mut original_client = String::new();
            for n in 0..4 {
                let mut stream = api.accept().unwrap().0;
                stream.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
                let mut reader = BufReader::new(&stream);
                let mut request = String::new();
                while !request.ends_with("\r\n\r\n") {
                    assert_ne!(reader.read_line(&mut request).unwrap(), 0);
                }
                let len = request.lines().find_map(|s| s.to_lowercase().strip_prefix("content-length: ").and_then(|n| n.parse::<usize>().ok())).unwrap_or(0);
                let mut bytes = vec![0; len];
                reader.read_exact(&mut bytes).unwrap();
                let form = url::form_urlencoded::parse(&bytes).into_owned().collect::<std::collections::HashMap<_, _>>();
                let body = match n {
                    0 => {
                        assert!(request.starts_with("POST /auth/token "));
                        assert_eq!(form["code"], "one+use");
                        assert_eq!(form["code_verifier"].len(), 43);
                        original_client = form["client_id"].clone();
                        r#"{"access_token":"initial","refresh_token":"renew","expires_in":1800}"#
                    }
                    1 => {
                        assert!(request.starts_with("GET /api/states ") && request.contains("Bearer initial"));
                        r#"[{"entity_id":"sensor.room","state":"23","attributes":{"friendly_name":"Room"}},{"entity_id":"light.bad/id","state":"unknown","attributes":{}}]"#
                    }
                    2 => {
                        assert!(request.starts_with("POST /auth/token "));
                        assert_eq!(form["client_id"], original_client);
                        assert_eq!(form["refresh_token"], "renew");
                        r#"{"access_token":"after","expires_in":1800}"#
                    }
                    _ => {
                        assert!(request.starts_with("GET /api/states/sensor.room ") && request.contains("Bearer after"));
                        r#"{"entity_id":"sensor.room","state":"24","attributes":{}}"#
                    }
                };
                write!(stream, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}", body.len(), body).unwrap();
            }
        });
        let mut session = login(
            &base,
            || false,
            |target| {
                let url = url::Url::parse(target).unwrap();
                assert_eq!(url.path(), "/auth/authorize");
                let args = url.query_pairs().into_owned().collect::<std::collections::HashMap<_, _>>();
                let callback = url::Url::parse(&args["redirect_uri"]).unwrap();
                let origin = callback.origin().ascii_serialization();
                assert_eq!(args["client_id"], format!("{origin}/smooth"));
                assert_eq!(args["code_challenge_method"], "S256");
                assert_eq!(args["code_challenge"].len(), 43);
                let host = origin.trim_start_matches("http://");
                for state in ["wrong", &args["state"]] {
                    let mut browser = TcpStream::connect(host).unwrap();
                    write!(browser, "GET /callback?code=one%2Buse&state={state} HTTP/1.1\r\nHost: {host}\r\n\r\n").unwrap();
                }
                true
            },
        )
        .unwrap();
        let entries = session.catalog().unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].name, "Room");
        session.select(vec![entries[0].id.clone()]);
        let mut restored = Session::new(session.account().clone());
        assert_eq!(restored.states().unwrap()[0].value, "24");
        worker.join().unwrap();
    }
}
