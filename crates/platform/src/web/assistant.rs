//! Read just the selected entities. Bind the credential to the configured endpoint.
use super::{request, Request};
use crate::crypt::scoped_crypt;
use serde_json::Value;
use smooth_core::config::Assistant;

fn address(url: &str) -> Option<String> {
    let url = url.trim().trim_end_matches('/');
    if !url.starts_with("https://") && !url.starts_with("http://127.0.0.1:") {
        return None;
    }
    (!url.contains('?')).then(|| super::printer::address(url))?
}
fn valid(id: &str) -> bool {
    id.len() <= 255
        && id.split_once('.').is_some_and(|(domain, name)| [domain, name].iter().all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')))
}
fn scope(url: &str) -> String {
    format!("Smooth Home Assistant\n{url}")
}
pub fn configure(url: &str, ids: &str, secret: &str, old: Option<&Assistant>) -> Option<Assistant> {
    let url = address(url)?;
    let entities: Vec<_> = ids.split([',', ' ']).filter(|s| !s.is_empty()).map(String::from).collect();
    if !(1..=6).contains(&entities.len()) || !entities.iter().all(|id| valid(id)) {
        return None;
    }
    let token = if secret.is_empty() {
        old.filter(|o| o.url == url)?.token.clone()
    } else {
        if !secret.bytes().all(|b| b.is_ascii_graphic()) {
            return None;
        }
        scoped_crypt(&scope(&url), secret.as_bytes(), true).ok()?
    };
    Some(Assistant { url, entities, token })
}
pub fn states(a: &Assistant) -> Option<Vec<(String, String)>> {
    if address(&a.url)? != a.url || !(1..=6).contains(&a.entities.len()) || !a.entities.iter().all(|id| valid(id)) {
        return None;
    }
    let key = String::from_utf8(scoped_crypt(&scope(&a.url), &a.token, false).ok()?).ok()?;
    if key.is_empty() || !key.bytes().all(|b| b.is_ascii_graphic()) {
        return None;
    }
    let mut rows = vec![];
    for id in &a.entities {
        let data = request(&format!("{}/api/states/{id}", a.url), 256 * 1024, |_| {}, Request::Assistant(&key)).ok()?;
        let v: Value = serde_json::from_slice(&data).ok()?;
        if v["entity_id"].as_str() != Some(id) {
            return None;
        }
        let attr = &v["attributes"];
        let short = |s: &str| s.chars().filter(|c| !c.is_control()).take(48).collect::<String>();
        rows.push((short(attr["friendly_name"].as_str().unwrap_or(id)), format!("{} {}", short(v["state"].as_str()?), short(attr["unit_of_measurement"].as_str().unwrap_or(""))).trim().to_owned()));
    }
    Some(rows)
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
        assert_eq!(states(&a).unwrap(), [("Room".into(), "23 °C".into())]);
        worker.join().unwrap();
    }
}
