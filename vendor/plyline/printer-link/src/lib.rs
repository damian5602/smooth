// SPDX-License-Identifier: AGPL-3.0-or-later
//! Plyline network printer protocols used by Smooth.
pub mod bambu;
pub mod bambu_cam;
pub mod creality;
pub mod digest;
pub mod duet;
pub mod prusalink;
pub mod repetier;
pub mod rtsp;

use serde::{Deserialize, Serialize};
use std::time::Duration;
use thiserror::Error;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Prusalink,
    Bambu,
    Creality,
    Duet,
    Repetier,
}

/// Dane dostępowe. Hasło PrusaLink z Digest wymaga użytkownika (zwykle maker)
/// albo kod dostępu LAN (Bambu Lab – `user` to numer seryjny drukarki), hasło Dueta
/// (opcjonalne) albo klucz API Repetier-Server (`user` to slug drukarki, pusty = pierwsza).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Connection {
    pub kind: Kind,
    /// Adres, np. `192.168.1.50`, `k1max.local:7125`, `http://octopi.local`.
    pub host: String,
    #[serde(default)]
    pub user: Option<String>,
    #[serde(default, skip_serializing)]
    pub secret: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    /// Gotowa, nic nie drukuje.
    Idle,
    Printing,
    Paused,
    /// Wydruk zakończony (czeka na zdjęcie z płyty / potwierdzenie).
    Finished,
    Cancelled,
    /// Zajęta czymś innym (np. kalibracja, rozgrzewanie bez zadania).
    Busy,
    Error,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Temp {
    pub actual: f64,
    pub target: f64,
}

/// Dodatkowy czujnik temperatury (np. komora, płyta główna, Raspberry Pi).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Sensor {
    pub name: String,
    pub actual: f64,
    /// Tylko grzałki i wentylatory z regulacją temperatury.
    pub target: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Status {
    pub state: State,
    /// Komunikat drukarki (błąd, stan Klippera itp.).
    pub message: Option<String>,
    pub file: Option<String>,
    /// 0..1
    pub progress: Option<f64>,
    pub elapsed_s: Option<f64>,
    pub remaining_s: Option<f64>,
    pub nozzle: Option<Temp>,
    pub bed: Option<Temp>,
    /// Bieżąca i całkowita liczba warstw (jeśli G-code je zgłasza).
    pub layer: Option<u32>,
    pub total_layers: Option<u32>,
    /// Wentylator chłodzenia wydruku 0..1.
    pub fan: Option<f64>,
    /// Mnożnik prędkości (M220) i przepływu (M221), 1 = 100%.
    pub speed_factor: Option<f64>,
    pub flow_factor: Option<f64>,
    /// Pozycja głowicy X, Y, Z [mm].
    pub position: Option<[f64; 3]>,
    /// Zbazowane osie, np. `xyz`.
    pub homed: Option<String>,
    pub sensors: Vec<Sensor>,
}

/// Szpula w drukarce: slot AMS (Bambu), CFS (Creality), zewnętrzny uchwyt albo szpula
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct FilamentSlot {
    /// Np. „AMS 1”, „CFS 1”, „Spoolman”; `external` – szpula zewnętrzna (nazwę wyświetla interfejs).
    pub unit: String,
    /// Numer slotu w jednostce, od 1.
    pub slot: u32,
    /// Rodzaj materiału, np. `PLA`, `PETG`.
    pub material: Option<String>,
    /// Kolor `#RRGGBB`.
    pub color: Option<String>,
    /// Nazwa handlowa / producent, np. „Bambu PLA Basic”.
    pub name: Option<String>,
    /// Pozostało 0..1 (jeśli drukarka wie).
    pub remaining: Option<f64>,
    /// Pozostało w gramach (Spoolman).
    pub remaining_g: Option<f64>,
    /// Szpula, z której drukarka teraz drukuje.
    pub active: bool,
}

/// Linia konsoli: polecenie albo odpowiedź drukarki.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ConsoleLine {
    /// Znacznik czasu drukarki (sekundy, rosnąco) – do pobierania tylko nowych linii.
    pub time: f64,
    pub command: bool,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct FileEntry {
    pub path: String,
    pub size: u64,
    /// Unix, sekundy.
    pub modified: f64,
    /// Szacowany czas druku z metadanych [s].
    pub estimated_s: Option<f64>,
    pub filament_mm: Option<f64>,
    /// Adres małej miniatury z G-code (lista) i największej (podgląd).
    pub thumbnail: Option<String>,
    pub thumbnail_large: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct HistoryJob {
    pub file: String,
    /// `completed`, `cancelled`, `error`, `in_progress`, …
    pub status: String,
    pub start: f64,
    pub duration_s: f64,
    pub filament_mm: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Webcam {
    pub name: String,
    /// Pełne adresy (względne rozwinięte względem hosta drukarki).
    pub stream_url: Option<String>,
    pub snapshot_url: Option<String>,
    pub flip_h: bool,
    pub flip_v: bool,
    pub rotation: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Command {
    Pause,
    Resume,
    Cancel,
    /// Klipper: natychmiastowe zatrzymanie (M112).
    EmergencyStop,
    /// Klipper: restart firmware (po awaryjnym zatrzymaniu / zmianie konfiguracji).
    FirmwareRestart,
}

#[derive(Debug, Clone, Serialize)]
pub struct Info {
    pub description: String,
    /// Czy protokół obsługuje konsolę G-code.
    pub console: bool,
}

#[derive(Debug, Error)]
pub enum Error {
    #[error("{}", i18n::tr!("Cannot connect to {host}: {err}", host = .0, err = .1))]
    Connect(String, String),
    #[error("{}", i18n::tr!("Access denied – check the API key or password"))]
    Unauthorized,
    #[error("{}", i18n::tr!("Printer returned error {code}: {body}", code = .0, body = .1))]
    Http(u16, String),
    #[error("{}", i18n::tr!("Unexpected printer response: {detail}", detail = .0))]
    Protocol(String),
    #[error("{}", i18n::tr!("{name} does not support this operation", name = .0))]
    Unsupported(&'static str),
    #[error("{}", i18n::tr!("Printer is busy: {reason}", reason = .0))]
    Busy(String),
}

pub type Result<T> = std::result::Result<T, Error>;

/// Limity ruchu odczytane z drukarki.
#[derive(Debug, Clone, Default, serde::Serialize)]
pub struct MachineLimits {
    /// Klucz ustawienia slicera → wartość.
    pub values: Vec<(String, serde_json::Value)>,
    /// Uwagi (np. różnica między bieżącą wartością a konfiguracją).
    pub notes: Vec<String>,
}

/// Postęp wysyłania pliku: (wysłane bajty, wszystkie bajty).
pub type Progress = std::sync::Arc<dyn Fn(u64, u64) + Send + Sync>;

/// Treść żądania wysyłana porcjami z raportem postępu.
pub(crate) fn progress_body(data: Vec<u8>, progress: Option<Progress>) -> reqwest::Body {
    let Some(progress) = progress else {
        return reqwest::Body::from(data);
    };
    let total = data.len() as u64;
    let chunks: Vec<Vec<u8>> = data.chunks(64 * 1024).map(<[u8]>::to_vec).collect();
    let mut sent = 0u64;
    progress(0, total);
    let stream = futures_util::stream::iter(chunks.into_iter().map(move |c| {
        sent += c.len() as u64;
        progress(sent, total);
        Ok::<_, std::io::Error>(c)
    }));
    reqwest::Body::wrap_stream(stream)
}

/// Część multipart z plikiem (z postępem).
/// Nazwa pliku do wysłania bez znaków sterujących: `\r`, `\n` czy `\0` w poleceniu FTP
/// (`STOR`), nagłówku części multipart albo adresie pozwoliłyby dopisać własne polecenia.
pub(crate) fn check_filename(name: &str) -> Result<()> {
    if name.trim().is_empty() || name.chars().any(char::is_control) {
        return Err(Error::Protocol(i18n::tr!("invalid file name: {name}", name = name.escape_debug())));
    }
    Ok(())
}

pub(crate) fn file_part(data: Vec<u8>, name: &str, mime: &str, progress: Option<Progress>) -> reqwest::multipart::Part {
    let len = data.len() as u64;
    reqwest::multipart::Part::stream_with_length(progress_body(data, progress), len).file_name(name.to_string()).mime_str(mime).expect("poprawny typ MIME")
}

/// Adres bazowy z wpisu użytkownika: dopisuje `http://`, usuwa końcowy `/`.
pub fn base_url(host: &str) -> String {
    let h = host.trim().trim_end_matches('/');
    if h.starts_with("http://") || h.starts_with("https://") { h.to_string() } else { format!("http://{h}") }
}

pub(crate) fn client(timeout: Duration) -> reqwest::Client {
    reqwest::Client::builder().no_proxy().redirect(reqwest::redirect::Policy::none()).timeout(timeout).connect_timeout(Duration::from_secs(5)).build().expect("klient HTTP")
}

pub(crate) fn map_send_err(url: &str, e: reqwest::Error) -> Error {
    let reason = if e.is_timeout() {
        i18n::tr!("timed out")
    } else if e.is_connect() {
        i18n::tr!("the printer is not responding")
    } else {
        e.without_url().to_string()
    };
    Error::Connect(short_host(url), reason)
}

/// Sam adres drukarki (host i port) zamiast pełnego adresu zapytania – czytelny komunikat.
pub(crate) fn short_host(url: &str) -> String {
    match reqwest::Url::parse(url) {
        Ok(u) => match (u.host_str(), u.port()) {
            (Some(h), Some(p)) => format!("{h}:{p}"),
            (Some(h), None) => h.to_string(),
            _ => url.to_string(),
        },
        Err(_) => url.to_string(),
    }
}

/// Sprawdza kod odpowiedzi; przy błędzie zwraca treść (skróconą) w komunikacie.
pub(crate) async fn check(resp: reqwest::Response) -> Result<reqwest::Response> {
    let code = resp.status();
    if code.is_success() {
        return Ok(resp);
    }
    if code.as_u16() == 401 || code.as_u16() == 403 {
        return Err(Error::Unauthorized);
    }
    let mut body = resp.text().await.unwrap_or_default();
    body = body.chars().take(300).collect();
    if code.as_u16() == 409 {
        return Err(Error::Busy(body));
    }
    Err(Error::Http(code.as_u16(), body))
}

/// Połączenie z jedną drukarką.
pub struct Printer {
    conn: Connection,
    base: String,
    http: reqwest::Client,
    upload_http: reqwest::Client,
    /// Ostatnie wyzwanie Digest (PrusaLink) – ponownie używane z rosnącym `nc`.
    digest: std::sync::Mutex<Option<digest::Challenge>>,
    /// Stałe połączenie MQTT (Bambu Lab).
    bambu: std::sync::Mutex<Option<std::sync::Arc<bambu::Session>>>,
    /// Stałe połączenie WebSocket (Creality OS).
    creality: std::sync::Mutex<Option<std::sync::Arc<creality::Session>>>,
    /// Sesja Dueta (tryb, klucz sesji, dziennik konsoli).
    duet: std::sync::Mutex<duet::Session>,
    /// Slug pierwszej drukarki Repetier-Server, gdy nie podano go w ustawieniach.
    repetier_slug: std::sync::Mutex<Option<String>>,
    /// Port wysyłki plików, gdy inny niż domyślny (FTPS Bambu, HTTP Creality).
    file_port: Option<u16>,
    /// Kamera Bambu Lab (lokalny serwer MJPEG; P1/A1 przez TLS :6000, X1/H2D przez RTSPS).
    bambu_cam: std::sync::Mutex<Option<bambu_cam::Camera>>,
    camera_port: Option<u16>,
    /// Port RTSPS kamery Bambu X1/H2D, gdy inny niż 322 (testy).
    rtsp_port: Option<u16>,
}

impl Printer {
    pub fn new(conn: Connection) -> Printer {
        let base = base_url(&conn.host);
        Printer {
            conn,
            base,
            http: client(Duration::from_secs(10)),
            upload_http: client(Duration::from_secs(600)),
            digest: std::sync::Mutex::new(None),
            bambu: std::sync::Mutex::new(None),
            creality: std::sync::Mutex::new(None),
            duet: std::sync::Mutex::new(duet::Session::default()),
            repetier_slug: std::sync::Mutex::new(None),
            file_port: None,
            bambu_cam: std::sync::Mutex::new(None),
            camera_port: None,
            rtsp_port: None,
        }
    }

    /// Inny port kamery JPEG (Bambu P1/A1; testy).
    pub fn with_camera_port(mut self, port: u16) -> Printer {
        self.camera_port = Some(port);
        self
    }

    /// Inny port kamery RTSPS (Bambu X1/H2D; testy).
    pub fn with_rtsp_port(mut self, port: u16) -> Printer {
        self.rtsp_port = Some(port);
        self
    }

    /// Inny port wysyłki plików (FTPS Bambu, HTTP Creality; testy, przekierowania portów).
    pub fn with_file_port(mut self, port: u16) -> Printer {
        self.file_port = Some(port);
        self
    }

    pub fn kind(&self) -> Kind {
        self.conn.kind
    }

    /// Sprawdza połączenie i uprawnienia; zwraca opis oprogramowania drukarki.
    pub async fn info(&self) -> Result<Info> {
        match self.conn.kind {
            Kind::Prusalink => prusalink::info(self).await,
            Kind::Bambu => bambu::info(self).await,
            Kind::Creality => creality::info(self).await,
            Kind::Duet => duet::info(self).await,
            Kind::Repetier => repetier::info(self).await,
        }
    }

    pub async fn status(&self) -> Result<Status> {
        match self.conn.kind {
            Kind::Prusalink => prusalink::status(self).await,
            Kind::Bambu => bambu::status(self).await,
            Kind::Creality => creality::status(self).await,
            Kind::Duet => duet::status(self).await,
            Kind::Repetier => repetier::status(self).await,
        }
    }

    /// Wysyła plik G-code; z `start` od razu rozpoczyna druk.
    pub async fn upload(&self, filename: &str, data: Vec<u8>, start: bool) -> Result<()> {
        self.upload_with_progress(filename, data, start, None).await
    }

    pub async fn upload_with_progress(&self, filename: &str, data: Vec<u8>, start: bool, progress: Option<Progress>) -> Result<()> {
        check_filename(filename)?;
        match self.conn.kind {
            Kind::Prusalink => prusalink::upload(self, filename, data, start, progress).await,
            Kind::Bambu => bambu::upload(self, filename, data, start, progress).await,
            Kind::Creality => creality::upload(self, filename, data, start, progress).await,
            Kind::Duet => duet::upload(self, filename, data, start, progress).await,
            Kind::Repetier => repetier::upload(self, filename, data, start, progress).await,
        }
    }

    pub async fn command(&self, cmd: Command) -> Result<()> {
        match self.conn.kind {
            Kind::Prusalink => prusalink::command(self, cmd).await,
            Kind::Bambu => bambu::command(self, cmd).await,
            Kind::Creality => creality::command(self, cmd).await,
            Kind::Duet => duet::command(self, cmd).await,
            Kind::Repetier => repetier::command(self, cmd).await,
        }
    }

    /// Wysyła polecenia G-code (konsola). PrusaLink tego nie obsługuje.
    pub async fn gcode(&self, script: &str) -> Result<()> {
        match self.conn.kind {
            Kind::Bambu => bambu::gcode(self, script).await,
            Kind::Creality => creality::gcode(self, script).await,
            Kind::Duet => duet::gcode(self, script).await,
            Kind::Repetier => repetier::gcode(self, script).await,
            Kind::Prusalink => Err(Error::Unsupported("PrusaLink")),
        }
    }

    /// Linie konsoli nowsze niż `since` (polecenia i odpowiedzi drukarki).
    pub async fn console_log(&self, since: f64) -> Result<Vec<ConsoleLine>> {
        match self.conn.kind {
            Kind::Duet => duet::console_log(self, since).await,
            _ => Err(Error::Unsupported(self.name())),
        }
    }

    /// Pliki G-code na drukarce, od najnowszego.
    pub async fn files(&self) -> Result<Vec<FileEntry>> {
        match self.conn.kind {
            Kind::Duet => duet::files(self).await,
            Kind::Repetier => repetier::files(self).await,
            Kind::Prusalink | Kind::Bambu | Kind::Creality => Err(Error::Unsupported(self.name())),
        }
    }

    pub async fn start_file(&self, path: &str) -> Result<()> {
        match self.conn.kind {
            Kind::Duet => duet::start_file(self, path).await,
            Kind::Repetier => repetier::start_file(self, path).await,
            Kind::Prusalink | Kind::Bambu | Kind::Creality => Err(Error::Unsupported(self.name())),
        }
    }

    pub async fn delete_file(&self, path: &str) -> Result<()> {
        match self.conn.kind {
            Kind::Duet => duet::delete_file(self, path).await,
            Kind::Repetier => repetier::delete_file(self, path).await,
            Kind::Prusalink | Kind::Bambu | Kind::Creality => Err(Error::Unsupported(self.name())),
        }
    }

    /// Makra G-code widoczne dla użytkownika (bez wewnętrznych `_…`).
    pub async fn filaments(&self) -> Result<Vec<FilamentSlot>> {
        match self.conn.kind {
            Kind::Bambu => bambu::filaments(self).await,
            Kind::Creality => creality::filaments(self).await,
            _ => Err(Error::Unsupported(self.name())),
        }
    }

    pub async fn webcams(&self) -> Result<Vec<Webcam>> {
        match self.conn.kind {
            Kind::Creality => creality::webcams(self).await,
            Kind::Bambu => bambu_cam::webcams(self).await,
            Kind::Duet => duet::webcams(self).await,
            Kind::Repetier => repetier::webcams(self).await,
            Kind::Prusalink => Err(Error::Unsupported(self.name())),
        }
    }

    fn name(&self) -> &'static str {
        match self.conn.kind {
            Kind::Prusalink => "PrusaLink",
            Kind::Bambu => "Bambu Lab",
            Kind::Creality => "Creality OS",
            Kind::Duet => "Duet",
            Kind::Repetier => "Repetier-Server",
        }
    }

    /// Adres względny kamery (`/webcam/?action=stream`) → pełny URL. Ścieżki względne
    /// serwuje zwykle nginx na porcie 80 (Mainsail/Fluidd), nie port API.
    pub(crate) fn absolute(&self, url: &str) -> String {
        let u = url.trim();
        if u.starts_with("http://") || u.starts_with("https://") {
            return u.to_string();
        }
        let scheme_end = self.base.find("://").map(|i| i + 3).unwrap_or(0);
        let host_port = &self.base[scheme_end..];
        let host = match host_port.rfind(':') {
            Some(i) if !host_port.starts_with('[') || host_port[..i].ends_with(']') => &host_port[..i],
            _ => host_port,
        };
        let path = if u.starts_with('/') { u.to_string() } else { format!("/{u}") };
        format!("{}{host}{path}", &self.base[..scheme_end])
    }

    pub(crate) fn url(&self, path: &str) -> String {
        format!("{}{path}", self.base)
    }

    pub(crate) fn req_with(&self, client: &reqwest::Client, method: reqwest::Method, path: &str) -> reqwest::RequestBuilder {
        let mut r = client.request(method, self.url(path));
        if self.conn.user.is_none()
            && let Some(key) = self.conn.secret.as_deref().filter(|k| !k.is_empty())
        {
            r = r.header("X-Api-Key", key);
        }
        r
    }
}

/// Kodowanie fragmentu URL (ścieżka pliku, nazwa obiektu Klippera).
pub(crate) fn encode(s: &str, keep_slash: bool) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => (b as char).to_string(),
            b'/' if keep_slash => "/".to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

/// Liczba z pola JSON (także z liczb całkowitych).
pub(crate) fn num(v: &serde_json::Value, path: &[&str]) -> Option<f64> {
    let mut cur = v;
    for p in path {
        cur = cur.get(p)?;
    }
    cur.as_f64()
}

pub(crate) fn text(v: &serde_json::Value, path: &[&str]) -> Option<String> {
    let mut cur = v;
    for p in path {
        cur = cur.get(p)?;
    }
    cur.as_str().map(str::to_string)
}

#[cfg(test)]
mod tests {
    #[test]
    fn connection_errors_name_only_the_host() {
        assert_eq!(super::short_host("http://192.168.88.74/printer/objects/query?print_stats&fan=speed"), "192.168.88.74");
        assert_eq!(super::short_host("http://10.0.0.5:7125/server/info"), "10.0.0.5:7125");
        assert_eq!(super::short_host("ws://k1.local:9999"), "k1.local:9999");
    }

    use super::*;

    #[test]
    fn base_url_normalizes() {
        assert_eq!(base_url("192.168.1.5"), "http://192.168.1.5");
        assert_eq!(base_url(" k1.local:7125/ "), "http://k1.local:7125");
        assert_eq!(base_url("https://octo.example/"), "https://octo.example");
    }

    #[test]
    fn webcam_urls() {
        let p = Printer::new(Connection { kind: Kind::Duet, host: "192.168.1.5:7125".into(), user: None, secret: None });
        assert_eq!(p.absolute("/webcam/?action=stream"), "http://192.168.1.5/webcam/?action=stream");
        assert_eq!(p.absolute("http://192.168.1.5:8080/?action=snapshot"), "http://192.168.1.5:8080/?action=snapshot");
        assert_eq!(encode("folder/kostka 1.gcode", true), "folder/kostka%201.gcode");
    }
}
