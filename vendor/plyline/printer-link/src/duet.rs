// SPDX-License-Identifier: AGPL-3.0-or-later
//! Duet / RepRapFirmware 3: API HTTP `rr_*` (tryb samodzielny) albo REST DSF (tryb SBC,
//! Duet z Raspberry Pi). Tryb wykrywany przy łączeniu: `rr_connect` zwraca 404 → SBC.
//! <https://github.com/Duet3D/RepRapFirmware/wiki/HTTP-requests>
//!
//! Sesja: `rr_connect?password=…&sessionKey=yes` – od RRF 3.5 klucz sesji wraca w odpowiedzi
//! i jest wysyłany w nagłówku `X-Session-Key` (starsze wersje pamiętają adres IP klienta).
//! Sesja wygasa po kilku sekundach bezczynności – przy 401 łączymy się ponownie.

use crate::{Command, ConsoleLine, Error, FileEntry, Info, Printer, Result, Sensor, State, Status, Temp, Webcam, check, encode, map_send_err, num, text};
use reqwest::Method;
use serde_json::Value;
use std::time::Instant;

/// Katalog z plikami G-code na karcie SD.
const GCODES: &str = "0:/gcodes";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    /// RepRapFirmware bezpośrednio (Duet 2/3 z WiFi/Ethernet): `rr_*`.
    Standalone,
    /// DuetSoftwareFramework na komputerze SBC: `/machine/*`.
    Sbc,
}

/// Stan połączenia z Duetem (w [`Printer`]).
#[derive(Default)]
pub(crate) struct Session {
    mode: Option<Mode>,
    key: Option<String>,
    log: Vec<ConsoleLine>,
    start: Option<Instant>,
}

impl Session {
    fn push(&mut self, command: bool, text: &str) {
        let start = *self.start.get_or_insert_with(Instant::now);
        let last = self.log.last().map(|l| l.time).unwrap_or(0.0);
        // Czas rosnący ściśle – konsola pobiera linie nowsze niż ostatnia.
        let time = start.elapsed().as_secs_f64().max(last + 1e-3);
        for line in text.lines().map(str::trim_end).filter(|l| !l.is_empty()) {
            self.log.push(ConsoleLine { time, command, text: line.to_string() });
        }
        if self.log.len() > 500 {
            let cut = self.log.len() - 500;
            self.log.drain(..cut);
        }
    }
}

fn session(p: &Printer) -> std::sync::MutexGuard<'_, Session> {
    p.duet.lock().unwrap_or_else(|e| e.into_inner())
}

fn password(p: &Printer) -> Option<&str> {
    p.conn.secret.as_deref().filter(|s| !s.is_empty())
}

/// Nawiązuje sesję i wykrywa tryb (samodzielny / SBC).
async fn connect(p: &Printer) -> Result<Mode> {
    let pw = password(p).map(|s| format!("password={}&", encode(s, false))).unwrap_or_default();
    let path = format!("/rr_connect?{pw}sessionKey=yes");
    let url = p.url(&path);
    let resp = p.http.get(&url).send().await.map_err(|e| map_send_err(&url, e))?;
    if resp.status().as_u16() != 404 {
        let v: Value = check(resp).await?.json().await.map_err(|e| Error::Protocol(e.to_string()))?;
        match v["err"].as_i64() {
            Some(0) | None => {}
            Some(1) => return Err(Error::Unauthorized),
            Some(2) => return Err(Error::Busy(i18n::tr!("no free sessions on the printer"))),
            Some(e) => return Err(Error::Protocol(format!("rr_connect err {e}"))),
        }
        let key = match &v["sessionKey"] {
            Value::Number(n) => Some(n.to_string()),
            Value::String(s) if !s.is_empty() => Some(s.clone()),
            _ => None,
        };
        let mut s = session(p);
        s.mode = Some(Mode::Standalone);
        s.key = key;
        return Ok(Mode::Standalone);
    }
    // Tryb SBC: /machine/connect (DSF 3.3+); starsze DSF nie mają sesji.
    let path = format!("/machine/connect?password={}", encode(password(p).unwrap_or(""), false));
    let url = p.url(&path);
    let resp = p.http.get(&url).send().await.map_err(|e| map_send_err(&url, e))?;
    let key = if resp.status().as_u16() == 404 {
        None
    } else {
        let v: Value = check(resp).await?.json().await.unwrap_or_default();
        text(&v, &["sessionKey"])
    };
    let mut s = session(p);
    s.mode = Some(Mode::Sbc);
    s.key = key;
    Ok(Mode::Sbc)
}

async fn mode(p: &Printer) -> Result<Mode> {
    let known = session(p).mode;
    match known {
        Some(m) => Ok(m),
        None => connect(p).await,
    }
}

/// Treść żądania: dane, typ MIME, postęp wysyłania.
type Body = (Vec<u8>, &'static str, Option<crate::Progress>);

/// Żądanie w ramach sesji; po 401 (sesja wygasła) łączy się ponownie i powtarza raz.
async fn send(p: &Printer, client: &reqwest::Client, method: Method, path: &str, body: Option<Body>) -> Result<reqwest::Response> {
    mode(p).await?;
    let url = p.url(path);
    let build = |body: Option<&Body>| {
        let mut r = client.request(method.clone(), &url);
        if let Some(k) = session(p).key.clone() {
            r = r.header("X-Session-Key", k);
        }
        if let Some((data, mime, progress)) = body {
            r = r.header("Content-Type", *mime).header("Content-Length", data.len().to_string()).body(crate::progress_body(data.clone(), progress.clone()));
        }
        r
    };
    let resp = build(body.as_ref()).send().await.map_err(|e| map_send_err(&url, e))?;
    if resp.status().as_u16() != 401 {
        return check(resp).await;
    }
    session(p).mode = None;
    connect(p).await?;
    check(build(body.as_ref()).send().await.map_err(|e| map_send_err(&url, e))?).await
}

async fn get_json(p: &Printer, path: &str) -> Result<Value> {
    send(p, &p.http, Method::GET, path, None).await?.json().await.map_err(|e| Error::Protocol(e.to_string()))
}

/// Fragment modelu obiektów (tryb samodzielny).
async fn model(p: &Printer, key: &str) -> Result<Value> {
    let v = get_json(p, &format!("/rr_model?key={}&flags=d99", encode(key, false))).await?;
    Ok(v.get("result").cloned().unwrap_or(Value::Null))
}

/// Sprawdza `{"err": 0}` w odpowiedzi `rr_*`.
fn rr_ok(v: &Value, what: &str) -> Result<()> {
    match v["err"].as_i64() {
        Some(0) | None => Ok(()),
        Some(e) => Err(Error::Protocol(format!("{what}: err {e}"))),
    }
}

pub async fn info(p: &Printer) -> Result<Info> {
    // Test połączenia zawsze sprawdza hasło od nowa.
    session(p).mode = None;
    let mode = connect(p).await?;
    let boards = match mode {
        Mode::Standalone => model(p, "boards").await?,
        Mode::Sbc => get_json(p, "/machine/status").await?["boards"].take(),
    };
    let b = &boards[0];
    let fw = match (text(b, &["firmwareName"]), text(b, &["firmwareVersion"])) {
        (Some(n), Some(v)) => format!("{n} {v}"),
        (Some(n), None) => n,
        _ => "RepRapFirmware".into(),
    };
    let board = text(b, &["name"]).or_else(|| text(b, &["shortName"]));
    let sbc = if mode == Mode::Sbc { ", SBC" } else { "" };
    let description = match board {
        Some(board) => format!("{fw} ({board}{sbc})"),
        None => format!("{fw}{sbc}"),
    };
    Ok(Info { description, console: true })
}

pub async fn status(p: &Printer) -> Result<Status> {
    let status = match mode(p).await? {
        Mode::Standalone => {
            let state = model(p, "state").await?;
            let heat = model(p, "heat").await?;
            let job = model(p, "job").await?;
            let mv = model(p, "move").await.unwrap_or_default();
            if !state["status"].is_string() {
                return Err(Error::Protocol("state.status".into()));
            }
            parse_status(&state, &heat, &job, &mv)
        }
        Mode::Sbc => {
            let m = get_json(p, "/machine/status").await?;
            if !m["state"]["status"].is_string() {
                return Err(Error::Protocol("state.status".into()));
            }
            parse_status(&m["state"], &m["heat"], &m["job"], &m["move"])
        }
    };
    Ok(status)
}

/// Status z modelu obiektów RRF 3 (`state`, `heat`, `job`, `move`).
pub fn parse_status(state: &Value, heat: &Value, job: &Value, mv: &Value) -> Status {
    let st = text(state, &["status"]).unwrap_or_default();
    let mapped = match st.as_str() {
        "processing" | "simulating" | "resuming" => State::Printing,
        "paused" | "pausing" => State::Paused,
        "idle" => State::Idle,
        "halted" | "disconnected" | "off" => State::Error,
        _ => State::Busy,
    };
    let message = text(state, &["messageBox", "message"]).or_else(|| text(state, &["displayMessage"])).filter(|m| !m.is_empty()).or_else(|| (mapped == State::Error).then(|| st.clone()));

    // Grzałki: stół i komora z list `bedHeaters`/`chamberHeaters`, dysza = pierwsza pozostała.
    let heaters = heat["heaters"].as_array().cloned().unwrap_or_default();
    let indices = |k: &str| -> Vec<usize> { heat[k].as_array().into_iter().flatten().filter_map(|i| i.as_i64()).filter(|i| *i >= 0).map(|i| i as usize).collect() };
    let beds = indices("bedHeaters");
    let chambers = indices("chamberHeaters");
    let temp = |i: usize| -> Option<Temp> {
        let h = heaters.get(i)?;
        let off = h["state"].as_str() == Some("off");
        Some(Temp { actual: h["current"].as_f64()?, target: if off { 0.0 } else { h["active"].as_f64().unwrap_or(0.0) } })
    };
    let nozzle_index = (0..heaters.len()).find(|i| !beds.contains(i) && !chambers.contains(i));
    let mut sensors = Vec::new();
    for (n, &i) in chambers.iter().enumerate() {
        if let Some(t) = temp(i) {
            let name = if n == 0 { i18n::tr!("chamber") } else { format!("{} {}", i18n::tr!("chamber"), n + 1) };
            sensors.push(Sensor { name, actual: t.actual, target: Some(t.target) });
        }
    }
    for (i, _) in heaters.iter().enumerate() {
        if Some(i) == nozzle_index || beds.first() == Some(&i) || chambers.contains(&i) {
            continue;
        }
        if let Some(t) = temp(i) {
            sensors.push(Sensor { name: format!("{} {i}", i18n::tr!("heater")), actual: t.actual, target: Some(t.target) });
        }
    }

    let active = matches!(mapped, State::Printing | State::Paused);
    let file = text(job, &["file", "fileName"]).filter(|f| !f.is_empty()).map(|f| f.strip_prefix("0:/gcodes/").map(str::to_string).unwrap_or(f));
    let size = num(job, &["file", "size"]).filter(|s| *s > 0.0);
    let progress = match (num(job, &["filePosition"]), size) {
        (Some(pos), Some(size)) => Some((pos / size).clamp(0.0, 1.0)),
        _ => None,
    };
    let left = &job["timesLeft"];
    let remaining = ["slicer", "file", "filament"].iter().find_map(|k| left[*k].as_f64().filter(|t| *t > 0.0));
    let position = {
        let axes = mv["axes"].as_array().cloned().unwrap_or_default();
        let pos = |l: &str| axes.iter().find(|a| a["letter"].as_str() == Some(l)).and_then(|a| a["userPosition"].as_f64().or_else(|| a["machinePosition"].as_f64()));
        match (pos("X"), pos("Y"), pos("Z")) {
            (Some(x), Some(y), Some(z)) => Some([x, y, z]),
            _ => None,
        }
    };
    let homed = mv["axes"].as_array().map(|axes| axes.iter().filter(|a| a["homed"].as_bool() == Some(true)).filter_map(|a| a["letter"].as_str()).map(str::to_lowercase).collect::<String>());
    Status {
        state: mapped,
        message,
        file: file.filter(|_| active),
        progress: progress.filter(|_| active),
        elapsed_s: num(job, &["duration"]).filter(|_| active),
        remaining_s: remaining.filter(|_| active),
        nozzle: nozzle_index.and_then(temp),
        bed: beds.first().and_then(|&i| temp(i)),
        layer: num(job, &["layer"]).map(|l| l as u32).filter(|_| active),
        total_layers: num(job, &["file", "numLayers"]).map(|l| l as u32).filter(|l| *l > 0 && active),
        fan: None,
        speed_factor: num(mv, &["speedFactor"]),
        flow_factor: mv["extruders"][0]["factor"].as_f64(),
        position,
        homed,
        sensors,
    }
}

/// Nazwa pliku bezpieczna w cudzysłowie G-code (RRF nie ma ucieczek dla `"`).
fn safe_name(name: &str) -> String {
    name.chars().map(|c| if c == '"' || c == '\'' || c == '/' || c == '\\' { '_' } else { c }).collect()
}

/// CRC-32 (IEEE) pliku – RRF sprawdza nim poprawność wysłanych danych.
pub fn crc32(data: &[u8]) -> u32 {
    let mut table = [0u32; 256];
    for (i, t) in table.iter_mut().enumerate() {
        let mut c = i as u32;
        for _ in 0..8 {
            c = if c & 1 != 0 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 };
        }
        *t = c;
    }
    let mut crc = !0u32;
    for &b in data {
        crc = table[((crc ^ b as u32) & 0xFF) as usize] ^ (crc >> 8);
    }
    !crc
}

pub async fn upload(p: &Printer, filename: &str, data: Vec<u8>, start: bool, progress: Option<crate::Progress>) -> Result<()> {
    let full = format!("{GCODES}/{}", safe_name(filename));
    match mode(p).await? {
        Mode::Standalone => {
            let crc = crc32(&data);
            let path = format!("/rr_upload?name={}&crc32={crc:08x}", encode(&full, false));
            let resp = send(p, &p.upload_http, Method::POST, &path, Some((data, "application/octet-stream", progress))).await?;
            let v: Value = resp.json().await.unwrap_or_default();
            rr_ok(&v, "rr_upload")?;
        }
        Mode::Sbc => {
            let path = format!("/machine/file/{}", encode(&full, false));
            send(p, &p.upload_http, Method::PUT, &path, Some((data, "application/octet-stream", progress))).await?;
        }
    }
    if start {
        gcode(p, &format!("M32 \"{full}\"")).await?;
    }
    Ok(())
}

pub async fn command(p: &Printer, cmd: Command) -> Result<()> {
    let code = match cmd {
        Command::Pause => "M25",
        Command::Resume => "M24",
        Command::Cancel => {
            // M0 anuluje tylko wstrzymany wydruk – najpierw pauza.
            if status(p).await?.state == State::Paused { "M0" } else { "M25\nM0" }
        }
        Command::EmergencyStop => "M112",
        Command::FirmwareRestart => "M999",
    };
    gcode(p, code).await
}

pub async fn gcode(p: &Printer, script: &str) -> Result<()> {
    let lines: Vec<&str> = script.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    if lines.is_empty() {
        return Ok(());
    }
    let joined = lines.join("\n");
    session(p).push(true, &joined);
    match mode(p).await? {
        Mode::Standalone => {
            send(p, &p.http, Method::GET, &format!("/rr_gcode?gcode={}", encode(&joined, false)), None).await?;
        }
        Mode::Sbc => {
            let reply = send(p, &p.http, Method::POST, "/machine/code", Some((joined.into_bytes(), "text/plain", None))).await?.text().await.unwrap_or_default();
            session(p).push(false, &reply);
        }
    }
    Ok(())
}

/// Polecenia i odpowiedzi drukarki nowsze niż `since` (odpowiedzi z `rr_reply`).
pub async fn console_log(p: &Printer, since: f64) -> Result<Vec<ConsoleLine>> {
    if mode(p).await? == Mode::Standalone {
        let reply = send(p, &p.http, Method::GET, "/rr_reply", None).await?.text().await.unwrap_or_default();
        if !reply.trim().is_empty() {
            session(p).push(false, &reply);
        }
    }
    Ok(session(p).log.iter().filter(|l| l.time > since).cloned().collect())
}

/// Czas `2024-05-01T10:20:30` → sekundy Unix (czas drukarki traktowany jako UTC).
fn parse_date(s: &str) -> f64 {
    let n: Vec<i64> = s.split(|c: char| !c.is_ascii_digit()).filter(|x| !x.is_empty()).filter_map(|x| x.parse().ok()).collect();
    if n.len() < 6 {
        return 0.0;
    }
    let (y, m, d) = (n[0] - i64::from(n[1] <= 2), n[1], n[2]);
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    (days * 86_400 + n[3] * 3600 + n[4] * 60 + n[5]) as f64
}

/// Zawartość katalogu: (katalog?, nazwa, rozmiar, data).
async fn list_dir(p: &Printer, dir: &str, mode: Mode) -> Result<Vec<(bool, String, u64, f64)>> {
    let mut out = Vec::new();
    match mode {
        Mode::Standalone => {
            let mut first = 0;
            loop {
                let v = get_json(p, &format!("/rr_filelist?dir={}&first={first}", encode(dir, false))).await?;
                rr_ok(&v, "rr_filelist")?;
                for f in v["files"].as_array().into_iter().flatten() {
                    out.push((f["type"].as_str() == Some("d"), f["name"].as_str().unwrap_or_default().to_string(), f["size"].as_u64().unwrap_or(0), f["date"].as_str().map(parse_date).unwrap_or(0.0)));
                }
                match v["next"].as_u64() {
                    Some(n) if n > first => first = n,
                    _ => break,
                }
            }
        }
        Mode::Sbc => {
            let v = get_json(p, &format!("/machine/directory/{}", encode(dir, false))).await?;
            for f in v.as_array().into_iter().flatten() {
                out.push((
                    f["type"].as_str() == Some("d"),
                    f["name"].as_str().unwrap_or_default().to_string(),
                    f["size"].as_u64().unwrap_or(0),
                    f["lastModified"].as_str().map(parse_date).unwrap_or(0.0),
                ));
            }
        }
    }
    Ok(out)
}

pub async fn files(p: &Printer) -> Result<Vec<FileEntry>> {
    let mode = mode(p).await?;
    let mut out = Vec::new();
    // Podkatalogi do 3 poziomów (ścieżki względem 0:/gcodes).
    let mut dirs = vec![(String::new(), 0)];
    while let Some((rel, depth)) = dirs.pop() {
        let dir = if rel.is_empty() { GCODES.to_string() } else { format!("{GCODES}/{rel}") };
        for (is_dir, name, size, modified) in list_dir(p, &dir, mode).await? {
            let path = if rel.is_empty() { name } else { format!("{rel}/{name}") };
            if is_dir {
                if depth < 3 {
                    dirs.push((path, depth + 1));
                }
            } else if name_is_gcode(&path) {
                out.push(FileEntry { path, size, modified, estimated_s: None, filament_mm: None, thumbnail: None, thumbnail_large: None });
            }
        }
    }
    out.sort_by(|a, b| b.modified.total_cmp(&a.modified));
    Ok(out)
}

fn name_is_gcode(path: &str) -> bool {
    let l = path.to_lowercase();
    l.ends_with(".gcode") || l.ends_with(".g") || l.ends_with(".gco") || l.ends_with(".nc")
}

pub async fn start_file(p: &Printer, path: &str) -> Result<()> {
    gcode(p, &format!("M32 \"{GCODES}/{}\"", path.replace('"', "\"\""))).await
}

pub async fn delete_file(p: &Printer, path: &str) -> Result<()> {
    let full = format!("{GCODES}/{path}");
    match mode(p).await? {
        Mode::Standalone => {
            let v = get_json(p, &format!("/rr_delete?name={}", encode(&full, false))).await?;
            rr_ok(&v, "rr_delete")
        }
        Mode::Sbc => send(p, &p.http, Method::DELETE, &format!("/machine/file/{}", encode(&full, false)), None).await.map(|_| ()),
    }
}

/// Kamera z ustawień Duet Web Control (`0:/sys/dwc-settings.json`, `main.webcam`).
pub async fn webcams(p: &Printer) -> Result<Vec<Webcam>> {
    let file = encode("0:/sys/dwc-settings.json", false);
    let path = match mode(p).await? {
        Mode::Standalone => format!("/rr_download?name={file}"),
        Mode::Sbc => format!("/machine/file/{file}"),
    };
    let Ok(v) = get_json(p, &path).await else { return Ok(Vec::new()) };
    let w = if v["main"]["webcam"].is_object() { &v["main"]["webcam"] } else { &v["webcam"] };
    let host = reqwest::Url::parse(&p.url("/")).ok().and_then(|u| u.host_str().map(str::to_string)).unwrap_or_default();
    let Some(url) = w["url"].as_str().map(str::trim).filter(|u| !u.is_empty()) else { return Ok(Vec::new()) };
    let url = p.absolute(&url.replace("[HOSTNAME]", &host));
    let flip = w["flip"].as_str().unwrap_or("none");
    Ok(vec![Webcam {
        name: i18n::tr!("camera"),
        stream_url: Some(url),
        snapshot_url: None,
        flip_h: matches!(flip, "x" | "both"),
        flip_v: matches!(flip, "y" | "both"),
        rotation: w["rotation"].as_u64().unwrap_or(0) as u32,
    }])
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn crc_matches_reference() {
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
    }

    #[test]
    fn parses_rrf_dates() {
        assert_eq!(parse_date("1970-01-02T00:00:01"), 86_401.0);
        assert_eq!(parse_date("2024-03-01T12:00:00"), 1_709_294_400.0);
    }

    #[test]
    fn status_from_object_model() {
        let st = parse_status(
            &json!({"status": "processing"}),
            &json!({"bedHeaters": [0, -1], "chamberHeaters": [2], "heaters": [
                {"current": 59.8, "active": 60.0, "state": "active"},
                {"current": 214.5, "active": 215.0, "state": "active"},
                {"current": 35.0, "active": 40.0, "state": "active"}
            ]}),
            &json!({"file": {"fileName": "0:/gcodes/kostka.gcode", "size": 1000, "numLayers": 50},
                    "filePosition": 250, "duration": 600, "layer": 12,
                    "timesLeft": {"filament": 1900, "file": 1800, "slicer": null}}),
            &json!({"speedFactor": 1.0, "extruders": [{"factor": 0.95}], "axes": [
                {"letter": "X", "userPosition": 10.0, "homed": true},
                {"letter": "Y", "userPosition": 20.0, "homed": true},
                {"letter": "Z", "userPosition": 0.4, "homed": false}
            ]}),
        );
        assert_eq!(st.state, State::Printing);
        assert_eq!(st.file.as_deref(), Some("kostka.gcode"));
        assert_eq!(st.progress, Some(0.25));
        assert_eq!(st.remaining_s, Some(1800.0));
        assert_eq!(st.nozzle, Some(Temp { actual: 214.5, target: 215.0 }));
        assert_eq!(st.bed.unwrap().target, 60.0);
        assert_eq!(st.sensors.len(), 1);
        assert_eq!((st.layer, st.total_layers), (Some(12), Some(50)));
        assert_eq!(st.flow_factor, Some(0.95));
        assert_eq!(st.position, Some([10.0, 20.0, 0.4]));
        assert_eq!(st.homed.as_deref(), Some("xy"));
        let idle = parse_status(&json!({"status": "halted"}), &json!({}), &json!({}), &json!({}));
        assert_eq!(idle.state, State::Error);
        assert_eq!(idle.message.as_deref(), Some("halted"));
    }
}
