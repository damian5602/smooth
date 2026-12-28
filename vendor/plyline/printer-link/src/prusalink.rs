// SPDX-License-Identifier: AGPL-3.0-or-later
//! PrusaLink: REST API v1, Digest (użytkownik `maker`) albo klucz API.
//! <https://github.com/prusa3d/Prusa-Link-Web/blob/master/spec/openapi.yaml>

use crate::{Command, Error, Info, Printer, Result, State, Status, Temp, check, digest, map_send_err, num, text};
use reqwest::Method;

/// Kodowanie nazwy pliku w ścieżce URL.
fn encode(name: &str) -> String {
    name.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

/// Treść żądania z dodatkowymi nagłówkami.
type Body<'a> = (Vec<u8>, Vec<(&'a str, &'a str)>, Option<crate::Progress>);

/// Wysyła żądanie; przy Digest dołącza nagłówek `Authorization` i ponawia raz po 401
/// (nowy `nonce`). `body` jest klonowane tylko przy ponowieniu.
async fn send(p: &Printer, client: &reqwest::Client, method: Method, path: &str, body: Option<Body<'_>>) -> Result<reqwest::Response> {
    let url = p.url(path);
    let user = p.conn.user.clone().filter(|u| !u.is_empty());
    let build = |auth: Option<String>, body: Option<&Body>| {
        let mut r = p.req_with(client, method.clone(), path);
        if let Some(a) = auth {
            r = r.header("Authorization", a);
        }
        if let Some((data, headers, progress)) = body {
            for (k, v) in headers {
                r = r.header(*k, *v);
            }
            r = r.header("Content-Length", data.len().to_string());
            r = r.body(crate::progress_body(data.clone(), progress.clone()));
        }
        r
    };
    let auth = |p: &Printer| -> Option<String> {
        let user = user.as_deref()?;
        let mut guard = p.digest.lock().ok()?;
        let ch = guard.as_mut()?;
        let cnonce = format!("{:016x}", rand::random::<u64>());
        Some(digest::authorization(ch, user, p.conn.secret.as_deref().unwrap_or(""), method.as_str(), path, &cnonce))
    };
    let resp = build(auth(p), body.as_ref()).send().await.map_err(|e| map_send_err(&url, e))?;
    if resp.status().as_u16() != 401 || user.is_none() {
        return Ok(resp);
    }
    let challenge = resp.headers().get_all("www-authenticate").iter().filter_map(|h| h.to_str().ok()).find_map(digest::parse).ok_or(Error::Unauthorized)?;
    let fresh = p.digest.lock().map(|g| g.as_ref().map(|c| c.nonce != challenge.nonce).unwrap_or(true)).unwrap_or(true);
    if let Ok(mut g) = p.digest.lock() {
        *g = Some(challenge);
    }
    if !fresh {
        // Ten sam nonce i nadal 401 – złe hasło.
        return Err(Error::Unauthorized);
    }
    build(auth(p), body.as_ref()).send().await.map_err(|e| map_send_err(&url, e))
}

async fn get_json(p: &Printer, path: &str) -> Result<Option<serde_json::Value>> {
    let resp = check(send(p, &p.http, Method::GET, path, None).await?).await?;
    if resp.status().as_u16() == 204 {
        return Ok(None);
    }
    resp.json().await.map(Some).map_err(|e| Error::Protocol(e.to_string()))
}

pub async fn info(p: &Printer) -> Result<Info> {
    let v = get_json(p, "/api/version").await?.unwrap_or_default();
    // /api/version bywa dostępne bez logowania – uprawnienia sprawdza /api/v1/status.
    get_json(p, "/api/v1/status").await?;
    let name = text(&v, &["text"]).unwrap_or_else(|| "PrusaLink".into());
    let fw = text(&v, &["firmware"]).map(|f| format!(", firmware {f}")).unwrap_or_default();
    Ok(Info { description: format!("{name}{fw}"), console: false })
}

pub async fn status(p: &Printer) -> Result<Status> {
    let v = get_json(p, "/api/v1/status").await?.unwrap_or_default();
    let st = text(&v, &["printer", "state"]).ok_or_else(|| Error::Protocol("printer.state".into()))?;
    let state = match st.as_str() {
        "PRINTING" => State::Printing,
        "PAUSED" => State::Paused,
        "FINISHED" => State::Finished,
        "STOPPED" => State::Cancelled,
        "ERROR" | "ATTENTION" => State::Error,
        "BUSY" => State::Busy,
        "IDLE" | "READY" => State::Idle,
        _ => State::Busy,
    };
    let job_id = num(&v, &["job", "id"]);
    let file = if job_id.is_some() { get_json(p, "/api/v1/job").await.ok().flatten().and_then(|j| text(&j, &["file", "display_name"]).or_else(|| text(&j, &["file", "name"]))) } else { None };
    let t = |a: &str, b: &str| Some(Temp { actual: num(&v, &["printer", a])?, target: num(&v, &["printer", b]).unwrap_or(0.0) });
    Ok(Status {
        state,
        message: matches!(state, State::Error).then(|| st.clone()),
        file,
        progress: num(&v, &["job", "progress"]).map(|x| x / 100.0),
        elapsed_s: num(&v, &["job", "time_printing"]),
        remaining_s: num(&v, &["job", "time_remaining"]),
        nozzle: t("temp_nozzle", "target_nozzle"),
        bed: t("temp_bed", "target_bed"),
        layer: None,
        total_layers: None,
        fan: None,
        speed_factor: num(&v, &["printer", "speed"]).map(|s| s / 100.0),
        flow_factor: num(&v, &["printer", "flow"]).map(|s| s / 100.0),
        position: match (num(&v, &["printer", "axis_x"]), num(&v, &["printer", "axis_y"]), num(&v, &["printer", "axis_z"])) {
            (Some(x), Some(y), Some(z)) => Some([x, y, z]),
            _ => None,
        },
        homed: None,
        sensors: Vec::new(),
    })
}

/// Pierwszy dostępny nośnik do zapisu (`usb` w MK4/MINI/XL, `local` w MK3 z RPi).
async fn storage(p: &Printer) -> String {
    let fallback = "usb".to_string();
    let Ok(Some(v)) = get_json(p, "/api/v1/storage").await else { return fallback };
    v.get("storage_list")
        .and_then(|l| l.as_array())
        .and_then(|l| l.iter().find(|s| s.get("available").and_then(|a| a.as_bool()).unwrap_or(false) && !s.get("read_only").and_then(|a| a.as_bool()).unwrap_or(false)))
        .and_then(|s| text(s, &["path"]))
        .map(|path| path.trim_matches('/').to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or(fallback)
}

pub async fn upload(p: &Printer, filename: &str, data: Vec<u8>, start: bool, progress: Option<crate::Progress>) -> Result<()> {
    // Najpierw lekkie żądanie: pobiera nonce Digest i nośnik, zanim wyślemy duży plik.
    let storage = storage(p).await;
    let path = format!("/api/v1/files/{storage}/{}", encode(filename));
    let headers = vec![("Content-Type", "text/x.gcode"), ("Print-After-Upload", if start { "?1" } else { "?0" }), ("Overwrite", "?1")];
    let resp = send(p, &p.upload_http, Method::PUT, &path, Some((data, headers, progress))).await?;
    check(resp).await.map(|_| ())
}

pub async fn command(p: &Printer, cmd: Command) -> Result<()> {
    let v = get_json(p, "/api/v1/status").await?.unwrap_or_default();
    let id = num(&v, &["job", "id"]).ok_or_else(|| Error::Busy(i18n::tr!("no active job")))? as u64;
    let (method, path) = match cmd {
        Command::Pause => (Method::PUT, format!("/api/v1/job/{id}/pause")),
        Command::Resume => (Method::PUT, format!("/api/v1/job/{id}/resume")),
        Command::Cancel => (Method::DELETE, format!("/api/v1/job/{id}")),
        Command::EmergencyStop | Command::FirmwareRestart => return Err(Error::Unsupported("PrusaLink")),
    };
    check(send(p, &p.http, method, &path, None).await?).await.map(|_| ())
}

#[cfg(test)]
mod tests {
    #[test]
    fn encodes_filename() {
        assert_eq!(super::encode("Kostka 20mm_PLA.gcode"), "Kostka%2020mm_PLA.gcode");
        assert_eq!(super::encode("żółw.gcode"), "%C5%BC%C3%B3%C5%82w.gcode");
    }
}
