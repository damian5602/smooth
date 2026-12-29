//! Notification counts for clients that do not put a number in the window title.
use smooth_platform::notify::Note;
use std::hash::{DefaultHasher, Hash, Hasher};

pub fn client(id: &str) -> Option<&'static str> {
    let name = id.rsplit(['\\', '/']).next()?;
    if smooth_core::tasks::rustcord_update(name) {
        return Some("RustCord");
    }
    let name = match name.rsplit_once('.') {
        Some((stem, ext)) if ext.eq_ignore_ascii_case("exe") || ext.eq_ignore_ascii_case("lnk") => stem,
        _ => name,
    };
    for (app, aumid) in
        [("Discord", "com.squirrel.Discord.Discord"), ("DiscordCanary", "com.squirrel.DiscordCanary.DiscordCanary"), ("DiscordPTB", "com.squirrel.DiscordPTB.DiscordPTB"), ("RustCord", "RustCord")]
    {
        if name.eq_ignore_ascii_case(app) || name.eq_ignore_ascii_case(aumid) {
            return Some(app);
        }
    }
    None
}

struct Alert {
    client: &'static str,
    id: u32,
    at: i64,
    fingerprint: u64,
}

impl Alert {
    fn from(note: &Note) -> Option<Self> {
        let client = client(&note.aumid).or_else(|| client(&note.app))?;
        let mut hash = DefaultHasher::new();
        (note.title.trim(), note.body.trim()).hash(&mut hash);
        Some(Self { client, id: note.id, at: note.at, fingerprint: hash.finish() })
    }

    fn matches(&self, other: &Self) -> bool {
        self.client == other.client && self.fingerprint == other.fingerprint && self.at.abs_diff(other.at) <= 4
    }
}

#[derive(Default)]
pub struct Badges(Vec<Alert>);

impl Badges {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn count(&self, client: &str) -> Option<u32> {
        let n = self.0.iter().filter(|a| a.client == client).count();
        (n > 0).then_some(n as u32)
    }

    // A balloon has no Windows id. Pair it with its toast whichever arrives first.
    fn add(&mut self, alert: Alert) -> bool {
        if alert.id != 0 {
            self.0.retain(|a| a.id != alert.id);
        }
        if let Some(old) = self.0.iter_mut().find(|a| (a.id == 0 || alert.id == 0) && a.matches(&alert)) {
            if alert.id != 0 {
                *old = alert;
            }
            return false;
        }
        if alert.id == 0 && self.0.iter().filter(|a| a.id == 0 && a.client == alert.client).count() >= 100 {
            // The bar stops at 99+. Keep the latest balloons for matching.
            if let Some(i) = self.0.iter().position(|a| a.id == 0 && a.client == alert.client) {
                self.0.remove(i);
            }
        }
        self.0.push(alert);
        true
    }

    pub fn balloon(&mut self, n: &Note) -> bool {
        Alert::from(n).is_some_and(|a| self.add(a))
    }

    pub fn sync(&mut self, old: &[Note], notes: &[Note], new: &mut Vec<u32>) {
        self.0.retain(|a| a.id == 0 || notes.iter().any(|n| n.id == a.id));
        for n in notes {
            let Some(alert) = Alert::from(n) else { continue };
            // Grouped chat notifications may replace an existing Windows id.
            if let Some(o) = old.iter().find(|o| o.id == n.id) {
                if o.at == n.at && o.aumid == n.aumid && o.title == n.title && o.body == n.body {
                    continue;
                }
                new.push(n.id);
            }
            if !self.add(alert) {
                new.retain(|id| *id != n.id);
            }
        }
    }

    pub fn dismiss(&mut self, n: &Note) {
        if n.id != 0 {
            self.0.retain(|a| a.id != n.id);
        } else if let Some(alert) = Alert::from(n) {
            self.0.retain(|a| !a.matches(&alert));
        }
    }

    pub fn opened(&mut self, app: &str) {
        if let Some(client) = client(app) {
            self.0.retain(|a| a.client != client);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn note(id: u32, sender: &str, body: &str) -> Note {
        Note { id, app: String::new(), aumid: sender.into(), title: "Test".into(), body: body.into(), at: 123, face: None, click: None }
    }

    #[test]
    fn opening_one_client_clears_only_its_badge_and_a_grouped_replacement_is_new() {
        let mut badges = Badges::default();
        let mut new = vec![];
        let old = [note(1, "com.squirrel.Discord.Discord", "Hi"), note(2, "Discord", "Hi"), note(3, "RustCord", "Hi")];
        badges.sync(&[], &old, &mut new);
        assert!(new.is_empty(), "existing notifications are not announced at startup");
        assert_eq!(badges.count("Discord"), Some(2));
        badges.opened(r"C:\Discord\app-1\Discord.exe");
        badges.sync(&old, &old, &mut new);
        assert_eq!(badges.count("Discord"), None);
        assert_eq!(badges.count("RustCord"), Some(1));
        let mut updated = old.clone();
        updated[0].body = "Next".into();
        badges.sync(&old, &updated, &mut new);
        assert_eq!(new, [1]);
        assert_eq!(badges.count("Discord"), Some(1));
        badges.dismiss(&updated[0]);
        badges.opened("rustcord.old2");
        assert!(badges.is_empty());
    }

    #[test]
    fn tray_and_windows_count_once_in_either_order() {
        let mut badges = Badges::default();
        let balloon = note(0, r"C:\Apps\rustcord.old", "hello");
        let list = [note(7, "RustCord.exe", "hello")];
        let mut new = vec![7];
        assert!(badges.balloon(&balloon));
        badges.sync(&[], &list, &mut new);
        assert!(new.is_empty());
        assert_eq!(badges.count("RustCord"), Some(1));
        badges.sync(&list, &[], &mut new);
        assert!(badges.is_empty());
        badges.sync(&[], &list, &mut new);
        assert!(!badges.balloon(&balloon));
        assert_eq!(badges.count("RustCord"), Some(1));
        badges.dismiss(&balloon);
        assert!(badges.is_empty());
    }
}
