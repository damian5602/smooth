// SPDX-License-Identifier: AGPL-3.0-or-later
//! Kamera Bambu Lab.
//!
//! P1/A1: kolejne klatki JPEG przez TLS na porcie 6000.
//!
//! Po połączeniu klient wysyła 80-bajtowy pakiet logowania (`0x40`, `0x3000`, dwa zera,
//! użytkownik `bblp` i kod dostępu, każde dopełnione do 32 bajtów); drukarka odpowiada
//! klatkami: 16-bajtowy nagłówek (długość JPEG – u32 LE na początku) i dane JPEG.
//!
//! Klatki trafiają do lokalnego serwera HTTP na `127.0.0.1` (losowy port), który podaje
//! ostatnie zdjęcie (`/snap/<klucz>`) i strumień MJPEG (`/stream/<klucz>`) – podgląd kamery
//! w aplikacji działa wtedy tak jak dla innych drukarek. Połączenie z kamerą jest otwarte
//! tylko wtedy, gdy ktoś ogląda obraz (drukarka obsługuje niewielu widzów naraz).
//!
//! X1 i H2D wysyłają obraz przez RTSPS (`rtsps://bblp:<kod>@<drukarka>:322/streaming/live/1`,
//! H.264; wymaga włączonego „LAN Only Liveview”). Klient RTSP ([`crate::rtsp`]) odbiera
//! strumień, OpenH264 go dekoduje, a klatki JPEG (do 10 na sekundę) trafiają do tego samego
//! lokalnego serwera. Rodzaj kamery: adres `ipcam.rtsp_url` z raportu MQTT, nazwa modelu
//! (`product_name`) albo numer seryjny; w razie wątpliwości – sprawdzenie, który port odpowiada.

use crate::{Error, Result, Webcam};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::watch;

pub const CAMERA_PORT: u16 = 6000;
/// Port RTSPS kamery X1/H2D.
pub const RTSP_PORT: u16 = 322;
const RTSP_PATH: &str = "/streaming/live/1";
/// Bez widzów przez tyle czasu – rozłącz kamerę.
const IDLE: Duration = Duration::from_secs(15);

type Frame = Option<Arc<Vec<u8>>>;

/// Pakiet logowania do kamery.
pub fn auth_packet(user: &str, code: &str) -> [u8; 80] {
    let mut p = [0u8; 80];
    p[0..4].copy_from_slice(&0x40u32.to_le_bytes());
    p[4..8].copy_from_slice(&0x3000u32.to_le_bytes());
    for (at, src) in [(16, user), (48, code)] {
        let b = src.as_bytes();
        let n = b.len().min(32);
        p[at..at + n].copy_from_slice(&b[..n]);
    }
    p
}

/// Wspólny stan jednej kamery: ostatnia klatka i czas ostatniego oglądania.
struct Feed {
    frames: watch::Receiver<Frame>,
    /// Milisekundy od startu serwera; 0 = nikt nie oglądał.
    last_view: Arc<AtomicU64>,
}

struct Server {
    port: u16,
    started: Instant,
    feeds: Mutex<HashMap<String, Feed>>,
}

fn server() -> &'static OnceLock<Arc<Server>> {
    static S: OnceLock<Arc<Server>> = OnceLock::new();
    &S
}

async fn ensure_server() -> Result<Arc<Server>> {
    if let Some(s) = server().get() {
        return Ok(s.clone());
    }
    let err = |e: std::io::Error| Error::Protocol(i18n::tr!("camera server: {err}", err = e));
    let l = std::net::TcpListener::bind("127.0.0.1:0").map_err(err)?;
    l.set_nonblocking(true).map_err(err)?;
    let port = l.local_addr().map_err(err)?.port();
    let s = Arc::new(Server { port, started: Instant::now(), feeds: Mutex::new(HashMap::new()) });
    if server().set(s.clone()).is_err() {
        // Inny wątek był szybszy – jego serwer zostaje.
        return Ok(server().get().expect("serwer").clone());
    }
    // Serwer żyje tak długo jak program – własny wątek z własnym środowiskiem tokio,
    // niezależnie od tego, w którym środowisku padło pierwsze pytanie o kamerę.
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().map_err(err)?;
    std::thread::Builder::new()
        .name("camera-server".into())
        .spawn(move || {
            rt.block_on(async move {
                let Ok(l) = TcpListener::from_std(l) else { return };
                loop {
                    let Ok((tcp, _)) = l.accept().await else { continue };
                    tokio::spawn(serve(tcp));
                }
            })
        })
        .map_err(err)?;
    Ok(s)
}

async fn serve(mut tcp: TcpStream) {
    let Some(s) = server().get().cloned() else { return };
    let mut buf = Vec::new();
    let mut chunk = [0u8; 1024];
    while !buf.windows(4).any(|w| w == b"\r\n\r\n") {
        match tokio::time::timeout(Duration::from_secs(5), tcp.read(&mut chunk)).await {
            Ok(Ok(n)) if n > 0 => buf.extend_from_slice(&chunk[..n]),
            _ => return,
        }
        if buf.len() > 8192 {
            return;
        }
    }
    let head = String::from_utf8_lossy(&buf);
    let path = head.split_whitespace().nth(1).unwrap_or("").split('?').next().unwrap_or("").to_string();
    let (kind, key) = path.trim_start_matches('/').split_once('/').unwrap_or(("", ""));
    let feed = {
        let feeds = s.feeds.lock().unwrap();
        feeds.get(key).map(|f| (f.frames.clone(), f.last_view.clone()))
    };
    let Some((mut rx, last)) = feed else {
        let _ = tcp.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").await;
        return;
    };
    let touch = |last: &AtomicU64| last.store(s.started.elapsed().as_millis() as u64 + 1, Ordering::Relaxed);
    touch(&last);
    // Pierwsza klatka może jeszcze nie dotrzeć (łączenie z drukarką) – chwila czekania.
    let first = async {
        loop {
            if let Some(f) = rx.borrow_and_update().clone() {
                return Some(f);
            }
            if rx.changed().await.is_err() {
                return None;
            }
        }
    };
    let Ok(Some(frame)) = tokio::time::timeout(Duration::from_secs(8), first).await else {
        let _ = tcp.write_all(b"HTTP/1.1 503 Service Unavailable\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").await;
        return;
    };
    let cors = "Access-Control-Allow-Origin: *\r\nCache-Control: no-store\r\nConnection: close\r\n";
    match kind {
        "snap" => {
            let h = format!("HTTP/1.1 200 OK\r\nContent-Type: image/jpeg\r\nContent-Length: {}\r\n{cors}\r\n", frame.len());
            let _ = tcp.write_all(h.as_bytes()).await;
            let _ = tcp.write_all(&frame).await;
        }
        "stream" => {
            let h = format!("HTTP/1.1 200 OK\r\nContent-Type: multipart/x-mixed-replace; boundary=klatka\r\n{cors}\r\n");
            if tcp.write_all(h.as_bytes()).await.is_err() {
                return;
            }
            let mut frame = frame;
            loop {
                touch(&last);
                let part = format!("--klatka\r\nContent-Type: image/jpeg\r\nContent-Length: {}\r\n\r\n", frame.len());
                if tcp.write_all(part.as_bytes()).await.is_err() || tcp.write_all(&frame).await.is_err() || tcp.write_all(b"\r\n").await.is_err() {
                    return;
                }
                if rx.changed().await.is_err() {
                    return;
                }
                match rx.borrow_and_update().clone() {
                    Some(f) => frame = f,
                    None => return,
                }
            }
        }
        _ => {
            let _ = tcp.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").await;
        }
    }
}

/// Kamera jednej drukarki – zadanie w tle zamykane razem z [`crate::Printer`].
pub(crate) struct Camera {
    key: String,
    task: tokio::task::JoinHandle<()>,
    port: u16,
}

impl Drop for Camera {
    fn drop(&mut self) {
        self.task.abort();
        if let Some(s) = server().get() {
            s.feeds.lock().unwrap().remove(&self.key);
        }
    }
}

/// Skąd brać obraz.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Source {
    /// P1/A1: JPEG przez TLS.
    Jpeg(u16),
    /// X1/H2D: RTSPS.
    Rtsp(u16),
}

/// Czy nikt nie ogląda od dłuższego czasu.
fn idle(last: &AtomicU64, started: Instant) -> bool {
    let seen = last.load(Ordering::Relaxed);
    seen == 0 || started.elapsed().as_millis() as u64 > seen + IDLE.as_millis() as u64
}

async fn read_frames(host: &str, port: u16, code: &str, tx: &watch::Sender<Frame>, last: &AtomicU64, started: Instant) -> Result<()> {
    let mut s = crate::bambu::connect_tls(host, port).await?;
    let io = |e: std::io::Error| Error::Connect(i18n::tr!("camera {addr}", addr = format!("{host}:{port}")), e.to_string());
    s.write_all(&auth_packet("bblp", code)).await.map_err(io)?;
    loop {
        let mut head = [0u8; 16];
        tokio::time::timeout(Duration::from_secs(10), s.read_exact(&mut head))
            .await
            .map_err(|_| Error::Protocol(i18n::tr!("the camera is not sending images – check the access code")))?
            .map_err(io)?;
        let len = u32::from_le_bytes([head[0], head[1], head[2], head[3]]) as usize;
        if len == 0 || len > 8 << 20 {
            return Err(Error::Protocol(i18n::tr!("camera: invalid frame length {len}", len = len)));
        }
        let mut jpeg = vec![0u8; len];
        s.read_exact(&mut jpeg).await.map_err(io)?;
        if jpeg.starts_with(&[0xFF, 0xD8]) {
            tx.send_replace(Some(Arc::new(jpeg)));
        }
        if idle(last, started) {
            return Ok(()); // nikt nie ogląda
        }
    }
}

fn rtsp_url(host: &str, port: u16) -> String {
    format!("rtsps://{host}:{port}{RTSP_PATH}")
}

/// Połączenie RTSPS z kamerą X1/H2D (bez odtwarzania).
async fn rtsp_client(host: &str, port: u16, code: &str) -> Result<crate::rtsp::Client<tokio_rustls::client::TlsStream<TcpStream>>> {
    let tls = crate::bambu::connect_tls(host, port).await?;
    Ok(crate::rtsp::Client::new(tls, &rtsp_url(host, port), "bblp", code))
}

async fn read_rtsp(host: &str, port: u16, code: &str, tx: &Arc<watch::Sender<Frame>>, last: &Arc<AtomicU64>, started: Instant) -> Result<()> {
    let mut c = rtsp_client(host, port, code).await?;
    let track = c.play().await?;
    let t = tx.clone();
    let sink: crate::rtsp::Sink = Arc::new(move |jpeg: Vec<u8>| {
        t.send_replace(Some(Arc::new(jpeg)));
    });
    let last = last.clone();
    c.stream(&track, sink, move || !idle(&last, started)).await
}

fn start(host: String, source: Source, code: String, srv: &Arc<Server>) -> Camera {
    let key = format!("{:016x}", rand::random::<u64>());
    let (tx, rx) = watch::channel(None);
    let tx = Arc::new(tx);
    let last = Arc::new(AtomicU64::new(0));
    srv.feeds.lock().unwrap().insert(key.clone(), Feed { frames: rx, last_view: last.clone() });
    let started = srv.started;
    let task = tokio::spawn(async move {
        loop {
            // Czekaj na widza.
            while idle(&last, started) {
                tokio::time::sleep(Duration::from_millis(300)).await;
            }
            let r = match source {
                Source::Jpeg(port) => read_frames(&host, port, &code, &tx, &last, started).await,
                Source::Rtsp(port) => read_rtsp(&host, port, &code, &tx, &last, started).await,
            };
            if r.is_err() {
                tokio::time::sleep(Duration::from_secs(3)).await;
            }
        }
    });
    Camera { key, task, port: srv.port }
}

/// Co raport MQTT mówi o kamerze RTSPS.
#[derive(Debug, PartialEq)]
pub(crate) enum RtspHint {
    /// Kamera RTSPS (port z `ipcam.rtsp_url`, jeśli podany).
    Yes(Option<u16>),
    /// Model z kamerą RTSPS, ale podgląd w sieci lokalnej jest wyłączony.
    Disabled,
    No,
}

/// Modele z kamerą RTSPS po nazwie (`product_name`) albo numerze seryjnym
/// (X1C `00M`, X1 `00W`, X1E `03W`, H2D `094`).
pub(crate) fn rtsp_model(product: Option<&str>, serial: Option<&str>) -> bool {
    let by_name = product.map(|p| p.to_ascii_uppercase()).is_some_and(|p| p.contains("X1") || p.contains("H2"));
    let by_serial = serial.map(str::trim).is_some_and(|s| ["00M", "00W", "03W", "094"].iter().any(|pre| s.starts_with(pre)));
    by_name || by_serial
}

pub(crate) fn rtsp_hint(report: Option<&serde_json::Value>, serial: Option<&str>) -> RtspHint {
    let url = report.and_then(|r| r["print"]["ipcam"]["rtsp_url"].as_str());
    if let Some(u) = url.filter(|u| u.starts_with("rtsp")) {
        let port = u.split("://").nth(1).and_then(|r| r.split('/').next()).and_then(|hp| hp.rsplit_once(':'));
        return RtspHint::Yes(port.and_then(|(_, p)| p.parse().ok()));
    }
    let product = report.and_then(|r| r["info"]["module"].as_array()?.iter().find_map(|m| m["product_name"].as_str().filter(|s| !s.is_empty())));
    match (rtsp_model(product, serial), url) {
        (true, Some("disable")) => RtspHint::Disabled,
        (true, _) => RtspHint::Yes(None),
        (false, _) => RtspHint::No,
    }
}

/// Wybiera źródło obrazu: najpierw to, które wskazuje model, potem drugie.
async fn pick_source(p: &crate::Printer, host: &str, code: &str) -> Result<Source> {
    let report = {
        let session = p.bambu.lock().unwrap().clone();
        match session {
            Some(s) => s.report(Duration::from_secs(3)).await.ok(),
            None => None,
        }
    };
    let hint = rtsp_hint(report.as_ref(), p.conn.user.as_deref());
    let jpeg_port = p.camera_port.unwrap_or(CAMERA_PORT);
    let rtsp_port = p.rtsp_port.or(match hint {
        RtspHint::Yes(port) => port,
        _ => None,
    });
    let rtsp_port = rtsp_port.unwrap_or(RTSP_PORT);
    if hint == RtspHint::Disabled {
        return Err(Error::Protocol(i18n::tr!("the camera stream is turned off – enable “LAN Only Liveview” on the printer screen (Settings → Network)")));
    }
    let order = if matches!(hint, RtspHint::Yes(_)) { [Source::Rtsp(rtsp_port), Source::Jpeg(jpeg_port)] } else { [Source::Jpeg(jpeg_port), Source::Rtsp(rtsp_port)] };
    for source in order {
        match source {
            Source::Jpeg(port) => {
                let ok = tokio::time::timeout(Duration::from_secs(3), TcpStream::connect((host, port))).await;
                if matches!(ok, Ok(Ok(_))) {
                    return Ok(source);
                }
            }
            Source::Rtsp(port) => {
                let probe = tokio::time::timeout(Duration::from_secs(10), async { rtsp_client(host, port, code).await?.describe().await }).await;
                match probe {
                    Ok(Ok(_)) => return Ok(source),
                    // Kamera odpowiada, ale odmawia (kod dostępu) albo nadaje coś, czego nie umiemy pokazać.
                    Ok(Err(e @ (Error::Unauthorized | Error::Protocol(_)))) => return Err(e),
                    _ => {}
                }
            }
        }
    }
    Err(Error::Protocol(i18n::tr!(
        "no camera found: port {port} (P1, A1) and RTSPS port {rtsp_port} (X1, H2D) do not respond – on X1 and H2D enable “LAN Only Liveview” on the printer screen",
        port = jpeg_port,
        rtsp_port = rtsp_port
    )))
}

pub async fn webcams(p: &crate::Printer) -> Result<Vec<Webcam>> {
    let code = p.conn.secret.clone().filter(|s| !s.is_empty()).ok_or(Error::Unauthorized)?;
    let (host, _) = crate::bambu::split_host(&p.conn.host, crate::bambu::MQTT_PORT);
    let existing = p.bambu_cam.lock().unwrap().as_ref().map(|c| (c.key.clone(), c.port));
    let (key, srv_port) = match existing {
        Some(k) => k,
        None => {
            let source = pick_source(p, &host, &code).await?;
            let srv = ensure_server().await?;
            let cam = start(host.clone(), source, code, &srv);
            let k = (cam.key.clone(), cam.port);
            *p.bambu_cam.lock().unwrap() = Some(cam);
            k
        }
    };
    let base = format!("http://127.0.0.1:{srv_port}");
    Ok(vec![Webcam { name: i18n::tr!("camera"), stream_url: Some(format!("{base}/stream/{key}")), snapshot_url: Some(format!("{base}/snap/{key}")), flip_h: false, flip_v: false, rotation: 0 }])
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn camera_kind_from_report_and_model() {
        let x1 = json!({"print": {"ipcam": {"rtsp_url": "rtsps://192.0.2.7/streaming/live/1"}}});
        assert_eq!(rtsp_hint(Some(&x1), None), RtspHint::Yes(None));
        let port = json!({"print": {"ipcam": {"rtsp_url": "rtsps://127.0.0.1:8554/streaming/live/1"}}});
        assert_eq!(rtsp_hint(Some(&port), None), RtspHint::Yes(Some(8554)));
        let off = json!({"print": {"ipcam": {"rtsp_url": "disable"}}, "info": {"module": [
            {"name": "ota", "product_name": "Bambu Lab X1 Carbon"}]}});
        assert_eq!(rtsp_hint(Some(&off), None), RtspHint::Disabled);
        let p1 = json!({"print": {"ipcam": {"rtsp_url": "disable"}}, "info": {"module": [
            {"name": "ota", "product_name": "Bambu Lab P1S"}]}});
        assert_eq!(rtsp_hint(Some(&p1), Some("01P00A000000000")), RtspHint::No);
        assert_eq!(rtsp_hint(None, Some("0940xxxxxxxxxxx")), RtspHint::Yes(None));
        assert_eq!(rtsp_hint(None, Some("01S00C123456789")), RtspHint::No);
        assert!(rtsp_model(Some("Bambu Lab H2D"), None));
    }

    #[test]
    fn auth_layout() {
        let p = auth_packet("bblp", "12345678");
        assert_eq!(&p[0..8], &[0x40, 0, 0, 0, 0, 0x30, 0, 0]);
        assert_eq!(&p[8..16], &[0; 8]);
        assert_eq!(&p[16..20], b"bblp");
        assert_eq!(&p[48..56], b"12345678");
        assert!(p[56..].iter().all(|&b| b == 0));
    }
}
