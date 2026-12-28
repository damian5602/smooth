// SPDX-License-Identifier: AGPL-3.0-or-later
//! Repetier-Server: REST API `/printer/api/<slug>?a=<polecenie>&data=<json>` z kluczem API
//! w nagłówku `x-api-key`. Jeden serwer obsługuje wiele drukarek – `user` w połączeniu to
//! identyfikator (slug) drukarki; pusty = pierwsza drukarka serwera.
//! <https://www.repetier-server.com/manuals/programming/API/index.html>

use crate::{Command, Error, FileEntry, Info, Printer, Result, Sensor, State, Status, Temp, Webcam, check, encode, map_send_err, num, text};
use reqwest::Method;
use serde_json::{Value, json};

fn req(p: &Printer, client: &reqwest::Client, method: Method, path: &str) -> reqwest::RequestBuilder {
    let mut r = client.request(method, p.url(path));
    if let Some(key) = p.conn.secret.as_deref().filter(|k| !k.is_empty()) {
        r = r.header("x-api-key", key);
    }
    r
}

/// Repetier-Server zgłasza błędy (np. brak klucza) jako `{"error": "…"}` z kodem 200.
fn check_error(v: &Value) -> Result<()> {
    match v.get("error").and_then(Value::as_str) {
        Some(e) if e.to_lowercase().contains("authoriz") || e.to_lowercase().contains("permission") => Err(Error::Unauthorized),
        Some(e) => Err(Error::Protocol(e.to_string())),
        None => Ok(()),
    }
}

async fn get(p: &Printer, path: &str) -> Result<Value> {
    let url = p.url(path);
    let resp = req(p, &p.http, Method::GET, path).send().await.map_err(|e| map_send_err(&url, e))?;
    let v: Value = check(resp).await?.json().await.map_err(|e| Error::Protocol(e.to_string()))?;
    check_error(&v)?;
    Ok(v)
}

/// Polecenie API dla drukarki `slug`.
async fn api(p: &Printer, slug: &str, action: &str, data: Option<Value>) -> Result<Value> {
    let data = data.map(|d| format!("&data={}", encode(&d.to_string(), false))).unwrap_or_default();
    get(p, &format!("/printer/api/{}?a={action}{data}", encode(slug, false))).await
}

/// Lista drukarek serwera (`/printer/list` – działa we wszystkich wersjach serwera).
async fn printers(p: &Printer) -> Result<Vec<Value>> {
    let v = get(p, "/printer/list").await?;
    let list = if v.is_array() { &v } else { &v["data"] };
    Ok(list.as_array().cloned().unwrap_or_default())
}

/// Czy slug drukarki Repetier-Servera jest bezpieczny w ścieżce adresu (`[A-Za-z0-9_-]+`) –
/// bez `.`/`..`, `/`, `?` i innych znaków zmieniających znaczenie adresu.
pub fn valid_slug(slug: &str) -> bool {
    !slug.is_empty() && slug.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

/// Slug drukarki: z ustawień albo pierwsza drukarka serwera (zapamiętana).
async fn slug(p: &Printer) -> Result<String> {
    if let Some(s) = p.conn.user.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        if !valid_slug(s) {
            return Err(Error::Protocol(i18n::tr!("invalid Repetier-Server printer slug “{slug}” (allowed: letters, digits, _ and -)", slug = s)));
        }
        return Ok(s.to_string());
    }
    if let Some(s) = p.repetier_slug.lock().ok().and_then(|g| g.clone()) {
        return Ok(s);
    }
    let first = printers(p).await?.iter().find_map(|x| text(x, &["slug"]).filter(|s| valid_slug(s))).ok_or_else(|| Error::Protocol(i18n::tr!("no printers configured in Repetier-Server")))?;
    if let Ok(mut g) = p.repetier_slug.lock() {
        *g = Some(first.clone());
    }
    Ok(first)
}

pub async fn info(p: &Printer) -> Result<Info> {
    let v = get(p, "/printer/info").await?;
    let server = text(&v, &["name"]).unwrap_or_else(|| "Repetier-Server".into());
    let version = text(&v, &["version"]).map(|s| format!(" {s}")).unwrap_or_default();
    let slug = slug(p).await?;
    // Sprawdza klucz API i istnienie drukarki.
    let list = api(p, &slug, "listPrinter", None).await?;
    let entry = list.as_array().and_then(|l| l.iter().find(|x| text(x, &["slug"]).as_deref() == Some(&slug)));
    let Some(entry) = entry else {
        return Err(Error::Protocol(i18n::tr!("printer “{slug}” not found on the server", slug = slug)));
    };
    let name = text(entry, &["name"]).unwrap_or(slug);
    Ok(Info { description: format!("{server}{version}, {name}"), console: true })
}

pub async fn status(p: &Printer) -> Result<Status> {
    let slug = slug(p).await?;
    let list = api(p, &slug, "listPrinter", None).await?;
    let entry = list.as_array().and_then(|l| l.iter().find(|x| text(x, &["slug"]).as_deref() == Some(&slug))).cloned().ok_or_else(|| Error::Protocol("listPrinter".into()))?;
    let states = api(p, &slug, "stateList", Some(json!({"includeHistory": false}))).await?;
    let st = states.get(&slug).cloned().unwrap_or_default();
    Ok(parse_status(&entry, &st))
}

/// Status z wpisu `listPrinter` (zadanie) i `stateList` (temperatury, pozycja).
pub fn parse_status(entry: &Value, st: &Value) -> Status {
    let online = entry["online"].as_i64().map(|o| o != 0).or_else(|| entry["online"].as_bool()).unwrap_or(true);
    let job = text(entry, &["job"]).filter(|j| !j.is_empty() && j != "none");
    let paused = entry["paused"].as_bool().unwrap_or(false) || entry["pauseState"].as_i64().is_some_and(|s| s > 0);
    let state = if !online {
        State::Error
    } else if job.is_some() && paused {
        State::Paused
    } else if job.is_some() {
        State::Printing
    } else {
        State::Idle
    };
    let active = job.is_some();
    let elapsed = num(entry, &["printedTimeComp"]).filter(|_| active);
    let remaining = match (num(entry, &["printTime"]), elapsed) {
        (Some(total), Some(done)) if total > 0.0 => Some((total - done).max(0.0)),
        _ => None,
    };
    let temp = |h: &Value| Some(Temp { actual: h["tempRead"].as_f64()?, target: h["tempSet"].as_f64().unwrap_or(0.0) });
    let extruder = st["activeExtruder"].as_u64().unwrap_or(0) as usize;
    let nozzle = st["extruder"].get(extruder).or_else(|| st["extruder"].get(0)).and_then(temp);
    let bed = st["heatedBeds"].get(0).or_else(|| st.get("heatedBed").filter(|b| b.is_object())).and_then(temp);
    let mut sensors = Vec::new();
    for (i, c) in st["heatedChambers"].as_array().into_iter().flatten().enumerate() {
        if let Some(t) = temp(c) {
            let name = if i == 0 { i18n::tr!("chamber") } else { format!("{} {}", i18n::tr!("chamber"), i + 1) };
            sensors.push(Sensor { name, actual: t.actual, target: Some(t.target) });
        }
    }
    let fan = st["fans"][0]["voltage"].as_f64().map(|v| if st["fans"][0]["on"].as_bool() == Some(false) { 0.0 } else { v / 255.0 }).or_else(|| {
        let v = st["fanVoltage"].as_f64()?;
        Some(if st["fanOn"].as_bool() == Some(false) { 0.0 } else { v / 255.0 })
    });
    let homed: String = [("hasXHome", 'x'), ("hasYHome", 'y'), ("hasZHome", 'z')].iter().filter(|(k, _)| st[*k].as_bool() == Some(true)).map(|(_, c)| *c).collect();
    Status {
        state,
        message: (!online).then(|| i18n::tr!("printer offline")),
        file: job,
        progress: num(entry, &["done"]).map(|d| (d / 100.0).clamp(0.0, 1.0)).filter(|_| active),
        elapsed_s: elapsed,
        remaining_s: remaining,
        nozzle,
        bed,
        layer: num(st, &["layer"]).map(|l| l as u32).filter(|l| active && *l > 0),
        total_layers: None,
        fan,
        speed_factor: num(st, &["speedMultiply"]).map(|s| s / 100.0),
        flow_factor: num(st, &["flowMultiply"]).map(|s| s / 100.0),
        position: match (num(st, &["x"]), num(st, &["y"]), num(st, &["z"])) {
            (Some(x), Some(y), Some(z)) => Some([x, y, z]),
            _ => None,
        },
        homed: (!st.is_null()).then_some(homed),
        sensors,
    }
}

pub async fn upload(p: &Printer, filename: &str, data: Vec<u8>, start: bool, progress: Option<crate::Progress>) -> Result<()> {
    let slug = slug(p).await?;
    // Kolejka zadań (`job`) drukuje od razu, gdy drukarka jest wolna; `model` – tylko zapis.
    let target = if start { "job" } else { "model" };
    let path = format!("/printer/{target}/{}?a=upload&name={}", encode(&slug, false), encode(filename, false));
    let part = crate::file_part(data, filename, "application/octet-stream", progress);
    let form = reqwest::multipart::Form::new().text("a", "upload").text("name", filename.to_string()).part("filename", part);
    let resp = req(p, &p.upload_http, Method::POST, &path).multipart(form).send().await.map_err(|e| map_send_err(&p.url(&path), e))?;
    let body = check(resp).await?.text().await.unwrap_or_default();
    if let Ok(v) = serde_json::from_str::<Value>(&body) {
        check_error(&v)?;
    }
    Ok(())
}

pub async fn command(p: &Printer, cmd: Command) -> Result<()> {
    let slug = slug(p).await?;
    match cmd {
        // Polecenie serwera `@pause` wstrzymuje zadanie (jak przycisk w interfejsie).
        Command::Pause => api(p, &slug, "send", Some(json!({"cmd": "@pause"}))).await,
        Command::Resume => api(p, &slug, "continueJob", None).await,
        Command::Cancel => api(p, &slug, "stopJob", None).await,
        Command::EmergencyStop | Command::FirmwareRestart => return Err(Error::Unsupported("Repetier-Server")),
    }
    .map(|_| ())
}

pub async fn gcode(p: &Printer, script: &str) -> Result<()> {
    let slug = slug(p).await?;
    for line in script.lines().map(str::trim).filter(|l| !l.is_empty()) {
        api(p, &slug, "send", Some(json!({"cmd": line}))).await?;
    }
    Ok(())
}

/// Zapisane modele G-code (`listModels`), od najnowszego.
async fn models(p: &Printer, slug: &str) -> Result<Vec<Value>> {
    let v = api(p, slug, "listModels", Some(json!({"group": "*"}))).await?;
    Ok(v["data"].as_array().cloned().unwrap_or_default())
}

pub async fn files(p: &Printer) -> Result<Vec<FileEntry>> {
    let slug = slug(p).await?;
    let mut out: Vec<FileEntry> = models(p, &slug)
        .await?
        .iter()
        .map(|m| {
            let created = m["created"].as_f64().unwrap_or(0.0);
            FileEntry {
                path: text(m, &["name"]).unwrap_or_default(),
                size: m["length"].as_u64().unwrap_or(0),
                // Serwer podaje czas w milisekundach.
                modified: if created > 1e11 { created / 1000.0 } else { created },
                estimated_s: m["printTime"].as_f64().filter(|t| *t > 0.0),
                filament_mm: m["filamentTotal"].as_f64().filter(|f| *f > 0.0),
                thumbnail: None,
                thumbnail_large: None,
            }
        })
        .collect();
    out.sort_by(|a, b| b.modified.total_cmp(&a.modified));
    Ok(out)
}

/// Identyfikator modelu o danej nazwie.
async fn model_id(p: &Printer, slug: &str, name: &str) -> Result<Value> {
    models(p, slug)
        .await?
        .into_iter()
        .filter(|m| text(m, &["name"]).as_deref() == Some(name))
        .max_by(|a, b| a["created"].as_f64().unwrap_or(0.0).total_cmp(&b["created"].as_f64().unwrap_or(0.0)))
        .map(|m| m["id"].clone())
        .ok_or_else(|| Error::Protocol(i18n::tr!("file “{name}” not found", name = name)))
}

pub async fn start_file(p: &Printer, path: &str) -> Result<()> {
    let slug = slug(p).await?;
    let id = model_id(p, &slug, path).await?;
    api(p, &slug, "copyModel", Some(json!({"id": id, "autostart": true}))).await.map(|_| ())
}

pub async fn delete_file(p: &Printer, path: &str) -> Result<()> {
    let slug = slug(p).await?;
    let id = model_id(p, &slug, path).await?;
    api(p, &slug, "removeModel", Some(json!({"id": id}))).await.map(|_| ())
}

/// Kamery z konfiguracji drukarki (`getPrinterConfig`: `webcams` albo starsze `webcam`).
pub async fn webcams(p: &Printer) -> Result<Vec<Webcam>> {
    let slug = slug(p).await?;
    let v = api(p, &slug, "getPrinterConfig", None).await?;
    let list: Vec<Value> = match v["webcams"].as_array() {
        Some(l) => l.clone(),
        None if v["webcam"].is_object() => vec![v["webcam"].clone()],
        None => Vec::new(),
    };
    let url = |w: &Value, k: &str| {
        w[k].as_str().map(str::trim).filter(|s| !s.is_empty()).map(|s| {
            if s.starts_with("http://") || s.starts_with("https://") {
                s.to_string()
            } else {
                // Ścieżki względne serwuje sam Repetier-Server (port API).
                p.url(&format!("/{}", s.trim_start_matches('/')))
            }
        })
    };
    Ok(list
        .iter()
        .enumerate()
        .filter_map(|(i, w)| {
            let cam = Webcam {
                name: if list.len() > 1 { format!("{} {}", i18n::tr!("camera"), i + 1) } else { i18n::tr!("camera") },
                stream_url: url(w, "dynamicUrl"),
                snapshot_url: url(w, "staticUrl"),
                flip_h: false,
                flip_v: false,
                rotation: 0,
            };
            (cam.stream_url.is_some() || cam.snapshot_url.is_some()).then_some(cam)
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn idle_offline_and_paused() {
        let idle = parse_status(&json!({"online": 1, "job": "none"}), &json!({}));
        assert_eq!(idle.state, State::Idle);
        let off = parse_status(&json!({"online": 0, "job": "none"}), &json!({}));
        assert_eq!(off.state, State::Error);
        let paused = parse_status(&json!({"online": 1, "job": "a.gcode", "paused": true, "done": 50.0}), &json!({}));
        assert_eq!(paused.state, State::Paused);
        assert_eq!(paused.progress, Some(0.5));
    }
}
