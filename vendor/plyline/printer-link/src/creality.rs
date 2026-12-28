// SPDX-License-Identifier: AGPL-3.0-or-later
//! Creality OS bez roota (K1, K1C, K1 Max, K2 Plus, Ender-3 V3, Hi…).
//!
//! - status: WebSocket na porcie 9999 – drukarka wysyła obiekty JSON ze zmienionymi
//!   polami (scalane w jeden stan), klient co 10 s wysyła `heart_beat`,
//! - polecenia: `{"method":"set","params":{…}}` (`pause`, `stop`, `gcodeCmd`, `opGcodeFile`),
//! - pliki: `POST http://<drukarka>/upload/<nazwa>` (multipart), katalog `gcodes` Klippera,
//! - kamera: MJPEG na porcie 8080.
//!
//! Bez uwierzytelniania – tak działa Creality Print w sieci lokalnej.

use crate::bambu::merge;
use crate::{Command, Error, Info, Result, Sensor, State, Status, Temp, Webcam};
use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::{Notify, mpsc};
use tokio_tungstenite::tungstenite::Message;

pub const WS_PORT: u16 = 9999;
pub const HTTP_PORT: u16 = 80;
/// Katalog G-code na K1/K2 (gdy drukarka nie zgłosiła innego).
const GCODE_DIR: &str = "/usr/data/printer_data/gcodes";

fn host_only(host: &str) -> (String, Option<u16>) {
    let h = host.trim().trim_start_matches("ws://").trim_start_matches("http://").trim_end_matches('/');
    match h.rsplit_once(':') {
        Some((a, p)) if !a.contains(':') => (a.to_string(), p.parse().ok()),
        _ => (h.to_string(), None),
    }
}

#[derive(Default)]
struct Shared {
    report: Value,
    updated: Option<Instant>,
    error: Option<String>,
}

pub(crate) struct Session {
    shared: Arc<Mutex<Shared>>,
    out: mpsc::UnboundedSender<String>,
    changed: Arc<Notify>,
    task: tokio::task::JoinHandle<()>,
}

impl Drop for Session {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl Session {
    fn start(url: String) -> Session {
        let shared = Arc::new(Mutex::new(Shared::default()));
        let changed = Arc::new(Notify::new());
        let (out, rx) = mpsc::unbounded_channel();
        let task = tokio::spawn(run(url, shared.clone(), changed.clone(), rx));
        Session { shared, out, changed, task }
    }

    fn set(&self, params: Value) -> Result<()> {
        self.out.send(json!({"method": "set", "params": params}).to_string()).map_err(|_| Error::Protocol(i18n::tr!("WebSocket connection closed")))
    }

    async fn report(&self, wait: Duration) -> Result<Value> {
        let deadline = tokio::time::Instant::now() + wait;
        loop {
            let notified = self.changed.notified();
            {
                let s = self.shared.lock().unwrap();
                if s.updated.is_some() {
                    return Ok(s.report.clone());
                }
            }
            if tokio::time::timeout_at(deadline, notified).await.is_err() {
                let s = self.shared.lock().unwrap();
                return Err(match &s.error {
                    Some(e) => Error::Connect("WebSocket Creality".into(), e.clone()),
                    None => Error::Protocol(i18n::tr!("the printer did not send its status")),
                });
            }
        }
    }
}

async fn run(url: String, shared: Arc<Mutex<Shared>>, changed: Arc<Notify>, mut rx: mpsc::UnboundedReceiver<String>) {
    let mut backoff = 2u64;
    loop {
        let r = connection(&url, &shared, &changed, &mut rx).await;
        {
            let mut s = shared.lock().unwrap();
            s.report = Value::Null;
            s.updated = None;
            s.error = r.err().map(|e| e.to_string());
        }
        changed.notify_waiters();
        tokio::time::sleep(Duration::from_secs(backoff)).await;
        backoff = (backoff * 2).min(30);
    }
}

fn now_text() -> String {
    // Drukarka nie sprawdza treści – wystarczy znacznik czasu.
    let s = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    s.to_string()
}

async fn connection(url: &str, shared: &Arc<Mutex<Shared>>, changed: &Arc<Notify>, rx: &mut mpsc::UnboundedReceiver<String>) -> Result<()> {
    let err = |e: String| Error::Connect(crate::short_host(url), e);
    let (ws, _) = tokio::time::timeout(Duration::from_secs(5), tokio_tungstenite::connect_async(url)).await.map_err(|_| err(i18n::tr!("timed out")))?.map_err(|e| err(e.to_string()))?;
    let (mut tx, mut rd) = ws.split();
    shared.lock().unwrap().error = None;
    let send = |m: String| Message::Text(m.into());
    tx.send(send(json!({"method": "get", "params": {"reqPrinterPara": 1}}).to_string())).await.map_err(|e| err(e.to_string()))?;
    let mut beat = tokio::time::interval(Duration::from_secs(10));
    let mut last_rx = Instant::now();
    loop {
        tokio::select! {
            m = rd.next() => {
                let m = m.ok_or_else(|| err(i18n::tr!("connection closed")))?.map_err(|e| err(e.to_string()))?;
                last_rx = Instant::now();
                let text = match m {
                    Message::Text(t) => t.to_string(),
                    Message::Close(_) => return Err(err(i18n::tr!("the printer closed the connection"))),
                    _ => continue,
                };
                // Odpowiedź na heart_beat to zwykły tekst „ok”.
                if let Ok(v @ Value::Object(_)) = serde_json::from_str::<Value>(&text) {
                    let mut s = shared.lock().unwrap();
                    s.updated = Some(Instant::now());
                    merge(&mut s.report, v);
                    drop(s);
                    changed.notify_waiters();
                }
            }
            m = rx.recv() => {
                let Some(m) = m else { return Ok(()) };
                tx.send(send(m)).await.map_err(|e| err(e.to_string()))?;
            }
            _ = beat.tick() => {
                if last_rx.elapsed() > Duration::from_secs(60) {
                    return Err(err(i18n::tr!("the printer stopped responding")));
                }
                let hb = json!({"ModeCode": "heart_beat", "msg": now_text()}).to_string();
                tx.send(send(hb)).await.map_err(|e| err(e.to_string()))?;
            }
        }
    }
}

fn f(v: &Value) -> Option<f64> {
    v.as_f64().or_else(|| v.as_str().and_then(|s| s.trim().parse().ok()))
}

/// Stan z raportu Creality OS.
pub(crate) fn parse_status(r: &Value) -> Status {
    let code = f(&r["state"]).map(|v| v as i64);
    let errcode = f(&r["err"]["errcode"]).filter(|&c| c != 0.0);
    let state = match code {
        Some(1) => State::Printing,
        Some(2) => State::Finished,
        Some(3) => State::Error,
        Some(4) => State::Cancelled,
        Some(5) => State::Paused,
        _ if errcode.is_some() => State::Error,
        Some(0) => State::Idle,
        _ => State::Busy,
    };
    let active = matches!(state, State::Printing | State::Paused);
    let temp = |a: &str, t: &str| Some(Temp { actual: f(&r[a])?, target: f(&r[t]).unwrap_or(0.0) });
    let position = r["curPosition"].as_str().and_then(|p| {
        let mut xyz = [None; 3];
        for part in p.split_whitespace() {
            let (axis, v) = part.split_once(':')?;
            let i = "XYZ".find(axis)?;
            xyz[i] = v.parse::<f64>().ok();
        }
        Some([xyz[0]?, xyz[1]?, xyz[2]?])
    });
    let mut sensors = Vec::new();
    if let Some(c) = f(&r["boxTemp"]).filter(|&c| c > 0.0) {
        sensors.push(Sensor { name: i18n::tr!("chamber"), actual: c, target: f(&r["targetBoxTemp"]).filter(|&t| t > 0.0) });
    }
    let file = r["printFileName"].as_str().filter(|s| !s.is_empty()).map(|s| s.rsplit('/').next().unwrap_or(s).to_string());
    Status {
        state,
        message: errcode.map(|c| i18n::tr!("printer error {code}", code = c)),
        file: file.filter(|_| state != State::Idle),
        progress: f(&r["printProgress"]).filter(|_| state != State::Idle).map(|p| p / 100.0),
        elapsed_s: f(&r["printJobTime"]).filter(|_| active),
        remaining_s: f(&r["printLeftTime"]).filter(|_| active),
        nozzle: temp("nozzleTemp", "targetNozzleTemp"),
        bed: temp("bedTemp0", "targetBedTemp0"),
        layer: f(&r["layer"]).filter(|_| active).map(|v| v as u32),
        total_layers: f(&r["TotalLayer"]).filter(|&v| active && v > 0.0).map(|v| v as u32),
        fan: f(&r["modelFanPct"]).map(|v| (v / 100.0).clamp(0.0, 1.0)),
        speed_factor: f(&r["curFeedratePct"]).filter(|&v| v > 0.0).map(|v| v / 100.0),
        flow_factor: f(&r["curFlowratePct"]).filter(|&v| v > 0.0).map(|v| v / 100.0),
        position,
        homed: None,
        sensors,
    }
}

/// Szpule z `boxsInfo.materialBoxs` (K2: CFS – typ 1, uchwyt zewnętrzny – typ 0).
/// Kolor zapisany jako `#0RRGGBB` – liczą się ostatnie 6 cyfr.
pub(crate) fn parse_filaments(r: &Value) -> Vec<crate::FilamentSlot> {
    let mut out = Vec::new();
    let mut cfs = 0;
    for b in r["boxsInfo"]["materialBoxs"].as_array().into_iter().flatten() {
        let unit = if f(&b["type"]) == Some(1.0) {
            cfs += 1;
            format!("CFS {cfs}")
        } else {
            "external".to_string()
        };
        for m in b["materials"].as_array().into_iter().flatten() {
            let text = |k: &str| m[k].as_str().map(str::trim).filter(|s| !s.is_empty() && *s != "-").map(str::to_string);
            let color = m["color"].as_str().map(|c| c.trim_start_matches('#')).filter(|c| c.len() >= 6).and_then(|c| {
                let h = &c[c.len() - 6..];
                h.chars().all(|ch| ch.is_ascii_hexdigit()).then(|| format!("#{}", h.to_ascii_uppercase()))
            });
            let name = match (text("vendor"), text("name")) {
                (Some(v), Some(n)) if !n.starts_with(&v) => Some(format!("{v} {n}")),
                (_, Some(n)) => Some(n),
                (v, None) => v,
            };
            out.push(crate::FilamentSlot {
                unit: unit.clone(),
                slot: f(&m["id"]).unwrap_or(0.0) as u32 + 1,
                material: text("type"),
                color,
                name,
                remaining: f(&m["percent"]).filter(|&p| p >= 0.0).map(|p| p / 100.0),
                remaining_g: None,
                active: f(&m["selected"]) == Some(1.0),
            });
        }
    }
    out
}

pub async fn filaments(p: &crate::Printer) -> Result<Vec<crate::FilamentSlot>> {
    Ok(parse_filaments(&session(p).report(Duration::from_secs(8)).await?))
}

fn session(p: &crate::Printer) -> Arc<Session> {
    let mut slot = p.creality.lock().unwrap();
    if let Some(s) = slot.as_ref() {
        return s.clone();
    }
    let (h, port) = host_only(&p.conn.host);
    let s = Arc::new(Session::start(format!("ws://{h}:{}", port.unwrap_or(WS_PORT))));
    *slot = Some(s.clone());
    s
}

pub async fn info(p: &crate::Printer) -> Result<Info> {
    let r = session(p).report(Duration::from_secs(8)).await?;
    let model = r["model"].as_str().filter(|s| !s.is_empty()).unwrap_or("Creality");
    let mut d = format!("{model} (Creality OS)");
    if let Some(v) = r["modelVersion"].as_str().and_then(|v| v.split(';').find_map(|p| p.strip_prefix("printer sw ver:")).map(str::trim).filter(|s| !s.is_empty())) {
        d.push_str(&format!(", firmware {v}"));
    }
    Ok(Info { description: d, console: true })
}

pub async fn status(p: &crate::Printer) -> Result<Status> {
    Ok(parse_status(&session(p).report(Duration::from_secs(8)).await?))
}

pub async fn command(p: &crate::Printer, cmd: Command) -> Result<()> {
    let params = match cmd {
        Command::Pause => json!({"pause": 1}),
        Command::Resume => json!({"pause": 0}),
        Command::Cancel => json!({"stop": 1}),
        Command::EmergencyStop | Command::FirmwareRestart => return Err(Error::Unsupported("Creality OS")),
    };
    let s = session(p);
    s.report(Duration::from_secs(8)).await?;
    s.set(params)
}

pub async fn gcode(p: &crate::Printer, script: &str) -> Result<()> {
    let s = session(p);
    s.report(Duration::from_secs(8)).await?;
    for line in script.lines().map(str::trim).filter(|l| !l.is_empty()) {
        s.set(json!({"gcodeCmd": line}))?;
    }
    Ok(())
}

pub async fn upload(p: &crate::Printer, filename: &str, data: Vec<u8>, start: bool, progress: Option<crate::Progress>) -> Result<()> {
    let name = filename.rsplit(['/', '\\']).next().unwrap_or(filename).to_string();
    let (h, _) = host_only(&p.conn.host);
    let url = format!("http://{h}:{}/upload/{}", p.file_port.unwrap_or(HTTP_PORT), crate::encode(&name, false));
    let part = crate::file_part(data, &name, "text/x-gcode", progress);
    let form = reqwest::multipart::Form::new().part("file", part);
    let resp = p.upload_http.post(&url).multipart(form).send().await.map_err(|e| crate::map_send_err(&url, e))?;
    crate::check(resp).await?;
    if start {
        let s = session(p);
        let r = s.report(Duration::from_secs(8)).await?;
        // Katalog z bieżącego/ostatniego pliku drukarki, inaczej domyślny K1/K2.
        let dir = r["printFileName"].as_str().and_then(|f| f.rsplit_once('/')).map(|(d, _)| d.to_string()).filter(|d| d.starts_with('/')).unwrap_or_else(|| GCODE_DIR.to_string());
        s.set(json!({"opGcodeFile": format!("printprt:{dir}/{name}")}))?;
    }
    Ok(())
}

pub async fn webcams(p: &crate::Printer) -> Result<Vec<Webcam>> {
    let (h, _) = host_only(&p.conn.host);
    Ok(vec![Webcam {
        name: i18n::tr!("camera"),
        stream_url: Some(format!("http://{h}:8080/?action=stream")),
        snapshot_url: Some(format!("http://{h}:8080/?action=snapshot")),
        flip_h: false,
        flip_v: false,
        rotation: 0,
    }])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_fields() {
        let mut r = json!({});
        merge(
            &mut r,
            json!({"state": 1, "printProgress": 37, "nozzleTemp": "219.800000", "targetNozzleTemp": 220,
            "bedTemp0": "59.9", "targetBedTemp0": 60, "boxTemp": 34, "printJobTime": 600, "printLeftTime": 1200,
            "printFileName": "/usr/data/printer_data/gcodes/kostka.gcode", "layer": 12, "TotalLayer": 80,
            "curPosition": "X:110.50 Y:95.00 Z:2.40", "modelFanPct": 50, "curFeedratePct": 100,
            "err": {"errcode": 0, "key": 0}}),
        );
        merge(&mut r, json!({"printProgress": 38}));
        let s = parse_status(&r);
        assert_eq!(s.state, State::Printing);
        assert_eq!(s.progress, Some(0.38));
        assert_eq!(s.nozzle, Some(Temp { actual: 219.8, target: 220.0 }));
        assert_eq!(s.position, Some([110.5, 95.0, 2.4]));
        assert_eq!(s.file.as_deref(), Some("kostka.gcode"));
        assert_eq!((s.layer, s.total_layers, s.fan), (Some(12), Some(80), Some(0.5)));
        assert_eq!(s.sensors[0].actual, 34.0);
        merge(&mut r, json!({"state": 5}));
        assert_eq!(parse_status(&r).state, State::Paused);
        merge(&mut r, json!({"state": 0, "err": {"errcode": 2001}}));
        assert_eq!(parse_status(&r).state, State::Error);
        assert_eq!(host_only("192.168.1.9:9999"), ("192.168.1.9".into(), Some(9999)));
    }

    #[test]
    fn cfs_slots() {
        let r = json!({"boxsInfo": {"materialBoxs": [
            {"id": 0, "type": 0, "materials": [{"id": 0, "vendor": "-", "type": "PLA", "color": "#0ff0000", "name": "-", "percent": 100}]},
            {"id": 1, "type": 1, "materials": [
                {"id": 0, "vendor": "Creality", "type": "PETG", "color": "#00a1b2c", "name": "Hyper PETG", "percent": 55, "selected": 1},
                {"id": 1, "vendor": "", "type": "", "color": "", "name": "", "percent": -1}]}]}});
        let s = parse_filaments(&r);
        assert_eq!(s.len(), 3);
        assert_eq!((s[0].unit.as_str(), s[0].color.as_deref(), s[0].name.clone()), ("external", Some("#FF0000"), None));
        assert_eq!((s[1].unit.as_str(), s[1].slot, s[1].name.as_deref()), ("CFS 1", 1, Some("Creality Hyper PETG")));
        assert_eq!(s[1].color.as_deref(), Some("#0A1B2C"));
        assert!(s[1].active);
        assert_eq!((s[2].material.clone(), s[2].remaining), (None, None));
    }
}
