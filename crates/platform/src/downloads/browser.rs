//! Opt-in native messaging for the unpacked Chrome/Edge extension.
use super::*;
use serde_json::{json, Value};
use std::io::{self, Write};

pub const ORIGIN: &str = "chrome-extension://pkcicbhkbhbedlefjecingjlcgimmnah/";
const KEYS: [&str; 2] = [r"Software\Google\Chrome\NativeMessagingHosts\org.smooth.downloads", r"Software\Microsoft\Edge\NativeMessagingHosts\org.smooth.downloads"];
const BROWSERS: [&str; 2] = ["Chrome", "Edge"];

fn path(browser: &str) -> PathBuf {
    util::data_dir().join(format!("{browser}-downloads.json"))
}

pub fn configure(enable: bool) -> io::Result<PathBuf> {
    let dir = util::data_dir().join("browser");
    let host = util::data_dir().join("org.smooth.downloads.json");
    if enable {
        fs::create_dir_all(&dir)?;
        for (file, content) in [("manifest.json", include_str!("../../../../browser/manifest.json")), ("downloads.js", include_str!("../../../../browser/downloads.js"))] {
            smooth_core::store::write_atomic(&dir.join(file), content.as_bytes())?;
        }
        let manifest = json!({"name":"org.smooth.downloads","description":"Smooth Downloads","type":"stdio","path":std::env::current_exe()?,"allowed_origins":[ORIGIN]});
        smooth_core::store::write_atomic(&host, manifest.to_string().as_bytes())?;
        for key in KEYS {
            if util::reg_set_text(HKEY_CURRENT_USER, key, "", &host.to_string_lossy()).is_err() {
                let _ = configure(false);
                return Err(io::Error::other("Native messaging"));
            }
        }
    } else {
        for key in KEYS {
            if util::reg_text(HKEY_CURRENT_USER, key, "").is_some_and(|p| Path::new(&p) == host) {
                util::reg_delete(HKEY_CURRENT_USER, key, "");
            }
        }
        let _ = fs::remove_file(host);
        for b in BROWSERS {
            let _ = fs::remove_file(path(b));
        }
    }
    Ok(dir)
}

fn clean(value: &Value) -> Option<(&'static str, Value)> {
    let source = BROWSERS.into_iter().find(|&b| value["browser"] == b)?;
    let rows = value["rows"]
        .as_array()?
        .iter()
        .take(64)
        .filter_map(|row| {
            let name = row["name"].as_str()?.rsplit(['\\', '/']).next()?.chars().filter(|c| !c.is_control()).take(120).collect::<String>();
            if name.is_empty() {
                return None;
            }
            let end = match row["end"].as_str() {
                Some("complete") => "complete",
                Some("interrupted") => "interrupted",
                _ => "",
            };
            Some(json!({"name":name,"id":row["id"].as_u64()?,"done":row["done"].as_u64()?,"total":row["total"].as_u64()?,"speed":row["speed"].as_u64()?,"end":end}))
        })
        .collect::<Vec<_>>();
    Some((source, Value::Array(rows)))
}

pub fn host() -> io::Result<()> {
    let mut input = io::stdin().lock();
    let mut header = [0; 4];
    while input.read_exact(&mut header).is_ok() {
        let n = u32::from_le_bytes(header) as usize;
        if n > 128 * 1024 || !util::data_dir().join("org.smooth.downloads.json").is_file() {
            break;
        }
        let mut bytes = vec![0; n];
        input.read_exact(&mut bytes)?;
        if let Some((source, rows)) = serde_json::from_slice::<Value>(&bytes).ok().as_ref().and_then(clean) {
            smooth_core::store::write_atomic(&path(source), rows.to_string().as_bytes())?;
            let mut out = io::stdout().lock();
            out.write_all(b"\x02\0\0\0{}")?;
            out.flush()?;
        }
    }
    Ok(())
}

pub(super) fn read(t: &mut Transfers, enabled: bool) {
    for source in BROWSERS {
        let file = path(source);
        let fresh = enabled && fs::metadata(&file).is_ok_and(|m| m.len() <= 128 * 1024 && m.modified().ok().and_then(|d| d.elapsed().ok()).is_some_and(|d| d.as_secs() < 15));
        let rows: Vec<Value> = if fresh { fs::read(&file).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default() } else { vec![] };
        let mut ids = vec![];
        for r in &rows {
            let Some(id) = r["id"].as_u64().map(|n| n.to_string()) else { continue };
            match r["end"].as_str() {
                Some("complete") => t.end(source, &id, Some(false)),
                Some("interrupted") => t.end(source, &id, Some(true)),
                _ => {
                    let (Some(name), Some(done), Some(total)) = (r["name"].as_str(), r["done"].as_u64(), r["total"].as_u64()) else { continue };
                    let track = t.observe(source, &id, name, (total > 0).then(|| done as f64 / total as f64));
                    track.item.bytes = Some((done, total));
                    track.item.speed = r["speed"].as_u64();
                    ids.push(id);
                }
            }
        }
        t.active.retain(|(s, id), _| *s != source || id.ends_with(".crdownload") || ids.contains(id));
        if enabled && !fresh && file.is_file() && fs::metadata(&file).is_ok_and(|m| m.modified().ok().and_then(|d| d.elapsed().ok()).is_some_and(|d| d.as_secs() > 20)) {
            let _ = fs::remove_file(file);
        }
    }
}

#[test]
fn strips_paths_urls_and_unknown_clients() {
    let v = json!({"browser":"Chrome","rows":[{"id":1,"name":"C:\\Private\\file.zip","url":"https://example.org","done":1,"total":2,"speed":1}]});
    let (_, out) = clean(&v).unwrap();
    assert_eq!(out[0]["name"], "file.zip");
    assert!(out[0].get("url").is_none());
    assert!(clean(&json!({"browser":"../other","rows":[]})).is_none());
}
