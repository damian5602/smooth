//! LAN monitoring and confirmed axis homing. Only the configured printer receives its API key.
use super::{request, Request};
use crate::image::{decode, Pixels};
use serde_json::Value;
use smooth_core::config::{Printer, PrinterProtocol as Protocol};
mod plyline;
pub use plyline::Device;
use windows::Win32::Networking::WinHttp::{WinHttpCrackUrl, ICU_REJECT_USERPWD, URL_COMPONENTS};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Idle,
    Busy,
    Printing,
    Paused,
    Finished,
    Cancelled,
    Fault,
    Offline,
    Denied,
    Invalid,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Heat {
    pub actual: Option<f64>,
    pub target: Option<f64>,
}

impl Heat {
    fn read(value: &Value) -> Self {
        let actual = value["temperature"].as_f64().or_else(|| value["actual"].as_f64()).filter(|t| (-100.0..=1500.0).contains(t));
        let target = value["target"].as_f64().filter(|t| (0.0..=1500.0).contains(t));
        Self { actual, target }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Model {
    pub layer: Option<u32>,
    pub total: Option<u32>,
    file: String,
    pub thumbnail: Option<std::sync::Arc<Pixels>>,
}
#[derive(Clone, Debug)]
pub struct Report {
    pub model: Model,
    pub heat: [Heat; 3],
    pub can_home: bool,
    pub phase: Phase,
    pub progress: Option<f32>,
    pub detail: String,
    pub remaining: Option<i64>,
}

pub(super) fn address(raw: &str) -> Option<String> {
    let raw = raw.trim();
    if raw.is_empty() || raw.len() > 2048 || raw.contains(['#', '\\', '@']) || raw.contains(char::is_whitespace) || raw.contains(char::is_control) {
        return None;
    }
    let url = if raw.contains("://") { raw.to_owned() } else { format!("http://{raw}") };
    if !url.starts_with("http://") && !url.starts_with("https://") {
        return None;
    }
    let mut parts = URL_COMPONENTS { dwStructSize: size_of::<URL_COMPONENTS>() as u32, dwHostNameLength: u32::MAX, ..Default::default() };
    unsafe { WinHttpCrackUrl(&url.encode_utf16().collect::<Vec<_>>(), ICU_REJECT_USERPWD.0, &mut parts).ok()? };
    (parts.dwHostNameLength > 0 && parts.nPort != 0).then_some(url)
}

fn scope(p: &Printer) -> String {
    match p.protocol {
        Protocol::Moonraker | Protocol::Octoprint => format!("Smooth printer\n{}", p.url),
        _ => format!("Smooth printer\n{:?}\n{}\n{}", p.protocol, p.url, p.user),
    }
}

pub fn configure(mut p: Printer, key: &str) -> Option<Printer> {
    p.url = address(&p.url)?.trim_end_matches('/').to_owned();
    if p.name.trim().is_empty() || p.name.contains(char::is_control) || p.url.contains('?') || key.contains(char::is_control) {
        return None;
    }
    if !plyline::valid(&p) {
        return None;
    }
    if !p.camera.is_empty() {
        p.camera = address(&p.camera)?;
    }
    if !key.is_empty() {
        p.sealed = crate::scoped_crypt(&scope(&p), key.as_bytes(), true).ok()?;
    }
    Some(p)
}

fn secret(p: &Printer) -> Result<String, Phase> {
    if address(&p.url).as_deref() != Some(&p.url) || p.url.contains('?') {
        return Err(Phase::Invalid);
    }
    let key = if p.sealed.is_empty() {
        String::new()
    } else {
        let clear = crate::scoped_crypt(&scope(p), &p.sealed, false).map_err(|_| Phase::Denied)?;
        String::from_utf8(clear).map_err(|_| Phase::Denied)?
    };
    if key.contains(char::is_control) {
        return Err(Phase::Denied);
    }
    Ok(key)
}

fn api(p: &Printer, path: &str, body: Option<&'static str>) -> Result<Value, Phase> {
    let key = secret(p)?;
    let data = request(&format!("{}{path}", p.url), 512 * 1024, |_| {}, Request::Printer(&key, body)).map_err(|e| {
        if super::denied(&e) {
            Phase::Denied
        } else if super::missing(&e) {
            Phase::Invalid
        } else {
            Phase::Offline
        }
    })?;
    if body.is_some() && p.protocol == Protocol::Octoprint && data.is_empty() {
        return Ok(Value::Null);
    }
    serde_json::from_slice(&data).map_err(|_| Phase::Invalid)
}

fn parse(v: &Value, octo: bool) -> Result<Report, Phase> {
    let s = &v["result"]["status"];
    let job = &s["print_stats"];
    let hooks = &s["webhooks"];
    let error = v["error"].as_str().or_else(|| v["error"]["message"].as_str());
    let (state, progress, file, message) = if octo {
        (v["state"].as_str(), v["progress"]["completion"].as_f64().map(|n| n / 100.), v["job"]["file"]["name"].as_str(), error)
    } else if hooks["state"].as_str().is_some_and(|s| s != "ready") {
        (Some("error"), None, None, hooks["state_message"].as_str())
    } else {
        (job["state"].as_str(), s["virtual_sdcard"]["progress"].as_f64().or_else(|| s["display_status"]["progress"].as_f64()), job["filename"].as_str(), job["message"].as_str().or(error))
    };
    let phase = match state.unwrap_or_default().to_ascii_lowercase().as_str() {
        _ if error.is_some() => Phase::Fault,
        // OctoPrint returns to Operational after a successful job, but also after a cancellation.
        "operational" if octo && progress == Some(1.0) && v["progress"]["printTimeLeft"].as_f64().is_none_or(|t| t == 0.) => Phase::Finished,
        "operational" | "standby" | "ready" | "idle" => Phase::Idle,
        "printing" | "starting" | "resuming" | "finishing" => Phase::Printing,
        "paused" | "pausing" => Phase::Paused,
        "complete" | "finished" => Phase::Finished,
        "cancelled" | "cancelling" => Phase::Cancelled,
        "error" | "closedwitherror" | "shutdown" => Phase::Fault,
        "offline" | "closed" | "offline after error" => Phase::Offline,
        _ => return Err(Phase::Invalid),
    };
    let progress = match phase {
        Phase::Printing | Phase::Paused => progress.filter(|n| (0.0..=1.0).contains(n)).map(|n| n as f32),
        Phase::Finished => Some(1.0),
        _ => None,
    };
    let detail = match phase {
        Phase::Fault => message,
        Phase::Idle | Phase::Offline => None,
        _ => file.and_then(|s| s.rsplit(['/', '\\']).next()),
    }
    .unwrap_or_default()
    .chars()
    .filter(|c| !c.is_control())
    .take(200)
    .collect();
    let remaining = if phase != Phase::Printing {
        None
    } else if octo {
        v["progress"]["printTimeLeft"].as_f64()
    } else {
        job["print_duration"].as_f64().zip(progress.filter(|n| *n > 0.01)).map(|(secs, f)| secs * (1.0 / f as f64 - 1.0))
    }
    .filter(|n| (1.0..=31_536_000.0).contains(n))
    .map(|n| n.round() as i64);
    let chamber = ["heater_generic chamber", "temperature_sensor chamber_temp", "temperature_sensor chamber", "temperature_fan chamber_fan"]
        .iter()
        .map(|name| Heat::read(&s[*name]))
        .find(|v| v.actual.is_some())
        .unwrap_or_default();
    let heat = [Heat::read(&s["extruder"]), Heat::read(&s["heater_bed"]), chamber];
    let can_home = !octo && phase == Phase::Idle && hooks["state"] == "ready" && matches!(s["idle_timeout"]["state"].as_str(), Some("Idle" | "Ready"));
    let number = |v: &Value| v.as_u64().and_then(|n| u32::try_from(n).ok());
    let info = &job["info"];
    let model = Model { file: file.unwrap_or_default().into(), layer: number(&info["current_layer"]), total: number(&info["total_layer"]).filter(|n| *n > 0), ..Default::default() };
    Ok(Report { model, phase, progress, detail, remaining, heat, can_home })
}

fn thumbnail_path(file: &str, relative: &str) -> Option<String> {
    use smooth_core::search::encode;
    let parent = file.rsplit_once('/').map(|(dir, _)| dir);
    let path = parent
        .into_iter()
        .flat_map(|dir| dir.split('/'))
        .chain(relative.split('/'))
        .map(|s| (!matches!(s, "" | "." | "..") && !s.contains(['\\', ':']) && !s.contains(char::is_control)).then(|| encode(s)))
        .collect::<Option<Vec<_>>>()?;
    Some(format!("/server/files/gcodes/{}", path.join("/")))
}
fn thumbnail(p: &Printer, file: &str) -> Option<Pixels> {
    let metadata = api(p, &format!("/server/files/metadata?filename={}", smooth_core::search::encode(file)), None).ok()?;
    let item = metadata["result"]["thumbnails"].as_array()?.iter().filter(|t| t["relative_path"].is_string()).min_by_key(|t| t["width"].as_u64().unwrap_or(0).abs_diff(160))?;
    let path = thumbnail_path(file, item["relative_path"].as_str()?)?;
    let data = request(&format!("{}{path}", p.url), 2 << 20, |_| {}, Request::Printer(&secret(p).ok()?, None)).ok()?;
    decode(&data, 160).ok()
}

fn status(p: &Printer) -> Report {
    let path = if p.protocol == Protocol::Octoprint {
        "/api/job"
    } else {
        "/printer/objects/query?print_stats&virtual_sdcard&display_status&webhooks&idle_timeout&extruder&heater_bed&heater_generic%20chamber&temperature_sensor%20chamber_temp&temperature_sensor%20chamber&temperature_fan%20chamber_fan"
    };
    let job = api(p, path, None);
    let operational = p.protocol == Protocol::Octoprint && job.as_ref().is_ok_and(|v| v["state"].as_str().is_some_and(|s| s.eq_ignore_ascii_case("Operational")));
    let mut r = job.and_then(|v| parse(&v, p.protocol == Protocol::Octoprint)).unwrap_or_else(|phase| Report {
        model: Model::default(),
        phase,
        detail: String::new(),
        progress: None,
        remaining: None,
        heat: Default::default(),
        can_home: false,
    });
    if p.protocol == Protocol::Octoprint && matches!(r.phase, Phase::Idle | Phase::Printing | Phase::Paused | Phase::Finished | Phase::Cancelled) {
        if let Ok(v) = api(p, "/api/printer", None) {
            let t = &v["temperature"];
            r.heat = [Heat::read(&t["tool0"]), Heat::read(&t["bed"]), Heat::read(&t["chamber"])];
            let f = &v["state"]["flags"];
            r.can_home = (r.phase == Phase::Idle || operational && r.phase == Phase::Finished)
                && f["ready"] == true
                && f["operational"] == true
                && ["printing", "paused", "pausing", "cancelling", "error", "closedOrError"].iter().all(|k| f[*k] != true);
            if r.can_home {
                r.progress = None;
            }
        }
    }
    r
}

/// Recheck at the printer after confirmation. A timeout is ambiguous, never retry a move.
pub fn home(p: &Printer) -> Result<(), Phase> {
    if !matches!(p.protocol, Protocol::Moonraker | Protocol::Octoprint) {
        return Err(Phase::Invalid);
    }
    let r = status(p);
    if !r.can_home {
        return Err(r.phase);
    }
    if p.protocol == Protocol::Octoprint {
        let result = api(p, "/api/printer/printhead", Some(r#"{"command":"home","axes":["x","y","z"]}"#))?;
        if !result.is_null() {
            return Err(Phase::Invalid);
        }
    } else {
        let result = api(p, "/printer/gcode/script", Some(r#"{"script":"G28"}"#))?;
        if result["result"] != "ok" {
            return Err(Phase::Fault);
        }
    }
    Ok(())
}

pub(super) fn jpeg(data: &[u8]) -> Option<&[u8]> {
    let start = data.windows(2).position(|w| w == [0xff, 0xd8])?;
    let end = data[start..].windows(2).position(|w| w == [0xff, 0xd9])?;
    Some(&data[start..start + end + 2])
}

fn camera_url(p: &Printer, advertised: &str) -> Option<String> {
    let (scheme, rest) = p.url.split_once("://")?;
    let authority = rest.split('/').next()?;
    let host = authority.strip_suffix(":7125").unwrap_or(authority);
    if advertised.contains("://") {
        let url = address(advertised)?;
        let other = url.split_once("://")?.1.split('/').next()?;
        let hostname = |s: &str| s.rsplit_once(':').filter(|(_, port)| port.parse::<u16>().is_ok()).map_or(s, |x| x.0).to_ascii_lowercase();
        return (hostname(host) == hostname(other)).then_some(url);
    }
    address(&format!("{scheme}://{host}/{}", advertised.trim_start_matches('/')))
}

fn camera(p: &Printer) -> Option<Pixels> {
    let url = if !p.camera.is_empty() {
        address(&p.camera)?
    } else {
        let webcams = (p.protocol == Protocol::Moonraker).then(|| api(p, "/server/webcams/list", None).ok()).flatten();
        let cam = webcams.as_ref().and_then(|v| v["result"]["webcams"].as_array()).and_then(|list| list.iter().find(|cam| cam["enabled"].as_bool() != Some(false)));
        let path = cam.and_then(|cam| ["snapshot_url", "stream_url"].into_iter().find_map(|k| cam[k].as_str().filter(|s| !s.is_empty()))).unwrap_or("/webcam/?action=snapshot");
        camera_url(p, path)?
    };
    frame(&url)
}

fn frame(url: &str) -> Option<Pixels> {
    let data = request(url, 4 << 20, |_| {}, Request::Camera).ok()?;
    decode(&data, 800).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn layer_and_preview() {
        let r = parse(&json!({"result":{"status":{"print_stats":{"state":"printing","info":{"current_layer":4,"total_layer":12}}}}}), false).unwrap();
        assert_eq!((r.model.layer, r.model.total), (Some(4), Some(12)));
        assert_eq!(thumbnail_path("a b/x.gcode", ".thumbs/part.png").unwrap(), "/server/files/gcodes/a%20b/.thumbs/part.png");
        for bad in ["../other", "//example.org/file", "http://example.org"] {
            assert!(thumbnail_path("file", bad).is_none());
        }
    }
    #[test]
    fn moonraker_reports_progress_and_firmware_failures() {
        let mut v = json!({"result":{"status":{"print_stats":{"state":"printing","filename":"jobs/part.gcode","print_duration":60},"virtual_sdcard":{"progress":0.25}}}});
        let r = parse(&v, false).unwrap();
        assert_eq!((r.phase, r.progress, r.remaining, r.detail.as_str()), (Phase::Printing, Some(0.25), Some(180), "part.gcode"));
        v["result"]["status"]["webhooks"] = json!({"state":"shutdown","state_message":"Heater error"});
        let r = parse(&v, false).unwrap();
        assert_eq!((r.phase, r.progress, r.detail.as_str()), (Phase::Fault, None, "Heater error"));
        assert_eq!(parse(&json!({}), false).unwrap_err(), Phase::Invalid);
    }
    #[test]
    fn heat_and_motion_require_known_idle_state() {
        let mut v = json!({"result":{"status":{"print_stats":{"state":"standby"},"webhooks":{"state":"ready"},"idle_timeout":{"state":"Idle"},
            "heater_bed":{"temperature":54.1,"target":60},"temperature_sensor chamber_temp":{"temperature":30.0}}}});
        let r = parse(&v, false).unwrap();
        assert_eq!(r.heat[1], Heat { actual: Some(54.1), target: Some(60.0) });
        assert_eq!(r.heat[2].actual, Some(30.0));
        assert!(r.can_home);
        for state in ["paused", "printing", "complete", "error", "cancelled"] {
            v["result"]["status"]["print_stats"]["state"] = json!(state);
            assert!(!parse(&v, false).unwrap().can_home);
        }
        v["result"]["status"]["print_stats"]["state"] = json!("standby");
        v["result"]["status"]["idle_timeout"]["state"] = json!("Printing");
        assert!(!parse(&v, false).unwrap().can_home);
    }
    #[test]
    fn octoprint_requires_completion_and_a_stopped_job() {
        let mut job = json!({"state":"Printing","job":{"file":{"name":"case.gcode"}},"progress":{"completion":100,"printTimeLeft":0}});
        assert_eq!(parse(&job, true).unwrap().phase, Phase::Printing);
        job["state"] = json!("Operational");
        let done = parse(&job, true).unwrap();
        assert_eq!((done.phase, done.detail.as_str()), (Phase::Finished, "case.gcode"));
        job["progress"]["completion"] = json!(99.99);
        assert_eq!(parse(&job, true).unwrap().phase, Phase::Idle);
        job["progress"] = Value::Null;
        assert_eq!(parse(&job, true).unwrap().phase, Phase::Idle);
    }
    #[test]
    fn octoprint_percent_and_missing_progress() {
        let v = json!({"state":"Paused","progress":{"completion":64.0}});
        assert_eq!(parse(&v, true).unwrap().progress, Some(0.64));
        assert_eq!(parse(&json!({"state":"Printing"}), true).unwrap().progress, None);
    }
    #[test]
    fn protocol_credentials_are_bound_to_the_device() {
        let printer = |protocol, user: &str| Printer { name: "Test".into(), protocol, url: "printer.local".into(), user: user.into(), ..Default::default() };
        let mut p = configure(printer(Protocol::Bambu, "01S123"), "12345678").unwrap();
        assert_eq!(secret(&p).unwrap(), "12345678");
        p.user.push('4');
        assert_eq!(secret(&p), Err(Phase::Denied));
        assert!(configure(printer(Protocol::Bambu, ""), "12345678").is_none());
        assert!(configure(printer(Protocol::Repetier, "../other"), "").is_none());
        assert!(configure(printer(Protocol::Creality, "maker"), "").is_none());
        for protocol in [Protocol::Prusalink, Protocol::Bambu, Protocol::Creality, Protocol::Duet, Protocol::Repetier] {
            assert_eq!(home(&printer(protocol, "")), Err(Phase::Invalid));
        }
    }

    #[test]
    fn prusalink_poll_uses_the_local_api_and_never_follows_redirects() {
        use std::io::{BufRead, BufReader, Write};
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let p = configure(Printer { name: "Test".into(), protocol: Protocol::Prusalink, url: server.local_addr().unwrap().to_string(), ..Default::default() }, "test-key").unwrap();
        let worker = std::thread::spawn(move || {
            for response in [
                "200 OK\r\nContent-Type: application/json\r\n\r\n{\"printer\":{\"state\":\"PRINTING\",\"temp_nozzle\":220,\"temp_bed\":60},\"job\":{\"progress\":42,\"time_remaining\":99}}",
                "401 Unauthorized\r\n\r\n",
                "302 Found\r\nLocation: /other\r\n\r\n",
            ] {
                let (mut stream, _) = server.accept().unwrap();
                let mut lines = BufReader::new(&stream).lines().map(Result::unwrap);
                assert!(lines.next().unwrap().starts_with("GET /api/v1/status "));
                assert!(lines.take_while(|l| !l.is_empty()).any(|l| l.eq_ignore_ascii_case("x-api-key: test-key")));
                write!(stream, "HTTP/1.1 {response}").unwrap();
            }
        });
        let d = Device::new(p);
        let r = d.status();
        assert_eq!((r.phase, r.progress, r.remaining, r.heat[0].actual, r.heat[1].actual), (Phase::Printing, Some(0.42), Some(99), Some(220.), Some(60.)));
        assert_eq!(d.status().phase, Phase::Denied);
        assert_eq!(d.status().phase, Phase::Invalid);
        worker.join().unwrap();
    }

    #[test]
    fn camera_stays_on_printer_and_reads_one_frame() {
        let p = Printer { url: "http://test.local:7125".into(), ..Default::default() };
        assert_eq!(camera_url(&p, "/webcam/?action=snapshot").unwrap(), "http://test.local/webcam/?action=snapshot");
        assert!(camera_url(&p, "http://other.local/cam").is_none());
        assert!(address("http://user:pass@printer").is_none());
        assert!(address("file:///C:/test").is_none());
        assert_eq!(jpeg(b"data\r\n\xff\xd8xyz\xff\xd9next"), Some(b"\xff\xd8xyz\xff\xd9".as_slice()));
    }
}
