// SPDX-License-Identifier: AGPL-3.0-or-later
//! Bambu Lab w trybie LAN (X1, P1, A1, H2D…).
//!
//! - status i polecenia: MQTT przez TLS (port 8883, użytkownik `bblp`, hasło = kod
//!   dostępu z ekranu drukarki), tematy `device/<numer seryjny>/report` i `…/request`;
//!   P1/A1 wysyłają tylko zmiany, więc raporty są scalane w jeden stan,
//! - pliki: FTPS z niejawnym TLS (port 990), katalog główny karty SD,
//! - druk: G-code pakowany w 3MF (`Metadata/plate_1.gcode`) i polecenie `project_file`.
//!
//! Drukarka ma certyfikat podpisany przez Bambu, bez nazwy hosta zgodnej z adresem –
//! połączenie jest szyfrowane, ale certyfikat nie jest sprawdzany (jak w Bambu Studio
//! w trybie LAN). Nowsze firmware wymagają włączonego trybu deweloperskiego w LAN.

use crate::{Command, Error, Info, Result, Sensor, State, Status, Temp};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::{Notify, mpsc};
use tokio_rustls::TlsConnector;
use tokio_rustls::rustls::{self, pki_types};

pub const MQTT_PORT: u16 = 8883;
pub const FTP_PORT: u16 = 990;
const USER: &str = "bblp";

// ---------- TLS ----------

#[derive(Debug)]
struct AcceptAny(Arc<rustls::crypto::CryptoProvider>);

impl rustls::client::danger::ServerCertVerifier for AcceptAny {
    fn verify_server_cert(
        &self,
        _end_entity: &pki_types::CertificateDer<'_>,
        _intermediates: &[pki_types::CertificateDer<'_>],
        _server_name: &pki_types::ServerName<'_>,
        _ocsp: &[u8],
        _now: pki_types::UnixTime,
    ) -> std::result::Result<rustls::client::danger::ServerCertVerified, rustls::Error> {
        Ok(rustls::client::danger::ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &pki_types::CertificateDer<'_>,
        dss: &rustls::DigitallySignedStruct,
    ) -> std::result::Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls12_signature(message, cert, dss, &self.0.signature_verification_algorithms)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &pki_types::CertificateDer<'_>,
        dss: &rustls::DigitallySignedStruct,
    ) -> std::result::Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(message, cert, dss, &self.0.signature_verification_algorithms)
    }

    fn supported_verify_schemes(&self) -> Vec<rustls::SignatureScheme> {
        self.0.signature_verification_algorithms.supported_schemes()
    }
}

/// Wspólna konfiguracja TLS – ta sama dla kanału sterującego i danych FTP, żeby
/// kanał danych wznawiał sesję TLS (vsftpd na drukarce tego wymaga).
fn tls() -> TlsConnector {
    static CFG: OnceLock<Arc<rustls::ClientConfig>> = OnceLock::new();
    let cfg = CFG.get_or_init(|| {
        #[allow(deprecated)] // ring bez algorytmów post-kwantowych – drukarki ich nie znają
        let provider = Arc::new(rustls::crypto::ring::default_provider());
        let cfg = rustls::ClientConfig::builder_with_provider(provider.clone())
            .with_safe_default_protocol_versions()
            .expect("wersje TLS")
            .dangerous()
            .with_custom_certificate_verifier(Arc::new(AcceptAny(provider)))
            .with_no_client_auth();
        Arc::new(cfg)
    });
    TlsConnector::from(cfg.clone())
}

/// Adres i port z wpisu użytkownika (`192.168.1.20`, `192.168.1.20:8883`).
pub(crate) fn split_host(host: &str, default_port: u16) -> (String, u16) {
    let h = host.trim().trim_start_matches("mqtts://").trim_end_matches('/');
    match h.rsplit_once(':') {
        Some((a, p)) if !a.contains(':') => (a.to_string(), p.parse().unwrap_or(default_port)),
        _ => (h.to_string(), default_port),
    }
}

pub(crate) async fn connect_tls(host: &str, port: u16) -> Result<tokio_rustls::client::TlsStream<TcpStream>> {
    let addr = format!("{host}:{port}");
    let err = |e: String| Error::Connect(addr.clone(), e);
    let tcp = tokio::time::timeout(Duration::from_secs(5), TcpStream::connect(&addr)).await.map_err(|_| err(i18n::tr!("timed out")))?.map_err(|e| err(e.to_string()))?;
    let name = pki_types::ServerName::try_from(host.to_string()).map_err(|e| err(e.to_string()))?;
    tokio::time::timeout(Duration::from_secs(10), tls().connect(name, tcp)).await.map_err(|_| err(i18n::tr!("TLS handshake timed out")))?.map_err(|e| err(format!("TLS: {e}")))
}

// ---------- MQTT 3.1.1 (tylko to, czego potrzeba: QoS 0) ----------

fn put_len(out: &mut Vec<u8>, mut n: usize) {
    loop {
        let mut b = (n % 128) as u8;
        n /= 128;
        if n > 0 {
            b |= 0x80;
        }
        out.push(b);
        if n == 0 {
            break;
        }
    }
}

fn put_str(out: &mut Vec<u8>, s: &[u8]) {
    out.extend_from_slice(&(s.len() as u16).to_be_bytes());
    out.extend_from_slice(s);
}

fn packet(kind: u8, body: &[u8]) -> Vec<u8> {
    let mut out = vec![kind];
    put_len(&mut out, body.len());
    out.extend_from_slice(body);
    out
}

pub(crate) fn mqtt_connect(client_id: &str, user: &str, password: &str) -> Vec<u8> {
    let mut b = Vec::new();
    put_str(&mut b, b"MQTT");
    b.push(4); // 3.1.1
    b.push(0xC2); // użytkownik, hasło, czysta sesja
    b.extend_from_slice(&60u16.to_be_bytes());
    put_str(&mut b, client_id.as_bytes());
    put_str(&mut b, user.as_bytes());
    put_str(&mut b, password.as_bytes());
    packet(0x10, &b)
}

pub(crate) fn mqtt_subscribe(id: u16, topic: &str) -> Vec<u8> {
    let mut b = id.to_be_bytes().to_vec();
    put_str(&mut b, topic.as_bytes());
    b.push(0);
    packet(0x82, &b)
}

pub(crate) fn mqtt_publish(topic: &str, payload: &[u8]) -> Vec<u8> {
    let mut b = Vec::new();
    put_str(&mut b, topic.as_bytes());
    b.extend_from_slice(payload);
    packet(0x30, &b)
}

/// Jeden pakiet: (bajt nagłówka, treść).
pub(crate) async fn mqtt_read<R: AsyncRead + Unpin>(r: &mut R) -> std::io::Result<(u8, Vec<u8>)> {
    let head = r.read_u8().await?;
    let mut len = 0usize;
    let mut mult = 1usize;
    for _ in 0..4 {
        let b = r.read_u8().await?;
        len += (b & 0x7F) as usize * mult;
        mult *= 128;
        if b & 0x80 == 0 {
            break;
        }
    }
    if len > 16 << 20 {
        return Err(std::io::Error::other(i18n::tr!("MQTT packet too large")));
    }
    let mut body = vec![0; len];
    r.read_exact(&mut body).await?;
    Ok((head, body))
}

/// Temat i treść pakietu PUBLISH.
pub(crate) fn mqtt_parse_publish(head: u8, body: &[u8]) -> Option<(String, &[u8])> {
    let n = u16::from_be_bytes([*body.first()?, *body.get(1)?]) as usize;
    let topic = std::str::from_utf8(body.get(2..2 + n)?).ok()?.to_string();
    let mut rest = 2 + n;
    if (head >> 1) & 3 > 0 {
        rest += 2; // identyfikator pakietu (QoS 1/2)
    }
    Some((topic, body.get(rest..)?))
}

/// Scala raport z dotychczasowym stanem (obiekty rekurencyjnie, reszta zastępowana).
pub(crate) fn merge(into: &mut Value, from: Value) {
    match (into, from) {
        (Value::Object(a), Value::Object(b)) => {
            for (k, v) in b {
                match a.get_mut(&k) {
                    Some(old) if old.is_object() && v.is_object() => merge(old, v),
                    _ => {
                        a.insert(k, v);
                    }
                }
            }
        }
        (slot, v) => *slot = v,
    }
}

// ---------- sesja MQTT ----------

#[derive(Default)]
struct Shared {
    report: Value,
    /// Czas ostatniego raportu `print`.
    updated: Option<Instant>,
    error: Option<String>,
    unauthorized: bool,
    seq: u64,
}

/// Stałe połączenie MQTT z drukarką (odnawiane po zerwaniu), zamykane razem z [`crate::Printer`].
pub(crate) struct Session {
    shared: Arc<Mutex<Shared>>,
    out: mpsc::UnboundedSender<Vec<u8>>,
    changed: Arc<Notify>,
    task: tokio::task::JoinHandle<()>,
    serial: String,
}

impl Drop for Session {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl Session {
    pub(crate) fn start(host: &str, serial: &str, code: &str) -> Session {
        let shared = Arc::new(Mutex::new(Shared::default()));
        let changed = Arc::new(Notify::new());
        let (out, rx) = mpsc::unbounded_channel();
        let (h, port) = split_host(host, MQTT_PORT);
        let task = tokio::spawn(run(h, port, serial.to_string(), code.to_string(), shared.clone(), changed.clone(), rx));
        Session { shared, out, changed, task, serial: serial.to_string() }
    }

    fn publish(&self, mut msg: Value) -> Result<()> {
        let seq = {
            let mut s = self.shared.lock().unwrap();
            s.seq += 1;
            s.seq
        };
        if let Some(inner) = msg.as_object_mut().and_then(|o| o.values_mut().next()).and_then(Value::as_object_mut) {
            inner.insert("sequence_id".into(), json!(seq.to_string()));
        }
        let topic = format!("device/{}/request", self.serial);
        self.out.send(mqtt_publish(&topic, msg.to_string().as_bytes())).map_err(|_| Error::Protocol(i18n::tr!("MQTT connection closed")))
    }

    /// Stan drukarki; przy pierwszym wywołaniu czeka na pełny raport (do `wait`).
    pub(crate) async fn report(&self, wait: Duration) -> Result<Value> {
        let deadline = tokio::time::Instant::now() + wait;
        loop {
            let notified = self.changed.notified();
            {
                let s = self.shared.lock().unwrap();
                if s.unauthorized {
                    return Err(Error::Unauthorized);
                }
                if s.updated.is_some() {
                    return Ok(s.report.clone());
                }
            }
            if tokio::time::timeout_at(deadline, notified).await.is_err() {
                let s = self.shared.lock().unwrap();
                return Err(match &s.error {
                    Some(e) => Error::Connect(format!("MQTT {}", self.serial), e.clone()),
                    None => Error::Protocol(i18n::tr!("the printer did not send its status – check the serial number and LAN mode")),
                });
            }
        }
    }
}

async fn run(host: String, port: u16, serial: String, code: String, shared: Arc<Mutex<Shared>>, changed: Arc<Notify>, mut rx: mpsc::UnboundedReceiver<Vec<u8>>) {
    let mut backoff = 2u64;
    loop {
        let r = connection(&host, port, &serial, &code, &shared, &changed, &mut rx).await;
        let unauthorized = matches!(r, Err(Error::Unauthorized));
        {
            let mut s = shared.lock().unwrap();
            s.report = Value::Null;
            s.updated = None;
            s.unauthorized = unauthorized;
            s.error = r.err().map(|e| e.to_string());
        }
        changed.notify_waiters();
        tokio::time::sleep(Duration::from_secs(if unauthorized { 30 } else { backoff })).await;
        backoff = (backoff * 2).min(30);
    }
}

async fn connection(host: &str, port: u16, serial: &str, code: &str, shared: &Arc<Mutex<Shared>>, changed: &Arc<Notify>, rx: &mut mpsc::UnboundedReceiver<Vec<u8>>) -> Result<()> {
    let stream = connect_tls(host, port).await?;
    let (mut rd, mut wr) = tokio::io::split(stream);
    let io = |e: std::io::Error| Error::Connect(format!("{host}:{port}"), e.to_string());
    let client_id = format!("slicer-{:08x}", rand::random::<u32>());
    wr.write_all(&mqtt_connect(&client_id, USER, code)).await.map_err(io)?;
    let (head, body) = tokio::time::timeout(Duration::from_secs(10), mqtt_read(&mut rd)).await.map_err(|_| Error::Protocol(i18n::tr!("no MQTT response")))?.map_err(io)?;
    if head >> 4 != 2 || body.len() < 2 {
        return Err(Error::Protocol(i18n::tr!("unexpected MQTT response")));
    }
    match body[1] {
        0 => {}
        4 | 5 => return Err(Error::Unauthorized),
        c => return Err(Error::Protocol(i18n::tr!("MQTT rejected the connection (code {code})", code = c))),
    }
    wr.write_all(&mqtt_subscribe(1, &format!("device/{serial}/report"))).await.map_err(io)?;
    let req = format!("device/{serial}/request");
    for msg in [json!({"pushing": {"sequence_id": "0", "command": "pushall", "version": 1, "push_target": 1}}), json!({"info": {"sequence_id": "0", "command": "get_version"}})] {
        wr.write_all(&mqtt_publish(&req, msg.to_string().as_bytes())).await.map_err(io)?;
    }
    {
        let mut s = shared.lock().unwrap();
        s.error = None;
        s.unauthorized = false;
    }

    // Czytanie w osobnym zadaniu (odczyt pakietu nie może być przerwany w połowie).
    let (in_tx, mut in_rx) = mpsc::unbounded_channel();
    let reader = tokio::spawn(async move {
        loop {
            let r = mqtt_read(&mut rd).await;
            let end = r.is_err();
            if in_tx.send(r).is_err() || end {
                break;
            }
        }
    });
    struct Abort(tokio::task::JoinHandle<()>);
    impl Drop for Abort {
        fn drop(&mut self) {
            self.0.abort();
        }
    }
    let _reader = Abort(reader);

    let mut ping = tokio::time::interval(Duration::from_secs(30));
    ping.tick().await;
    let mut last_rx = Instant::now();
    loop {
        tokio::select! {
            r = in_rx.recv() => {
                let (head, body) = r.ok_or_else(|| Error::Protocol(i18n::tr!("connection closed")))?.map_err(io)?;
                last_rx = Instant::now();
                if head >> 4 == 3
                    && let Some((_, payload)) = mqtt_parse_publish(head, &body)
                    && let Ok(v) = serde_json::from_slice::<Value>(payload)
                {
                    let mut s = shared.lock().unwrap();
                    if v.get("print").is_some() {
                        s.updated = Some(Instant::now());
                    }
                    merge(&mut s.report, v);
                    drop(s);
                    changed.notify_waiters();
                }
            }
            msg = rx.recv() => {
                let Some(msg) = msg else { return Ok(()) };
                wr.write_all(&msg).await.map_err(io)?;
            }
            _ = ping.tick() => {
                if last_rx.elapsed() > Duration::from_secs(95) {
                    return Err(Error::Protocol(i18n::tr!("the printer stopped responding")));
                }
                wr.write_all(&[0xC0, 0]).await.map_err(io)?;
            }
        }
    }
}

// ---------- stan ----------

fn f(v: &Value) -> Option<f64> {
    v.as_f64().or_else(|| v.as_str().and_then(|s| s.trim().parse().ok()))
}

/// Stan z raportu `print`.
pub(crate) fn parse_status(report: &Value) -> Status {
    let p = &report["print"];
    let gstate = p["gcode_state"].as_str().unwrap_or("");
    let error = p["print_error"].as_u64().filter(|&e| e != 0);
    let state = match gstate {
        "RUNNING" => State::Printing,
        "PAUSE" => State::Paused,
        "FINISH" => State::Finished,
        // Anulowanie przez użytkownika też kończy się stanem FAILED (kod 0x0300400C).
        "FAILED" if error == Some(0x0300_400C) => State::Cancelled,
        "FAILED" => State::Error,
        "PREPARE" | "SLICING" | "INIT" => State::Busy,
        "IDLE" if error.is_none() => State::Idle,
        _ if error.is_some() => State::Error,
        _ => State::Busy,
    };
    let temp = |a: &str, t: &str| Some(Temp { actual: f(&p[a])?, target: f(&p[t]).unwrap_or(0.0) });
    let active = matches!(state, State::Printing | State::Paused | State::Busy);
    let mut message = error.filter(|_| state != State::Cancelled).map(|e| i18n::tr!("printer error {code}", code = format!("0x{e:08X}")));
    if let Some(hms) = p["hms"].as_array().filter(|h| !h.is_empty()) {
        let codes: Vec<String> = hms.iter().filter_map(|h| Some(format!("{:08X}_{:08X}", h["attr"].as_u64()?, h["code"].as_u64()?))).collect();
        let hms = i18n::tr!("HMS messages: {codes}", codes = codes.join(", "));
        message = Some(match message {
            Some(m) => format!("{m}; {hms}"),
            None => hms,
        });
    }
    let mut sensors = Vec::new();
    if let Some(c) = f(&p["chamber_temper"]).filter(|&c| c > 0.0) {
        sensors.push(Sensor { name: i18n::tr!("chamber"), actual: c, target: None });
    }
    let file = p["subtask_name"].as_str().or(p["gcode_file"].as_str()).filter(|s| !s.is_empty()).map(str::to_string);
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0);
    let elapsed = f(&p["gcode_start_time"]).filter(|&t| active && t > 1e9 && t < now).map(|t| now - t);
    Status {
        state,
        message,
        file: file.filter(|_| state != State::Idle),
        progress: f(&p["mc_percent"]).filter(|_| state != State::Idle).map(|v| v / 100.0),
        elapsed_s: elapsed,
        remaining_s: f(&p["mc_remaining_time"]).filter(|_| active).map(|m| m * 60.0),
        nozzle: temp("nozzle_temper", "nozzle_target_temper"),
        bed: temp("bed_temper", "bed_target_temper"),
        layer: p["layer_num"].as_u64().filter(|_| active).map(|v| v as u32),
        total_layers: p["total_layer_num"].as_u64().filter(|&v| active && v > 0).map(|v| v as u32),
        fan: f(&p["cooling_fan_speed"]).map(|v| (v / 15.0).clamp(0.0, 1.0)),
        // Poziomy prędkości: cichy, standardowy, sportowy, szalony.
        speed_factor: p["spd_lvl"].as_u64().and_then(|l| match l {
            1 => Some(0.5),
            2 => Some(1.0),
            3 => Some(1.24),
            4 => Some(1.66),
            _ => None,
        }),
        flow_factor: None,
        position: None,
        homed: None,
        sensors,
    }
}

/// Kolor Bambu `RRGGBBAA` → `#RRGGBB`.
pub(crate) fn hex_color(s: &str) -> Option<String> {
    // `get` zamiast `[..6]`: znak wielobajtowy na granicy 6. bajtu nie może wywołać paniki.
    let h = s.trim().trim_start_matches('#').get(..6)?;
    h.bytes().all(|b| b.is_ascii_hexdigit()).then(|| format!("#{}", h.to_ascii_uppercase()))
}

/// Szpule z raportu: sloty AMS (`print.ams.ams[].tray[]`) i uchwyt zewnętrzny (`vt_tray`).
pub(crate) fn parse_filaments(report: &Value) -> Vec<crate::FilamentSlot> {
    let p = &report["print"];
    let now: Option<u32> = p["ams"]["tray_now"].as_str().and_then(|s| s.parse().ok());
    let slot = |unit: String, n: u32, t: &Value, active: bool| crate::FilamentSlot {
        unit,
        slot: n,
        material: t["tray_type"].as_str().filter(|s| !s.is_empty()).map(str::to_string),
        color: t["tray_color"].as_str().and_then(hex_color),
        name: t["tray_sub_brands"].as_str().filter(|s| !s.is_empty()).map(str::to_string),
        remaining: t["remain"].as_f64().filter(|&r| r >= 0.0).map(|r| r / 100.0),
        remaining_g: None,
        active,
    };
    let mut out = Vec::new();
    for unit in p["ams"]["ams"].as_array().into_iter().flatten() {
        let u: u32 = unit["id"].as_str().and_then(|s| s.parse().ok()).or(unit["id"].as_u64().map(|v| v as u32)).unwrap_or(0);
        for tray in unit["tray"].as_array().into_iter().flatten() {
            let t: u32 = tray["id"].as_str().and_then(|s| s.parse().ok()).unwrap_or(0);
            out.push(slot(format!("AMS {}", u + 1), t + 1, tray, now == Some(u * 4 + t)));
        }
    }
    if p["vt_tray"].is_object() {
        out.push(slot("external".into(), 1, &p["vt_tray"], now == Some(254)));
    }
    out
}

pub async fn filaments(p: &crate::Printer) -> Result<Vec<crate::FilamentSlot>> {
    Ok(parse_filaments(&session(p)?.report(Duration::from_secs(10)).await?))
}

// ---------- operacje ----------

fn session(p: &crate::Printer) -> Result<Arc<Session>> {
    let serial =
        p.conn.user.as_deref().map(str::trim).filter(|s| !s.is_empty()).ok_or_else(|| Error::Protocol(i18n::tr!("enter the printer serial number (Settings → Device on the printer screen)")))?;
    let code = p.conn.secret.as_deref().filter(|s| !s.is_empty()).ok_or_else(|| Error::Protocol(i18n::tr!("enter the LAN access code (Settings → WLAN / Network on the printer screen)")))?;
    let mut slot = p.bambu.lock().unwrap();
    if let Some(s) = slot.as_ref() {
        return Ok(s.clone());
    }
    let s = Arc::new(Session::start(&p.conn.host, serial, code));
    *slot = Some(s.clone());
    Ok(s)
}

pub async fn info(p: &crate::Printer) -> Result<Info> {
    let s = session(p)?;
    let r = s.report(Duration::from_secs(10)).await?;
    // Wersja przychodzi osobno (get_version) – chwila na odpowiedź.
    let mut r = r;
    if r["info"]["module"].is_null() {
        let _ = tokio::time::timeout(Duration::from_secs(2), async {
            loop {
                s.changed.notified().await;
                if !s.shared.lock().unwrap().report["info"]["module"].is_null() {
                    break;
                }
            }
        })
        .await;
        r = s.shared.lock().unwrap().report.clone();
    }
    let modules = r["info"]["module"].as_array().cloned().unwrap_or_default();
    let ota = modules.iter().find(|m| m["name"] == "ota");
    let mut d = i18n::tr!("Bambu Lab (LAN), serial {serial}", serial = s.serial);
    if let Some(v) = ota.and_then(|m| m["sw_ver"].as_str()) {
        d.push_str(&format!(", firmware {v}"));
    }
    if let Some(ams) = r["print"]["ams"]["ams"].as_array().filter(|a| !a.is_empty()) {
        d.push_str(&format!(", AMS: {}", ams.len()));
    }
    Ok(Info { description: d, console: true })
}

pub async fn status(p: &crate::Printer) -> Result<Status> {
    let r = session(p)?.report(Duration::from_secs(10)).await?;
    Ok(parse_status(&r))
}

pub async fn command(p: &crate::Printer, cmd: Command) -> Result<()> {
    let name = match cmd {
        Command::Pause => "pause",
        Command::Resume => "resume",
        Command::Cancel => "stop",
        Command::EmergencyStop | Command::FirmwareRestart => return Err(Error::Unsupported("Bambu Lab")),
    };
    let s = session(p)?;
    s.report(Duration::from_secs(10)).await?;
    s.publish(json!({"print": {"command": name, "param": ""}}))
}

pub async fn gcode(p: &crate::Printer, script: &str) -> Result<()> {
    let s = session(p)?;
    s.report(Duration::from_secs(10)).await?;
    let mut text = script.trim().replace("\r\n", "\n");
    text.push('\n');
    s.publish(json!({"print": {"command": "gcode_line", "param": text}}))
}

/// Najprostsza paczka 3MF, którą drukarka Bambu potrafi uruchomić (`Metadata/plate_1.gcode`
/// i jego MD5) – dla G-code bez metadanych z cięcia (np. z kolejki farmy). Pełną paczkę
/// z miniaturą i `slice_info.config` tworzy `gcode::package::bambu`.
pub fn gcode_3mf(gcode: &[u8]) -> Result<Vec<u8>> {
    use md5::{Digest, Md5};
    use std::io::Write;
    let md5: String = Md5::digest(gcode).iter().map(|b| format!("{b:02X}")).collect();
    let mut buf = std::io::Cursor::new(Vec::new());
    {
        let mut z = zip::ZipWriter::new(&mut buf);
        let opt = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        let files: [(&str, &[u8]); 5] = [
            (
                "[Content_Types].xml",
                br#"<?xml version="1.0" encoding="UTF-8"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="model" ContentType="application/vnd.ms-package.3dmanufacturing-3dmodel+xml"/><Default Extension="gcode" ContentType="text/x.gcode"/></Types>"#,
            ),
            (
                "_rels/.rels",
                br#"<?xml version="1.0" encoding="UTF-8"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Target="/3D/3dmodel.model" Id="rel-1" Type="http://schemas.microsoft.com/3dmanufacturing/2013/01/3dmodel"/></Relationships>"#,
            ),
            (
                "3D/3dmodel.model",
                br#"<?xml version="1.0" encoding="UTF-8"?>
<model unit="millimeter" xml:lang="en-US" xmlns="http://schemas.microsoft.com/3dmanufacturing/core/2015/02"><resources/><build/></model>"#,
            ),
            ("Metadata/plate_1.gcode", gcode),
            ("Metadata/plate_1.gcode.md5", md5.as_bytes()),
        ];
        let zip_err = |e: String| Error::Protocol(format!("ZIP: {e}"));
        for (name, data) in files {
            z.start_file(name, opt).map_err(|e| zip_err(e.to_string()))?;
            z.write_all(data).map_err(|e| zip_err(e.to_string()))?;
        }
        z.finish().map_err(|e| zip_err(e.to_string()))?;
    }
    Ok(buf.into_inner())
}

/// Liczba filamentów G-code (najwyższe polecenie `T<n>` + 1; 1 bez zmian narzędzia).
pub(crate) fn tools_used(gcode: &[u8]) -> usize {
    let mut max = 0usize;
    for line in gcode.split(|&b| b == b'\n') {
        let l = line.split(|&b| b == b';').next().unwrap_or(&[]);
        let l = l.trim_ascii();
        if let Some(rest) = l.strip_prefix(b"T")
            && !rest.is_empty()
            && rest.iter().all(u8::is_ascii_digit)
            && let Some(n) = std::str::from_utf8(rest).ok().and_then(|s| s.parse::<usize>().ok())
        {
            max = max.max(n);
        }
    }
    max + 1
}

/// Filament zadania: numer (od 1), rodzaj i kolor z `slice_info.config` paczki.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct JobFilament {
    pub id: usize,
    pub kind: String,
    pub color: String,
}

/// Czy dane to archiwum ZIP (paczka `.gcode.3mf`), a nie tekst G-code.
pub fn is_package(data: &[u8]) -> bool {
    data.starts_with(b"PK\x03\x04")
}

fn xml_attr(tag: &str, name: &str) -> Option<String> {
    let pat = format!(" {name}=\"");
    let start = tag.find(&pat)? + pat.len();
    let end = tag[start..].find('"')? + start;
    Some(tag[start..end].replace("&quot;", "\"").replace("&lt;", "<").replace("&gt;", ">").replace("&amp;", "&"))
}

/// Filamenty płyty z `Metadata/slice_info.config` paczki (`<filament id type color …/>`).
pub fn package_filaments(pkg: &[u8]) -> Option<Vec<JobFilament>> {
    use std::io::Read;
    let mut z = zip::ZipArchive::new(std::io::Cursor::new(pkg)).ok()?;
    let mut info = String::new();
    z.by_name("Metadata/slice_info.config").ok()?.read_to_string(&mut info).ok()?;
    let v: Vec<JobFilament> = info
        .split("<filament ")
        .skip(1)
        .filter_map(|rest| {
            let tag = format!(" {}", rest.split('>').next()?);
            Some(JobFilament {
                id: xml_attr(&tag, "id")?.parse().ok()?,
                kind: xml_attr(&tag, "type").unwrap_or_default(),
                color: xml_attr(&tag, "color").and_then(|c| hex_color(&c)).unwrap_or_default(),
            })
        })
        .collect();
    (!v.is_empty()).then_some(v)
}

/// G-code płyty 1 z paczki `.gcode.3mf`.
fn package_gcode(pkg: &[u8]) -> Option<Vec<u8>> {
    use std::io::Read;
    let mut z = zip::ZipArchive::new(std::io::Cursor::new(pkg)).ok()?;
    let mut g = Vec::new();
    z.by_name("Metadata/plate_1.gcode").ok()?.read_to_end(&mut g).ok()?;
    Some(g)
}

/// Filamenty paczki: z `slice_info.config`, a gdy go brak albo nie da się odczytać –
/// numery narzędzi `T<n>` z G-code płyty (bez rodzaju i koloru), żeby zadanie z kilkoma
/// filamentami nie trafiło po cichu na drukarkę bez AMS.
fn job_filaments(pkg: &[u8]) -> Vec<JobFilament> {
    package_filaments(pkg).unwrap_or_else(|| {
        let tools = package_gcode(pkg).map(|g| tools_used(&g)).unwrap_or(1);
        (1..=tools).map(|id| JobFilament { id, ..Default::default() }).collect()
    })
}

/// Szpula drukarki do mapowania: globalny numer slotu AMS (`ams * 4 + tray`), rodzaj, kolor.
struct Tray {
    id: i64,
    kind: String,
    color: Option<[u8; 3]>,
}

fn rgb(c: &str) -> Option<[u8; 3]> {
    let h = c.trim().trim_start_matches('#');
    let p = |i: usize| h.get(i..i + 2).and_then(|x| u8::from_str_radix(x, 16).ok());
    Some([p(0)?, p(2)?, p(4)?])
}

fn trays(report: &Value) -> (Vec<Tray>, Option<Tray>) {
    let p = &report["print"];
    let tray = |id: i64, t: &Value| -> Option<Tray> {
        let kind = t["tray_type"].as_str().filter(|s| !s.is_empty())?.to_string();
        Some(Tray { id, kind, color: t["tray_color"].as_str().and_then(rgb) })
    };
    let mut ams = Vec::new();
    for unit in p["ams"]["ams"].as_array().into_iter().flatten() {
        let u: i64 = unit["id"].as_str().and_then(|s| s.parse().ok()).or(unit["id"].as_i64()).unwrap_or(0);
        for t in unit["tray"].as_array().into_iter().flatten() {
            let n: i64 = t["id"].as_str().and_then(|s| s.parse().ok()).or(t["id"].as_i64()).unwrap_or(0);
            ams.extend(tray(u * 4 + n, t));
        }
    }
    let external = p["vt_tray"].is_object().then(|| tray(254, &p["vt_tray"])).flatten();
    (ams, external)
}

/// Odległość kolorów (0 = ten sam); brak koloru – duża, ale skończona.
fn color_distance(a: Option<[u8; 3]>, b: Option<[u8; 3]>) -> u32 {
    match (a, b) {
        (Some(a), Some(b)) => a.iter().zip(&b).map(|(x, y)| (*x as i32 - *y as i32).pow(2) as u32).sum(),
        _ => 3 * 255 * 255 + 1,
    }
}

/// Mapowanie filamentów zadania na szpule drukarki – jak `ams_mapping` w Bambu Studio
/// (`SelectMachineDialog::get_ams_mapping_result`): tablica indeksowana numerem filamentu
/// (od 0), wartość = globalny numer slotu AMS, -1 dla filamentów nieużytych.
///
/// Dopasowanie: najpierw ten sam rodzaj i kolor, potem ten sam rodzaj i najbliższy kolor
/// (każdy slot raz), na końcu pozostałe filamenty na wolne sloty z załadowaną szpulą
/// (filament n → slot n, jeśli wolny). Nigdy na slot pusty albo nieistniejący – gdy
/// załadowanych szpul AMS jest za mało (albo AMS brak), błąd z wyjaśnieniem.
/// Jeden filament, który pasuje do szpuli zewnętrznej lepiej niż do AMS albo nie pasuje
/// do niczego, drukuje się bez AMS (`use_ams: false`, pusta tablica).
pub fn ams_mapping(filaments: &[JobFilament], report: &Value) -> Result<(bool, Vec<i64>)> {
    let (ams, external) = trays(report);
    let same_kind = |f: &JobFilament, t: &Tray| !f.kind.is_empty() && f.kind.eq_ignore_ascii_case(&t.kind);
    // Najlepszy slot: (dokładny kolor?, odległość koloru) – mniejsze lepsze.
    let score = |f: &JobFilament, t: &Tray| color_distance(rgb(&f.color), t.color);
    if filaments.len() <= 1 {
        let Some(f) = filaments.first() else { return Ok((false, Vec::new())) };
        let best_ams = ams.iter().filter(|t| same_kind(f, t)).min_by_key(|t| score(f, t));
        let ext = external.as_ref().filter(|t| same_kind(f, t));
        let use_ams = match (best_ams, ext) {
            (Some(a), Some(e)) => score(f, a) < score(f, e),
            (Some(_), None) => true,
            _ => false,
        };
        let Some(best) = best_ams.filter(|_| use_ams) else { return Ok((false, Vec::new())) };
        let mut map = vec![-1; f.id.max(1)];
        map[f.id.max(1) - 1] = best.id;
        return Ok((true, map));
    }
    if ams.len() < filaments.len() {
        // Szpula zewnętrzna nie wchodzi w grę: w tablicy `ams_mapping` Bambu Studio zapisuje
        // ją jako -1 (bez slotu), a mieszanie AMS i szpuli zewnętrznej w jednym zadaniu
        // obsługują tylko niektóre drukarki.
        return Err(Error::Protocol(if ams.is_empty() {
            i18n::tr!("the print uses {count} filaments, but the printer reports no AMS with loaded spools – load the filaments into the AMS or slice with a single filament", count = filaments.len())
        } else {
            i18n::tr!("the print uses {count} filaments, but the AMS has only {loaded} loaded spools – load the missing filaments", count = filaments.len(), loaded = ams.len())
        }));
    }
    let len = filaments.iter().map(|f| f.id).max().unwrap_or(0).max(1);
    let mut map = vec![-1i64; len];
    let mut taken: Vec<i64> = Vec::new();
    // Najpierw pary o najmniejszej odległości koloru (dokładne dopasowania wygrywają).
    let mut pairs: Vec<(u32, usize, i64)> = Vec::new();
    for (i, f) in filaments.iter().enumerate() {
        for t in ams.iter().filter(|t| same_kind(f, t)) {
            pairs.push((score(f, t), i, t.id));
        }
    }
    pairs.sort();
    let mut done = vec![false; filaments.len()];
    for (_, i, tray) in pairs {
        if done[i] || taken.contains(&tray) {
            continue;
        }
        done[i] = true;
        taken.push(tray);
        map[filaments[i].id.max(1) - 1] = tray;
    }
    // Bez dopasowania: filament n → slot n, jeśli ma szpulę i jest wolny, inaczej pierwszy
    // wolny slot ze szpulą (jest ich dość – sprawdzone wyżej).
    for (i, f) in filaments.iter().enumerate() {
        if done[i] {
            continue;
        }
        let want = f.id.max(1) as i64 - 1;
        let free = |id: i64| !taken.contains(&id) && ams.iter().any(|t| t.id == id);
        let tray = if free(want) { Some(want) } else { ams.iter().map(|t| t.id).find(|&id| free(id)) };
        let Some(tray) = tray else {
            return Err(Error::Protocol(i18n::tr!("no free AMS slot with a loaded spool for filament {n}", n = f.id)));
        };
        taken.push(tray);
        map[f.id.max(1) - 1] = tray;
    }
    Ok((true, map))
}

/// Polecenie MQTT `project_file` uruchamiające płytę 1 paczki `name` z karty drukarki.
/// Pola jak w Bambu Studio / OpenBambuAPI (`print.project_file`); `md5` – suma wysłanego pliku.
pub fn project_file_command(name: &str, md5: &str, use_ams: bool, mapping: &[i64]) -> Value {
    let stem = name.strip_suffix(".gcode.3mf").or_else(|| name.strip_suffix(".3mf")).unwrap_or(name);
    let mapping2: Vec<Value> = mapping.iter().map(|&t| if t < 0 { json!({"ams_id": 255, "slot_id": 255}) } else { json!({"ams_id": t / 4, "slot_id": t % 4}) }).collect();
    json!({"print": {
        "command": "project_file",
        "param": "Metadata/plate_1.gcode",
        "url": format!("file:///sdcard/{name}"),
        "file": name,
        "md5": md5,
        "subtask_name": stem,
        "project_id": "0",
        "profile_id": "0",
        "task_id": "0",
        "subtask_id": "0",
        "bed_type": "auto",
        "timelapse": false,
        // Bambu Studio i firmware używają obu pisowni.
        "bed_leveling": true,
        "bed_levelling": true,
        "flow_cali": false,
        "vibration_cali": false,
        "layer_inspect": false,
        "use_ams": use_ams,
        "ams_mapping": mapping,
        "ams_mapping2": mapping2,
    }})
}

pub async fn upload(p: &crate::Printer, filename: &str, data: Vec<u8>, start: bool, progress: Option<crate::Progress>) -> Result<()> {
    // Sama nazwa pliku – drukarka zapisuje w katalogu głównym karty.
    let base = filename.rsplit(['/', '\\']).next().unwrap_or(filename);
    let stem = [".gcode.3mf", ".3mf", ".gcode", ".bgcode"].iter().find_map(|e| base.len().checked_sub(e.len()).filter(|&n| base[n..].eq_ignore_ascii_case(e)).map(|n| &base[..n])).unwrap_or(base);
    let name = format!("{stem}.gcode.3mf");
    // Paczka gotowa (z metadanymi z cięcia) albo sam G-code do zapakowania.
    let (pkg, filaments) = if is_package(&data) {
        let f = job_filaments(&data);
        (data, f)
    } else {
        let tools = tools_used(&data);
        let f = (1..=tools).map(|id| JobFilament { id, ..Default::default() }).collect();
        (gcode_3mf(&data)?, f)
    };
    let md5 = {
        use md5::{Digest, Md5};
        Md5::digest(&pkg).iter().map(|b| format!("{b:02X}")).collect::<String>()
    };
    crate::check_filename(&name)?;
    // Mapowanie AMS przed wysłaniem: zadanie, którego drukarka nie wydrukuje (za mało szpul),
    // kończy się błędem bez kopiowania pliku na kartę.
    let start = if start {
        let s = session(p)?;
        let report = s.report(Duration::from_secs(10)).await?;
        Some((s, ams_mapping(&filaments, &report)?))
    } else {
        None
    };
    let code = p.conn.secret.clone().unwrap_or_default();
    let (host, _) = split_host(&p.conn.host, MQTT_PORT);
    ftps_store(&host, p.file_port.unwrap_or(FTP_PORT), &code, &name, &pkg, progress).await?;
    if let Some((s, (use_ams, mapping))) = start {
        s.publish(project_file_command(&name, &md5, use_ams, &mapping))?;
    }
    Ok(())
}

// ---------- FTPS ----------

struct Ftp<S> {
    s: S,
    buf: Vec<u8>,
}

impl<S: AsyncRead + AsyncWrite + Unpin> Ftp<S> {
    async fn line(&mut self) -> std::io::Result<String> {
        loop {
            if let Some(i) = self.buf.windows(2).position(|w| w == b"\r\n") {
                let l = String::from_utf8_lossy(&self.buf[..i]).into_owned();
                self.buf.drain(..i + 2);
                return Ok(l);
            }
            let mut chunk = [0u8; 1024];
            let n = self.s.read(&mut chunk).await?;
            if n == 0 {
                return Err(std::io::ErrorKind::UnexpectedEof.into());
            }
            self.buf.extend_from_slice(&chunk[..n]);
        }
    }

    /// Odpowiedź (także wieloliniowa `123-…` … `123 …`).
    async fn reply(&mut self) -> std::io::Result<(u16, String)> {
        let first = self.line().await?;
        let code: u16 = first.get(..3).and_then(|c| c.parse().ok()).ok_or_else(|| std::io::Error::other(first.clone()))?;
        let mut text = first[3..].trim_start_matches(['-', ' ']).to_string();
        if first.as_bytes().get(3) == Some(&b'-') {
            loop {
                let l = self.line().await?;
                if l.starts_with(&format!("{code} ")) {
                    text = l[4..].to_string();
                    break;
                }
            }
        }
        Ok((code, text))
    }

    async fn cmd(&mut self, c: &str) -> std::io::Result<(u16, String)> {
        self.s.write_all(format!("{c}\r\n").as_bytes()).await?;
        self.reply().await
    }
}

fn pasv_port(text: &str) -> Option<u16> {
    let inner = text.split('(').nth(1)?.split(')').next()?;
    let n: Vec<u16> = inner.split(',').filter_map(|x| x.trim().parse().ok()).collect();
    (n.len() == 6).then(|| n[4] * 256 + n[5])
}

/// Zapis pliku przez FTPS z niejawnym TLS.
pub(crate) async fn ftps_store(host: &str, port: u16, code: &str, name: &str, data: &[u8], progress: Option<crate::Progress>) -> Result<()> {
    crate::check_filename(name)?;
    let addr = format!("{host}:{port}");
    let io = |e: std::io::Error| Error::Connect(format!("FTPS {addr}"), e.to_string());
    let bad = |what: &str, (c, t): (u16, String)| Error::Protocol(format!("FTPS {what}: {c} {t}"));
    let mut ftp = Ftp { s: connect_tls(host, port).await?, buf: Vec::new() };
    let r = ftp.reply().await.map_err(io)?;
    if r.0 != 220 {
        return Err(bad(&i18n::tr!("greeting"), r));
    }
    let r = ftp.cmd(&format!("USER {USER}")).await.map_err(io)?;
    if r.0 == 331 {
        let r = ftp.cmd(&format!("PASS {code}")).await.map_err(io)?;
        if r.0 == 530 {
            return Err(Error::Unauthorized);
        }
        if r.0 != 230 {
            return Err(bad(&i18n::tr!("login"), r));
        }
    } else if r.0 != 230 {
        return Err(bad(&i18n::tr!("login"), r));
    }
    for c in ["PBSZ 0", "PROT P", "TYPE I"] {
        let r = ftp.cmd(c).await.map_err(io)?;
        if r.0 >= 300 {
            return Err(bad(c, r));
        }
    }
    let r = ftp.cmd("PASV").await.map_err(io)?;
    let dport = pasv_port(&r.1).filter(|_| r.0 == 227).ok_or_else(|| bad("PASV", r.clone()))?;
    // Adres z odpowiedzi PASV bywa wewnętrzny – łączymy się z tym samym hostem.
    let tcp = TcpStream::connect(format!("{host}:{dport}")).await.map_err(io)?;
    let r = ftp.cmd(&format!("STOR {name}")).await.map_err(io)?;
    if r.0 != 150 && r.0 != 125 {
        return Err(bad("STOR", r));
    }
    let sname = pki_types::ServerName::try_from(host.to_string()).map_err(|e| Error::Protocol(e.to_string()))?;
    let mut data_tls = tls().connect(sname, tcp).await.map_err(io)?;
    tokio::time::timeout(Duration::from_secs(600), async {
        let total = data.len() as u64;
        let mut sent = 0u64;
        for chunk in data.chunks(64 * 1024) {
            data_tls.write_all(chunk).await?;
            sent += chunk.len() as u64;
            if let Some(p) = &progress {
                p(sent, total);
            }
        }
        data_tls.shutdown().await
    })
    .await
    .map_err(|_| Error::Connect(addr.clone(), i18n::tr!("upload timed out")))?
    .map_err(io)?;
    drop(data_tls);
    let r = tokio::time::timeout(Duration::from_secs(60), ftp.reply()).await.map_err(|_| Error::Protocol(i18n::tr!("FTPS: no write confirmation")))?.map_err(io)?;
    if r.0 != 226 && r.0 != 250 {
        return Err(bad(&i18n::tr!("write"), r));
    }
    let _ = ftp.cmd("QUIT").await;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tool_count() {
        assert_eq!(tools_used(b"G1 X1\nM104 S200\n"), 1);
        assert_eq!(tools_used(b"T0\nG1 X1\nT2 ; zmiana\nTEMP\nT1\n"), 3);
    }

    #[test]
    fn mqtt_packets() {
        let p = mqtt_publish("a/b", b"xyz");
        assert_eq!(p, [0x30, 8, 0, 3, b'a', b'/', b'b', b'x', b'y', b'z']);
        let mut long = Vec::new();
        put_len(&mut long, 321);
        assert_eq!(long, [0xC1, 0x02]);
        let (t, payload) = mqtt_parse_publish(0x30, &p[2..]).unwrap();
        assert_eq!((t.as_str(), payload), ("a/b", &b"xyz"[..]));
        assert_eq!(pasv_port("Entering Passive Mode (192,168,1,5,195,80)."), Some(50000));
        assert_eq!(split_host("192.168.1.5", 8883), ("192.168.1.5".into(), 8883));
        assert_eq!(split_host("127.0.0.1:1234", 8883), ("127.0.0.1".into(), 1234));
    }

    #[test]
    fn delta_reports_merge() {
        let mut s = json!({});
        merge(
            &mut s,
            json!({"print": {"gcode_state": "RUNNING", "mc_percent": 10, "nozzle_temper": 219.5,
            "nozzle_target_temper": 220, "bed_temper": 60.0, "bed_target_temper": 60, "layer_num": 3,
            "total_layer_num": 120, "mc_remaining_time": 42, "subtask_name": "kostka", "cooling_fan_speed": "15",
            "spd_lvl": 2, "chamber_temper": 31}}),
        );
        merge(&mut s, json!({"print": {"mc_percent": 11, "layer_num": 4}}));
        let st = parse_status(&s);
        assert_eq!(st.state, State::Printing);
        assert_eq!(st.progress, Some(0.11));
        assert_eq!(st.layer, Some(4));
        assert_eq!(st.total_layers, Some(120));
        assert_eq!(st.remaining_s, Some(2520.0));
        assert_eq!(st.nozzle, Some(Temp { actual: 219.5, target: 220.0 }));
        assert_eq!(st.fan, Some(1.0));
        assert_eq!(st.file.as_deref(), Some("kostka"));
        assert_eq!(st.sensors[0].actual, 31.0);

        merge(&mut s, json!({"print": {"gcode_state": "FAILED", "print_error": 0x0300400C}}));
        assert_eq!(parse_status(&s).state, State::Cancelled);
        merge(&mut s, json!({"print": {"gcode_state": "IDLE", "print_error": 0}}));
        let st = parse_status(&s);
        assert_eq!((st.state, st.progress, st.layer), (State::Idle, None, None));
    }

    #[test]
    fn ams_slots() {
        let r = json!({"print": {"ams": {"tray_now": "1", "ams": [{"id": "0", "humidity": "4", "tray": [
            {"id": "0", "tray_type": "PLA", "tray_color": "FFFFFFFF", "tray_sub_brands": "PLA Basic", "remain": 80},
            {"id": "1", "tray_type": "PETG", "tray_color": "0A2989FF", "tray_sub_brands": "PETG HF", "remain": -1},
            {"id": "2"}]}]},
            "vt_tray": {"id": "254", "tray_type": "TPU", "tray_color": "000000FF"}}});
        let s = parse_filaments(&r);
        assert_eq!(s.len(), 4);
        assert_eq!((s[0].unit.as_str(), s[0].slot, s[0].remaining), ("AMS 1", 1, Some(0.8)));
        assert_eq!(s[1].color.as_deref(), Some("#0A2989"));
        assert!(s[1].active && !s[0].active);
        assert_eq!((s[1].remaining, s[2].material.clone()), (None, None));
        assert_eq!((s[3].unit.as_str(), s[3].material.as_deref()), ("external", Some("TPU")));
    }

    fn report_with_ams() -> Value {
        json!({"print": {"ams": {"ams": [
            {"id": "0", "tray": [
                {"id": "0", "tray_type": "PLA", "tray_color": "FFFFFFFF"},
                {"id": "1", "tray_type": "PETG", "tray_color": "0A2989FF"},
                {"id": "2", "tray_type": "PLA", "tray_color": "FF0000FF"},
                {"id": "3"}]},
            {"id": "1", "tray": [{"id": "0", "tray_type": "PLA", "tray_color": "000000FF"}]}]},
            "vt_tray": {"id": "254", "tray_type": "TPU", "tray_color": "00FF00FF"}}})
    }

    fn fil(id: usize, kind: &str, color: &str) -> JobFilament {
        JobFilament { id, kind: kind.into(), color: color.into() }
    }

    #[test]
    fn ams_mapping_by_type_and_colour() {
        let r = report_with_ams();
        let map = |f: &[JobFilament], r: &Value| ams_mapping(f, r).unwrap();
        // Dokładny kolor: czerwony PLA → slot 2, czarny PLA → AMS 2 slot 1 (globalnie 4).
        let (use_ams, m) = map(&[fil(1, "PLA", "#FF0000"), fil(3, "PLA", "#000000")], &r);
        assert!(use_ams);
        assert_eq!(m, [2, -1, 4]);
        // Ten sam rodzaj, najbliższy kolor; PETG → slot 1.
        let (_, m) = map(&[fil(1, "PLA", "#EEEEEE"), fil(2, "PETG", "#000000")], &r);
        assert_eq!(m, [0, 1]);
        // Bez rodzaju (sam G-code): filament n → slot n.
        let (_, m) = map(&[fil(1, "", ""), fil(2, "", "")], &r);
        assert_eq!(m, [0, 1]);
        // Jeden filament: PLA w AMS, TPU ze szpuli zewnętrznej, nieznany – bez AMS.
        assert_eq!(map(&[fil(1, "PLA", "#FF0000")], &r), (true, vec![2]));
        assert_eq!(map(&[fil(2, "PLA", "#FF0000")], &r), (true, vec![-1, 2]));
        assert_eq!(map(&[fil(1, "TPU", "#00FF00")], &r), (false, vec![]));
        assert_eq!(map(&[fil(1, "", "")], &r), (false, vec![]));
        assert_eq!(map(&[fil(1, "PLA", "#FF0000")], &json!({})), (false, vec![]));
    }

    #[test]
    fn ams_mapping_never_targets_missing_or_empty_trays() {
        let r = report_with_ams();
        // Filament 4 → slot 3 jest pusty: trafia na wolny slot ze szpulą (AMS 2, globalnie 4).
        let (_, m) = ams_mapping(&[fil(1, "", ""), fil(2, "", ""), fil(3, "", ""), fil(4, "", "")], &r).unwrap();
        assert_eq!(m, [0, 1, 2, 4]);
        let loaded = [0, 1, 2, 4];
        assert!(m.iter().all(|t| loaded.contains(t)), "{m:?}");
        // Więcej filamentów niż załadowanych szpul – błąd zamiast slotów 3, 5…
        let five: Vec<JobFilament> = (1..=5).map(|i| fil(i, "", "")).collect();
        let e = ams_mapping(&five, &r).unwrap_err().to_string();
        assert!(e.contains("only 4 loaded spools"), "{e}");
        // Bez AMS: dwa filamenty to błąd z wyjaśnieniem (dawniej [0, 1]).
        let no_ams = json!({"print": {"vt_tray": {"id": "254", "tray_type": "PLA", "tray_color": "FF0000FF"}}});
        let e = ams_mapping(&[fil(1, "", ""), fil(2, "", "")], &no_ams).unwrap_err().to_string();
        assert!(e.contains("no AMS"), "{e}");
        // Jeden filament bez AMS – szpula zewnętrzna jak dotąd.
        assert_eq!(ams_mapping(&[fil(1, "PLA", "#FF0000")], &no_ams).unwrap(), (false, vec![]));
    }

    #[test]
    fn colour_with_multibyte_char_does_not_panic() {
        assert_eq!(hex_color("ABCDEż"), None);
        assert_eq!(hex_color("#12345ą"), None);
        assert_eq!(hex_color("0A2989FF").as_deref(), Some("#0A2989"));
    }

    #[test]
    fn package_without_slice_info_counts_tools() {
        let pkg = gcode_3mf(b"T0\nG1 X1 E1\nT2\nG1 X2 E1\n").unwrap();
        assert!(package_filaments(&pkg).is_none());
        let f = job_filaments(&pkg);
        assert_eq!(f.iter().map(|f| f.id).collect::<Vec<_>>(), [1, 2, 3]);
        // Taki pakiet na drukarce bez AMS: błąd zamiast cichego druku bez AMS.
        assert!(ams_mapping(&f, &json!({})).is_err());
    }

    #[test]
    fn control_chars_in_file_names_are_rejected() {
        assert!(crate::check_filename("kostka.gcode.3mf").is_ok());
        assert!(crate::check_filename("wieża ąę.gcode").is_ok());
        for bad in ["a\r\nDELE x.gcode", "a\nb", "a\0b", "", "  "] {
            assert!(crate::check_filename(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn project_file_payload() {
        let c = project_file_command("kostka.gcode.3mf", "ABCDEF", true, &[2, -1, 4]);
        let p = &c["print"];
        assert_eq!(p["command"], "project_file");
        assert_eq!(p["param"], "Metadata/plate_1.gcode");
        assert_eq!(p["url"], "file:///sdcard/kostka.gcode.3mf");
        assert_eq!(p["subtask_name"], "kostka");
        assert_eq!(p["md5"], "ABCDEF");
        assert_eq!(p["use_ams"], true);
        assert_eq!(p["ams_mapping"], json!([2, -1, 4]));
        assert_eq!(p["ams_mapping2"][2], json!({"ams_id": 1, "slot_id": 0}));
        assert_eq!(p["ams_mapping2"][1], json!({"ams_id": 255, "slot_id": 255}));
    }

    #[test]
    fn package_detection_and_filaments() {
        assert!(!is_package(b"G28\n"));
        let mut buf = std::io::Cursor::new(Vec::new());
        {
            use std::io::Write;
            let mut z = zip::ZipWriter::new(&mut buf);
            z.start_file("Metadata/slice_info.config", zip::write::SimpleFileOptions::default()).unwrap();
            z.write_all(br##"<config><plate><filament id="2" tray_info_idx="GFL99" type="PLA" color="#ff0000" used_m="1.00" used_g="3.00" /></plate></config>"##).unwrap();
            z.finish().unwrap();
        }
        let pkg = buf.into_inner();
        assert!(is_package(&pkg));
        assert_eq!(package_filaments(&pkg).unwrap(), [fil(2, "PLA", "#FF0000")]);
    }

    #[test]
    fn package_contains_plate_gcode() {
        let pkg = gcode_3mf(b"G28\nG1 X10\n").unwrap();
        let mut z = zip::ZipArchive::new(std::io::Cursor::new(pkg)).unwrap();
        let mut g = String::new();
        std::io::Read::read_to_string(&mut z.by_name("Metadata/plate_1.gcode").unwrap(), &mut g).unwrap();
        assert_eq!(g, "G28\nG1 X10\n");
        let mut m = String::new();
        std::io::Read::read_to_string(&mut z.by_name("Metadata/plate_1.gcode.md5").unwrap(), &mut m).unwrap();
        assert_eq!(m.len(), 32);
    }
}
