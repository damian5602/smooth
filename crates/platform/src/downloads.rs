//! Observe only local launcher progress. Disappearance is never evidence of success.
pub mod browser;
mod chromium;
mod egl;
mod local;
mod steam;
const FIREFOX: &str = "Firefox";
const QBIT: &str = "qBittorrent";

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Phase {
    #[default]
    Download,
    Installing,
    Verifying,
}
use crate::{apps, util};
use smooth_core::feeds::vdf;
use std::collections::{BTreeMap, HashMap};
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};
use windows::Win32::System::Registry::HKEY_CURRENT_USER;

const STEAM: &str = "Steam";
// Steamworks Common Redistributables are a shared dependency, not a game.
const REDISTRIBUTABLES: &str = "228980";
const EPIC: &str = "Epic Games";
const HEROIC: &str = "Heroic";

fn is_browser(source: &str) -> bool {
    matches!(source, "Chrome" | "Edge" | "Brave" | "Opera" | "Opera GX" | FIREFOX)
}

pub fn launcher(exe: &str) -> Option<&'static str> {
    Some(match exe.rsplit(['/', '\\']).next()?.to_ascii_lowercase().as_str() {
        "qbittorrent.exe" => QBIT,
        "chrome.exe" => "Chrome",
        "msedge.exe" => "Edge",
        "brave.exe" => "Brave",
        // Opera and GX both run as opera.exe. Older shortcuts point to launcher.exe.
        "opera.exe" | "launcher.exe" if exe.rsplit(['/', '\\']).any(|s| s.eq_ignore_ascii_case("Opera GX")) => "Opera GX",
        "opera.exe" => "Opera",
        "launcher.exe" if exe.rsplit(['/', '\\']).any(|s| s.eq_ignore_ascii_case("Opera")) => "Opera",
        "firefox.exe" => FIREFOX,
        "steam.exe" | "steamwebhelper.exe" => STEAM,
        "epicgameslauncher.exe" => EPIC,
        "heroic.exe" => HEROIC,
        "galaxyclient.exe" => "GOG Galaxy",
        "battle.net.exe" => "Battle.net",
        "ubisoftconnect.exe" | "upc.exe" => "Ubisoft Connect",
        "eadesktop.exe" => "EA app",
        "riotclientux.exe" => "Riot Client",
        "xboxpcapp.exe" => "Xbox",
        _ => return None,
    })
}

#[derive(Clone, Debug, PartialEq)]
pub struct Download {
    pub source: &'static str,
    pub name: String,
    pub percent: Option<f64>,
    pub estimated: bool,
    pub eta: Option<i64>,
    pub bytes: Option<(u64, u64)>,
    pub speed: Option<u64>,
    pub phase: Phase,
}

pub struct Report {
    pub next_poll: Instant,
    pub active: Vec<Download>,
    pub notices: Vec<(Download, bool)>,
}

struct Track {
    item: Download,
    fraction: Option<f64>,
    changed: Instant,
    rate: f64,
    steam_total: Option<u64>,
    steam_rate: Option<(i64, u64)>,
    write_base: Option<(u32, u64)>,
    estimated_fraction: Option<f64>,
}

impl Download {
    pub fn hundredths(&self) -> bool {
        self.source == STEAM || is_browser(self.source)
    }
}

fn percent(fraction: f64) -> f64 {
    if fraction >= 1. {
        100.
    } else {
        (fraction * 10000. + 1e-8).floor().min(9999.) / 100.
    }
}

impl Track {
    fn display(&self, elapsed: u64) -> Download {
        let mut d = self.item.clone();
        let network = self.steam_rate.filter(|(at, _)| (0..=150).contains(&(util::local_now() - at))).map(|(_, speed)| speed);
        let mut fraction = self.fraction.unwrap_or(0.);
        if d.source == STEAM {
            if let Some(mut projected) = self.estimated_fraction.filter(|_| d.phase == Phase::Download) {
                // Disk writes include unpacking. Never credit more than the network could have delivered.
                if let (Some(speed), Some(total)) = (network, self.steam_total.filter(|&n| n > 0)) {
                    projected = projected.min(fraction + speed as f64 * elapsed.min(90) as f64 / total as f64);
                }
                if projected > fraction {
                    fraction = projected;
                    d.estimated = true;
                    d.percent = Some(percent(fraction).min(99.99));
                }
            }
            d.eta = d.eta.and_then(|s| (s > elapsed as i64).then_some(s - elapsed as i64));
        }
        if let Some(total) = self.steam_total {
            let done = (total as f64 * fraction).round() as u64;
            d.bytes = Some((done, total));
            // Journal batches can be many seconds apart. Do not treat a whole batch as one poll's traffic.
            if let Some(speed) = network {
                d.speed = Some(speed);
                let remaining = total.saturating_sub(done);
                // A projected byte count already includes time since the checkpoint.
                let countdown = if d.estimated { 0 } else { elapsed.min(90) };
                d.eta = (speed > 0 && remaining > 0).then(|| remaining.div_ceil(speed).saturating_sub(countdown).clamp(1, i64::MAX as u64) as i64);
            } else if self.rate > 0. && elapsed < 16 {
                d.speed = Some((self.rate * total as f64) as u64);
            }
        }
        if d.phase != Phase::Download {
            d.speed = None;
            d.eta = None;
        }
        d
    }

    fn update(&mut self, fraction: f64, now: Instant) {
        if !(0.0..=1.0).contains(&fraction) {
            return;
        }
        let dt = now.duration_since(self.changed).as_secs_f64();
        match self.fraction {
            Some(prev) if fraction == prev => return,
            Some(prev) if fraction > prev && (0.5..=90.).contains(&dt) => {
                let rate = (fraction - prev) / dt;
                self.rate = if self.rate > 0. { self.rate * 0.7 + rate * 0.3 } else { rate };
            }
            _ => self.rate = 0.,
        }
        self.fraction = Some(fraction);
        self.changed = now;
        self.write_base = None;
        self.estimated_fraction = None;
        self.item.percent = Some(if self.item.hundredths() { percent(fraction) } else { (fraction * 100. + 1e-8).floor() });
        let seconds = ((1. - fraction) / self.rate).ceil() as i64;
        self.item.eta = (1..=604800).contains(&seconds).then_some(seconds);
    }
}

type Key = (&'static str, String);

#[derive(Default)]
struct Transfers {
    active: BTreeMap<Key, Track>,
    notices: Vec<(Download, bool)>,
}

impl Transfers {
    fn observe(&mut self, source: &'static str, id: &str, name: &str, fraction: Option<f64>) -> &mut Track {
        let now = Instant::now();
        if !id.is_empty() {
            self.active.remove(&(source, String::new()));
        }
        let track = self.active.entry((source, id.to_owned())).or_insert_with(|| Track {
            item: Download { source, name: name.chars().filter(|c| !c.is_control()).take(120).collect(), percent: None, estimated: false, eta: None, bytes: None, speed: None, phase: Phase::Download },
            fraction: None,
            changed: now,
            rate: 0.,
            steam_total: None,
            steam_rate: None,
            write_base: None,
            estimated_fraction: None,
        });
        if (track.item.name.is_empty() || track.item.name == id) && !name.is_empty() && name != id {
            track.item.name = name.chars().filter(|c| !c.is_control()).take(120).collect();
        }
        if let Some(value) = fraction {
            track.update(value, now);
        }
        track
    }

    fn end(&mut self, source: &'static str, id: &str, failed: Option<bool>) {
        if let Some(t) = self.active.remove(&(source, id.to_owned())) {
            if let Some(failed) = failed {
                self.notices.push((t.item, failed));
            }
        }
    }

    fn torrents(&mut self, rows: &[serde_json::Value]) {
        let mut ids = std::collections::HashSet::new();
        for r in rows.iter().take(1000) {
            let (Some(id), Some(name), Some(state), Some(progress)) = (r["hash"].as_str(), r["name"].as_str(), r["state"].as_str(), r["progress"].as_f64()) else { continue };
            if id.is_empty() || !(0.0..=1.0).contains(&progress) {
                continue;
            }
            if matches!(state, "error" | "missingFiles") {
                self.end(QBIT, id, Some(true));
                continue;
            }
            if progress >= 1. {
                self.end(QBIT, id, Some(false));
                continue;
            }
            if !matches!(state, "downloading" | "forcedDL" | "stalledDL" | "checkingDL" | "metaDL" | "forcedMetaDL" | "allocating" | "moving") {
                continue;
            }
            let t = self.observe(QBIT, id, name, Some(progress));
            t.item.phase = match state {
                "checkingDL" => Phase::Verifying,
                "moving" | "allocating" => Phase::Installing,
                _ => Phase::Download,
            };
            t.item.speed = r["dlspeed"].as_u64();
            t.item.bytes = r["completed"].as_u64().zip(r["size"].as_u64());
            t.item.eta = r["eta"].as_i64().filter(|n| (1..=604800).contains(n));
            ids.insert(id);
        }
        self.active.retain(|(s, id), _| *s != QBIT || ids.contains(id.as_str()));
    }

    fn steam_manifest(&mut self, text: &str) {
        let field = |key| vdf(text, key).first().copied().unwrap_or("");
        let id = field("appid");
        if id == REDISTRIBUTABLES {
            return;
        }
        let (Ok(flags), Ok(size), Ok(done)) = (field("StateFlags").parse::<u32>(), field("BytesToDownload").parse::<u64>(), field("BytesDownloaded").parse::<u64>()) else { return };
        if id.is_empty() || size == 0 || done > size {
            return;
        }
        // Steam's update-paused flag wins over any remaining update bits.
        if flags & 0x200 != 0 {
            self.end(STEAM, id, None);
        } else if flags & (0x100 | 0x100000) != 0 || flags & 0x400 != 0 && self.active.contains_key(&(STEAM, id.to_owned())) {
            let t = self.observe(STEAM, id, field("name"), None);
            t.steam_total.get_or_insert(size);
            let fraction = done as f64 / size as f64;
            if t.fraction.is_none_or(|old| fraction > old) {
                t.update(fraction, Instant::now());
            }
        } else if flags & 4 != 0 && flags & 2 == 0 && done == size && field("UpdateResult") == "0" {
            self.end(STEAM, id, Some(false));
        }
    }

    fn steam_line(&mut self, line: &str) {
        if let Some(sample) = steam::download_rate(line) {
            let mut active = self.active.values_mut().filter(|t| t.item.source == STEAM && t.item.phase == Phase::Download);
            if let (Some(t), None) = (active.next(), active.next()) {
                t.steam_rate = Some(sample);
            }
            return;
        }
        let Some((id, event)) = line.split_once("] AppID ").and_then(|(_, s)| s.split_once(' ')) else { return };
        if id == REDISTRIBUTABLES {
            return;
        }
        if let Some((done, size)) = event.strip_prefix("update started : download ").and_then(|s| s.split_once(',')).and_then(|(bytes, _)| bytes.split_once('/')) {
            if let (Ok(done), Ok(total)) = (done.parse::<u64>(), size.parse::<u64>()) {
                if total > 0 && done < total {
                    let t = self.observe(STEAM, id, "", Some(done as f64 / total as f64));
                    t.steam_total = Some(total);
                    t.steam_rate = None;
                }
            }
        } else if event.starts_with("App update changed : ") {
            if let Some(t) = self.active.get_mut(&(STEAM, id.to_owned())) {
                if event.contains("Verifying") {
                    t.item.phase = Phase::Verifying;
                } else if event.contains("Downloading") {
                    t.item.phase = Phase::Download;
                } else if event.contains("Staging") || event.contains("Committing") || event.contains("Installing") {
                    t.item.phase = Phase::Installing;
                }
            }
        } else if event.starts_with("Workshop update changed : None") || event.contains("Update Paused,") || event.contains("Uninstalled,") || event.contains("(Suspended)") {
            self.end(STEAM, id, None);
        } else if event.starts_with("finished update,") {
            self.end(STEAM, id, Some(false));
        } else if event.starts_with("update canceled") || event.starts_with("update failed") {
            let error = ["Disk", "Corrupt", "Failure", "Error", "Missing file", "No Connection"].iter().any(|e| event.contains(e)) || event.starts_with("update failed");
            self.end(STEAM, id, error.then_some(true));
        }
    }

    fn epic_line(&mut self, line: &str) {
        if line.contains("LogExit: Exiting") || line.contains("LogCore: Engine exit requested") {
            self.active.retain(|(source, id), _| *source != EPIC || id.starts_with("egl:"));
        } else if let Some((_, msg)) = line.split_once("LogDownloadManager: ") {
            let id = |s: &str| s.rsplit(':').next().unwrap_or("").trim().to_owned();
            if let Some((key, rest)) = msg.strip_prefix("Queued install for the ").and_then(|s| s.split_once(',')) {
                let key = id(key);
                if !key.is_empty() && rest.contains("Queue length is 1,") && !rest.contains("uninstalling 1") {
                    self.observe(EPIC, &key, &key, None);
                }
            } else if let Some(key) = msg.strip_prefix("Pause is requested for the ") {
                self.end(EPIC, &id(key), None);
            } else if let Some((key, rest)) = msg.strip_prefix("HandleTaskComplete: AppId [").and_then(|s| s.split_once("] AlertCode=[")) {
                let Some((code, status)) = rest.split_once(']') else { return };
                let result =
                    if code == "ok" { status.contains("IncompleteInstall=0").then_some(false) } else { (!code.to_ascii_lowercase().contains("cancel") && !code.contains("PAUSE")).then_some(true) };
                self.end(EPIC, &id(key), result);
            }
        } else if let Some((_, json)) = line.split_once("LogEOSNotificationBridge: Sending response: ") {
            let Ok(data) = serde_json::from_str::<serde_json::Value>(json) else { return };
            let Some(products) = data["payload"]["products"].as_array() else { return };
            for p in products {
                let Some(id) = p["appName"].as_str() else { continue };
                match p["updateStatus"].as_str().unwrap_or("") {
                    "Downloading" | "Updating" => {
                        let value = p["progress"].as_f64().map(|n| if n > 1. { n / 100. } else { n });
                        self.observe(EPIC, id, id, value).item.phase = Phase::Download;
                    }
                    "Verifying" | "Installing" => {
                        self.observe(EPIC, id, id, None).item.phase = if p["updateStatus"] == "Verifying" { Phase::Verifying } else { Phase::Installing };
                    }
                    "Paused" | "Cancelled" => self.end(EPIC, id, None),
                    "Failed" => self.end(EPIC, id, Some(true)),
                    _ => {}
                }
            }
        }
    }

    fn heroic_line(&mut self, id: &str, line: &str) {
        if let Some((_, rest)) = line.split_once("= Progress: ") {
            let Some(p) = rest.split_whitespace().next().and_then(|s| s.trim_end_matches('%').parse::<f64>().ok()).filter(|p| (0.0..=100.0).contains(p)) else { return };
            let track = self.observe(HEROIC, id, id, Some(p / 100.));
            if let Some((_, eta)) = rest.split_once("ETA: ") {
                let mut parts = eta.trim().split(':').filter_map(|s| s.parse::<u32>().ok());
                if let (Some(h), Some(m), Some(s)) = (parts.next(), parts.next(), parts.next()) {
                    if h < 168 && m < 60 && s < 60 && p < 100. {
                        track.item.eta = Some((3600 * h + 60 * m + s) as i64);
                    }
                }
            }
        } else if line.contains("All done! Download manager quitting")
            || line.contains("Installation finished successfully")
            || line.contains("Download complete")
            || line.contains("Installation complete")
        {
            self.end(HEROIC, id, Some(false));
        } else if line.contains("CRITICAL:") || line.contains("Installation failed") {
            self.end(HEROIC, id, Some(true));
        } else if line.contains("Download cancelled") || line.contains("KeyboardInterrupt") {
            self.end(HEROIC, id, None);
        }
    }
}

/// Consume only complete lines, with a bounded initial read on startup or log rotation.
#[derive(Default)]
struct Tail {
    created: Option<SystemTime>,
    offset: u64,
}

impl Tail {
    fn read(&mut self, path: &Path) -> Option<String> {
        let mut f = File::open(path).ok()?;
        let meta = f.metadata().ok()?;
        if self.created != meta.created().ok() || self.offset > meta.len() {
            self.offset = 0;
            self.created = meta.created().ok();
        }
        let offset = self.offset.max(meta.len().saturating_sub(512 * 1024));
        if offset == meta.len() {
            return None;
        }
        f.seek(SeekFrom::Start(offset)).ok()?;
        let mut bytes = Vec::new();
        f.take(meta.len() - offset).read_to_end(&mut bytes).ok()?;
        let end = bytes.iter().rposition(|b| *b == b'\n')? + 1;
        self.offset = offset + end as u64;
        Some(String::from_utf8_lossy(&bytes[..end]).into_owned())
    }
}

#[derive(Default)]
pub struct Browsers {
    pub extension: bool,
    pub firefox: bool,
    pub chromium: bool,
}

#[derive(Default)]
pub struct Monitor {
    transfers: Transfers,
    local: local::Files,
    steam_due: Option<Instant>,
    others_due: Option<Instant>,
    steam: Tail,
    depots: HashMap<(String, u32), steam::Depot>,
    epic: Tail,
    egl: egl::Queue,
    heroic: HashMap<PathBuf, Tail>,
    manifests: HashMap<PathBuf, SystemTime>,
    started: bool,
    staged_at: Option<Instant>,
}

impl Monitor {
    fn steam(&mut self) {
        let pid = util::reg_u32(HKEY_CURRENT_USER, r"Software\Valve\Steam\ActiveProcess", "pid").unwrap_or(0);
        if pid == 0 || !util::process_path(pid).is_some_and(|p| launcher(&p) == Some(STEAM)) {
            self.transfers.active.retain(|(source, _), _| *source != STEAM);
            self.manifests.clear();
            self.depots.clear();
            self.steam = Tail::default();
            return;
        }
        let Some(root) = util::reg_text(HKEY_CURRENT_USER, r"Software\Valve\Steam", "SteamPath") else { return };
        let cold = self.steam.offset == 0;
        let log = self.steam.read(&Path::new(&root).join("logs/content_log.txt"));
        if log.is_none() && !self.manifests.is_empty() && !self.transfers.active.keys().any(|k| k.0 == STEAM) {
            return;
        }
        let before = self.transfers.notices.len();
        for line in log.as_deref().unwrap_or("").lines() {
            self.transfers.steam_line(line);
        }
        if cold {
            self.transfers.notices.truncate(before);
        }
        for lib in apps::steam_libs() {
            for entry in fs::read_dir(lib.join("steamapps")).into_iter().flatten().flatten() {
                let name = entry.file_name();
                let name = name.to_string_lossy();
                if !name.starts_with("appmanifest_") || !name.ends_with(".acf") {
                    continue;
                }
                let Ok(meta) = entry.metadata() else { continue };
                let Ok(time) = meta.modified() else { continue };
                let path = entry.path();
                if meta.len() > 2_000_000 || self.manifests.get(&path) == Some(&time) {
                    continue;
                }
                if let Ok(text) = fs::read_to_string(&path) {
                    self.transfers.steam_manifest(&text);
                    self.manifests.insert(path, time);
                }
            }
        }
        self.transfers.active.retain(|(source, id), _| {
            if *source != STEAM {
                return true;
            }
            let file = format!("appmanifest_{id}.acf");
            self.manifests.keys().any(|p| p.file_name().is_some_and(|s| s == file.as_str()) && p.is_file())
        });
        let single = self.transfers.active.keys().filter(|(source, _)| *source == STEAM).count() == 1;
        let writes = if single { steam::written(pid).map(|n| (pid, n)) } else { None };
        self.patches(Path::new(&root), writes);
    }

    fn epic(&mut self) {
        let Some(local) = std::env::var_os("LOCALAPPDATA") else { return };
        self.egl.poll(&Path::new(&local).join("com.epicgames.eglv2"), &mut self.transfers);
        let log = Path::new(&local).join("EpicGamesLauncher/Saved/Logs/EpicGamesLauncher.log");
        if self.epic.offset == 0 && fs::metadata(&log).and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_none_or(|d| d.as_secs() > 900) {
            return;
        }
        if let Some(text) = self.epic.read(&log) {
            for line in text.lines() {
                self.transfers.epic_line(line);
            }
        }
        if !self.transfers.active.keys().any(|k| k.0 == EPIC) || self.staged_at.is_some_and(|t| t.elapsed().as_secs() < 10) {
            return;
        }
        self.staged_at = Some(Instant::now());
        let Some(data) = std::env::var_os("ProgramData") else { return };
        let pending = Path::new(&data).join("Epic/EpicGamesLauncher/Data/Manifests/Pending");
        for entry in fs::read_dir(pending).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.extension().is_none_or(|e| e != "item") || !entry.metadata().is_ok_and(|m| m.len() < 512 * 1024) {
                continue;
            }
            let Some(json) = fs::read(&path).ok().and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok()) else { continue };
            let Some(id) = json["AppName"].as_str() else { continue };
            let Some(track) = self.transfers.active.get_mut(&(EPIC, id.to_owned())) else { continue };
            if let Some(name) = json["DisplayName"].as_str() {
                track.item.name = name.chars().filter(|c| !c.is_control()).take(120).collect();
            }
            // Staged file size approximates a fresh installation, never a differential update.
            if let (Some(dir), Some(total)) = (json["InstallLocation"].as_str(), json["InstallSize"].as_u64()) {
                if total > 0 && json["bIsIncompleteInstall"] == true && json["CompleteVersion"].as_str().is_none_or(str::is_empty) {
                    if let Some(bytes) = staged(dir).filter(|n| *n > 0 && *n < total) {
                        track.update(bytes as f64 / total as f64, Instant::now());
                        track.item.bytes = Some((bytes, total));
                        track.item.speed = Some((track.rate * total as f64) as u64);
                        track.item.estimated = true;
                    }
                }
            }
        }
    }

    fn heroic(&mut self) {
        for base in ["APPDATA", "LOCALAPPDATA"].into_iter().filter_map(std::env::var_os) {
            let dir = Path::new(&base).join("heroic/logs/games");
            for game in fs::read_dir(dir).into_iter().flatten().flatten() {
                let file = game.path().join("install.log");
                if !fs::metadata(&file).and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_some_and(|d| d.as_secs() < 60) {
                    continue;
                }
                if let Some(text) = self.heroic.entry(file.clone()).or_default().read(&file) {
                    let name = game.file_name();
                    let name = name.to_string_lossy();
                    let id = name.rsplit_once('_').map_or(&*name, |(id, _)| id);
                    for line in text.lines() {
                        self.transfers.heroic_line(id, line);
                    }
                }
            }
        }
    }

    pub fn poll(&mut self, titles: Vec<(&'static str, String)>, port: u16, browsers: Browsers) -> Report {
        let now = Instant::now();
        if self.steam_due.is_none_or(|due| now >= due) {
            self.steam();
        }
        if self.others_due.is_none_or(|due| now >= due) {
            browser::read(&mut self.transfers, browsers.extension);
            self.local.poll(&mut self.transfers, browsers);
            let rows = if port > 0 { crate::web::torrents(port).ok() } else { None };
            self.transfers.torrents(rows.as_deref().unwrap_or_default());
            self.epic();
            self.heroic();
        }
        self.report(&titles, now)
    }

    fn report(&mut self, titles: &[(&'static str, String)], now: Instant) -> Report {
        let state = &mut self.transfers;
        for (source, title) in titles {
            let Some((left, _)) = title.split_once('%') else { continue };
            let number = left.trim_end().rsplit(|c: char| !c.is_ascii_digit() && c != '.' && c != ',').next().unwrap_or("");
            if left.trim_end().strip_suffix(number).is_some_and(|s| s.ends_with('-')) {
                continue;
            }
            let Ok(percent) = number.replace(',', ".").parse::<f64>() else { continue };
            if !(0.0..=100.0).contains(&percent) {
                continue;
            }
            if let Some(track) = state.active.iter_mut().find(|((s, id), _)| s == source && !id.is_empty()).map(|(_, t)| t) {
                if *source == EPIC {
                    track.update(percent / 100., Instant::now());
                }
            } else if !matches!(*source, STEAM | EPIC | HEROIC | QBIT) && !is_browser(source) {
                if percent == 100. {
                    state.end(source, "", Some(false));
                } else {
                    state.observe(source, "", "", Some(percent / 100.));
                }
            }
        }
        state.active.retain(|(s, id), t| {
            let age = t.changed.elapsed().as_secs();
            if age > 30 && !(*s == EPIC && id.starts_with("egl:") && t.item.eta.is_some()) {
                t.item.eta = None;
            }
            if id.is_empty() {
                titles.iter().any(|(source, title)| source == s && title.contains('%'))
            } else {
                age < if *s == HEROIC { 60 } else { 900 }
            }
        });
        let mut notices = std::mem::take(&mut state.notices);
        if !self.started {
            notices.clear();
            self.started = true;
        }
        let active = state.active.values().map(|t| t.display(t.changed.elapsed().as_secs())).collect();
        // Preserve the other source's deadline when two simultaneous transfers wake us at different times.
        let mut next_poll = now + Duration::from_secs(5);
        for (deadline, steam, period) in [(&mut self.steam_due, true, 2000), (&mut self.others_due, false, 750)] {
            if (!steam && self.local.pending) || state.active.keys().any(|(source, _)| (*source == STEAM) == steam) {
                let due = deadline.get_or_insert(now);
                if *due <= now {
                    *due = now + Duration::from_millis(period);
                }
                next_poll = next_poll.min(*due);
            } else {
                *deadline = None;
            }
        }
        Report { active, notices, next_poll }
    }
}

fn staged(dir: &str) -> Option<u64> {
    use std::os::windows::fs::MetadataExt;
    use windows::Win32::Storage::FileSystem::{GetDriveTypeW, FILE_ATTRIBUTE_REPARSE_POINT};
    let path = Path::new(dir);
    let drive = dir.get(..3)?;
    if !path.is_absolute() || drive.as_bytes()[1] != b':' || unsafe { GetDriveTypeW(&windows::core::HSTRING::from(drive)) } != 3 {
        return None;
    }
    let mut dirs = vec![path.join(".egstore/bps/Install")];
    let (mut bytes, mut count) = (0u64, 0);
    while let Some(dir) = dirs.pop() {
        if fs::symlink_metadata(&dir).ok()?.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0 {
            return None;
        }
        for file in fs::read_dir(dir).ok()? {
            count += 1;
            if count > 15_000 {
                return None;
            }
            let file = file.ok()?;
            let meta = file.metadata().ok()?;
            if meta.is_dir() {
                dirs.push(file.path());
            } else if meta.is_file() {
                bytes = bytes.checked_add(meta.len())?;
            }
        }
    }
    Some(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn browsers_use_file_progress_and_ignores_percentages_in_page_titles() {
        let mut m = Monitor::default();
        let now = Instant::now();
        m.local.pending = true;
        assert_eq!(launcher("brave.exe"), Some("Brave"));
        assert_eq!(launcher(r"C:\Programs\Firefox\firefox.exe"), Some(FIREFOX));
        assert_eq!(launcher(r"C:\Programs\Opera GX\128.0\opera.exe"), Some("Opera GX"));
        assert_eq!(launcher("C:/Programs/OPERA GX/launcher.exe"), Some("Opera GX"));
        assert_eq!(launcher(r"C:\Programs\Opera\opera.exe"), Some("Opera"));
        assert_eq!(launcher(r"C:\Other\launcher.exe"), None);
        let report = m.report(&[FIREFOX, "Opera", "Opera GX"].map(|s| (s, "Sale 50% off".into())), now);
        assert!(report.active.is_empty());
        assert_eq!(report.next_poll, now + Duration::from_millis(750));
        m.local.poll(&mut m.transfers, Browsers::default());
        assert!(m.transfers.active.is_empty() && m.transfers.notices.is_empty());
        assert!(!m.local.pending);
        let gx = m.transfers.observe("Opera GX", "test", "large.zip", Some(49_430_510. / 10_737_418_240.));
        assert_eq!(gx.item.percent, Some(0.46));
    }

    #[test]
    fn steam_and_browser_keep_independent_deadlines() {
        let mut m = Monitor::default();
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        assert_eq!(m.report(&[], start).next_poll, at(5000));
        m.transfers.observe(STEAM, "1", "Game", Some(0.5));
        assert_eq!(m.report(&[], start).next_poll, at(2000));
        m.transfers.observe("Chrome", "2", "file", Some(0.1));
        assert_eq!(m.report(&[], start).next_poll, at(750));
        assert_eq!(m.report(&[], at(750)).next_poll, at(1500));
        assert_eq!(m.report(&[], at(1500)).next_poll, at(2000));
        assert_eq!(m.report(&[], at(2000)).next_poll, at(2250));
        assert_eq!(m.steam_due, Some(at(4000)));
        m.transfers.end(STEAM, "1", None);
        assert_eq!(m.report(&[], at(2250)).next_poll, at(3000));
        assert!(m.steam_due.is_none());
    }

    #[test]
    fn torrents_report_bytes_and_only_confirmed_completions() {
        let mut t = Transfers::default();
        let mut row = serde_json::json!({"hash":"a","name":"Linux","state":"downloading","progress":0.5,"completed":512,"size":1024,"dlspeed":100,"eta":5});
        t.torrents(&[row.clone()]);
        assert_eq!(t.active.values().next().unwrap().item.bytes, Some((512, 1024)));
        row["progress"] = 1.into();
        t.torrents(&[row.clone()]);
        t.torrents(&[row]);
        assert_eq!(t.notices.len(), 1);
    }

    #[test]
    fn steam_progress_pause_resume_and_single_completion() {
        let mut t = Transfers::default();
        let manifest =
            |flags, bytes| format!("\"appid\" \"12\"\n\"name\" \"A game\"\n\"StateFlags\" \"{flags}\"\n\"BytesToDownload\" \"1000\"\n\"BytesDownloaded\" \"{bytes}\"\n\"UpdateResult\" \"0\"");
        t.steam_manifest(&manifest(4, 1000));
        assert!(t.notices.is_empty());
        t.steam_line("[ts] AppID 12 update started : download 125/1000, store 0/0");
        t.steam_manifest(&manifest(1026, 0));
        assert_eq!(t.active.values().next().unwrap().item.percent, Some(12.5));
        t.steam_manifest(&manifest(1048832, 290));
        let item = &t.active.values().next().unwrap().item;
        assert_eq!((item.name.as_str(), item.percent), ("A game", Some(29.)));
        t.steam_line("[ts] AppID 12 update canceled : Disabled (Suspended)");
        t.steam_manifest(&manifest(512, 290));
        assert!(t.notices.is_empty() && t.active.is_empty());
        t.steam_manifest(&manifest(256, 998));
        t.steam_line("[ts] AppID 12 finished update, 12 mounted depots");
        t.steam_manifest(&manifest(4, 1000));
        assert_eq!(t.notices.len(), 1);
        assert!(!t.notices[0].1);
        t.steam_manifest(&manifest(256, 100));
        t.steam_line("[ts] AppID 12 update canceled : Disk Write Failure");
        assert!(t.notices[1].1);
    }

    #[test]
    fn steam_progress_and_eta_share_the_network_budget() {
        let mut t = Transfers::default();
        t.steam_line("[ts] AppID 12 update started : download 10000000/100000000, store 0/0");
        let track = t.active.values_mut().next().unwrap();
        track.steam_rate = Some((util::local_now(), 1_000_000));
        track.estimated_fraction = Some(0.6);
        let d = track.display(5);
        assert_eq!((d.bytes, d.percent, d.eta), (Some((15_000_000, 100_000_000)), Some(15.), Some(85)));
        assert!(d.estimated);
        track.steam_rate = Some((util::local_now(), 0));
        let d = track.display(6);
        assert_eq!((d.percent, d.eta, d.estimated), (Some(10.), None, false));
        track.item.phase = Phase::Installing;
        track.steam_rate = Some((util::local_now(), 1_000_000));
        assert!(!track.display(7).estimated);
    }

    #[test]
    fn steam_eta_uses_network_bytes_even_between_journal_writes() {
        let mut t = Transfers::default();
        t.steam_line("[ts] AppID 12 update started : download 0/75000000000, store 0/0");
        let stamp = smooth_core::date::stamp(util::local_now());
        let at = format!("{}:{}:{}", &stamp[..13], &stamp[13..15], &stamp[15..]);
        t.steam_line(&format!("[{at}] Current download rate: 5.000 Mbps"));
        let track = t.active.values_mut().next().unwrap();
        track.update(0.04, track.changed + Duration::from_secs(2));
        let d = track.display(0);
        assert_eq!((d.speed, d.eta), (Some(625_000), Some(32 * 3600)));
        assert_eq!(track.display(45).eta, Some(32 * 3600 - 45));
        t.steam_line(&format!("[{at}] Current download rate: 0.000 Mbps"));
        assert_eq!(t.active.values().next().unwrap().display(0).eta, None);
        t.steam_line("[2020-01-02 12:00:00] Current download rate: 50.000 Mbps");
        assert_eq!(t.active.values().next().unwrap().display(45).speed, None);
        assert!(steam::download_rate("[2026-01-02 12:00:00] Current download rate: NaN Mbps").is_none());
    }

    #[test]
    fn eta_uses_measured_progress_and_resets_on_restart() {
        let mut t = Transfers::default();
        let track = t.observe(STEAM, "12", "Game", Some(0.25));
        assert_eq!(track.item.eta, None);
        track.update(0.5, track.changed + Duration::from_secs(10));
        assert_eq!(track.item.eta, Some(20));
        assert_eq!(track.display(4).eta, Some(16));
        assert_eq!(track.display(21).eta, None);
        track.update(0.1, track.changed + Duration::from_secs(5));
        assert_eq!(track.item.eta, None);
    }

    #[test]
    fn epic_requires_a_complete_install_and_ignores_old_log_entries() {
        let mut m = Monitor::default();
        let start = "LogDownloadManager: Queued install for the ue:catalog:Game, Queue length is 1, Are we restarting followers 0";
        let done = "LogDownloadManager: HandleTaskComplete: AppId [ue:catalog:Game] AlertCode=[ok] QueueLen=1 IncompleteInstall=0 AutoResume=1";
        m.transfers.epic_line(start);
        m.transfers.epic_line(done);
        assert!(m.report(&[], Instant::now()).notices.is_empty());
        m.transfers.epic_line(start);
        m.transfers.epic_line("LogDownloadManager: Pause is requested for the ue:catalog:Game");
        m.transfers.epic_line(done);
        assert!(m.report(&[], Instant::now()).notices.is_empty());
        m.transfers.epic_line(start);
        m.transfers.epic_line(&done.replace("Install=0", "Install=1"));
        assert!(m.report(&[], Instant::now()).notices.is_empty());
        m.transfers.epic_line(r#"LogEOSNotificationBridge: Sending response: {"payload":{"products":[{"appName":"Game","updateStatus":"Downloading","progress":0.375}]}}"#);
        assert_eq!(m.report(&[], Instant::now()).active[0].percent, Some(37.));
        m.transfers.epic_line(done);
        m.transfers.epic_line(done);
        assert_eq!(m.report(&[], Instant::now()).notices.len(), 1);
        m.transfers.epic_line(start);
        m.transfers.epic_line(&done.replace("[ok]", "[IS-DL01]"));
        assert!(m.report(&[], Instant::now()).notices[0].1);
    }

    #[test]
    fn gogdl_reports_eta_and_failure() {
        let mut t = Transfers::default();
        t.heroic_line("Game", "[PROGRESS] INFO: = Progress: 49.25 788/1600, Running for: 00:01:00, ETA: 00:01:08");
        let d = &t.active.values().next().unwrap().item;
        assert_eq!((d.percent, d.eta), (Some(49.), Some(68)));
        t.heroic_line("Game", "[TASK_EXEC] CRITICAL: Task writer failed");
        assert!(t.notices[0].1);
        t.heroic_line("Game", "= Progress: 91.28% (598/655), Running for: 00:01:00, ETA: 00:00:07");
        t.heroic_line("Game", "All done! Download manager quitting...");
        assert!(!t.notices[1].1);
    }

    #[test]
    fn title_must_reach_100_before_notifying() {
        let mut m = Monitor::default();
        let source = launcher(r"C:\Games\Battle.net.exe").unwrap();
        assert_eq!(m.report(&[(source, "Installing 40,7%".into())], Instant::now()).active[0].percent, Some(40.));
        let r = m.report(&[], Instant::now());
        assert!(r.notices.is_empty() && r.active.is_empty());
        m.report(&[(source, "Download 81%".into())], Instant::now());
        assert_eq!(m.report(&[(source, "100%".into())], Instant::now()).notices.len(), 1);
        assert!(m.report(&[(source, "100%".into())], Instant::now()).notices.is_empty());
        assert!(m.report(&[(source, "Sale -50%".into())], Instant::now()).active.is_empty());
        assert_eq!(launcher("not-a-launcher.exe"), None);
    }

    #[test]
    fn log_tail_waits_for_complete_lines_and_handles_truncation() {
        let path = std::env::temp_dir().join(format!("smooth-download-{}-{}.log", std::process::id(), util::now()));
        let mut log = Tail::default();
        File::create_new(&path).unwrap();
        fs::write(&path, "first\nsecond").unwrap();
        assert_eq!(log.read(&path).as_deref(), Some("first\n"));
        assert!(log.read(&path).is_none());
        fs::write(&path, "first\nsecond\n").unwrap();
        assert_eq!(log.read(&path).as_deref(), Some("second\n"));
        fs::write(&path, "new\n").unwrap();
        assert_eq!(log.read(&path).as_deref(), Some("new\n"));
        fs::remove_file(path).unwrap();
    }

    #[test]
    #[ignore = "read-only check against local launchers"]
    fn local_launchers() {
        let mut monitor = Monitor::default();
        let report = monitor.poll(vec![], 0, Browsers::default());
        assert!(report.notices.is_empty());
        println!("{} Steam manifests, {} active transfers", monitor.manifests.len(), report.active.len());
        assert!(steam::written(std::process::id()).is_some());
    }
}
