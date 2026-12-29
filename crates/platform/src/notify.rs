//! Notifications that other apps show.
use crate::sqlite::Db;
use crate::Post;
use smooth_core::looks::{Asks, Looks};
use smooth_core::toast::{click, face, lines, Click, Face};
use std::collections::HashSet;
use std::ffi::CStr;
use std::fs::File;
use std::path::PathBuf;
use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
use std::time::{Duration, Instant, SystemTime};
use windows::core::*;
use windows::Win32::Foundation::WAIT_OBJECT_0;
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::Com::{CoAllowSetForegroundWindow, CoCreateInstance, CLSCTX_LOCAL_SERVER};
use windows::Win32::System::Threading::{WaitForSingleObject, INFINITE};
use windows::Win32::UI::Notifications::INotificationActivationCallback;
use windows::UI::Notifications::Management::*;
use windows::UI::Notifications::*;

#[derive(Clone, Debug, PartialEq)]
pub struct Note {
    pub id: u32,
    pub app: String,
    pub aumid: String,
    pub title: String,
    pub body: String,
    /// Seconds since 1970, UTC.
    pub at: i64,
    pub face: Option<Face>,
    pub click: Option<Click>,
}
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// Windows does not let us read them.
    Denied,
    /// Everything there is, and which of it is new.
    All(Vec<Note>, Vec<u32>),
}
#[derive(Clone, Copy, Debug)]
pub enum Cmd {
    Look,
    Remove(u32),
    Clear,
    /// Something may have been written.
    Changed,
    /// The end of it. Without this it goes on, even when nobody can ask for anything any more.
    Stop,
}

/// How long to wait before looking again when there is something to wait for, and when there is not.
const TURN: Duration = Duration::from_millis(1500);
const FOLLOW_UP: Duration = Duration::from_millis(150);

/// Windows counts tenths of a microsecond since 1601.
const SECOND: i64 = 10_000_000;
const EPOCH: i64 = 11_644_473_600;

/// The list that Windows itself keeps.
fn database() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join(r"Microsoft\Windows\Notifications\wpndatabase.db"))
}
type Stamp = (u64, SystemTime);
/// Changes whenever a notification comes or goes, and costs next to nothing to ask for. The time in the
/// folder lags behind, only an open file tells the real one.
fn stamp() -> Option<(Stamp, Option<Stamp>)> {
    let of = |p: PathBuf| {
        let m = File::open(p).ok()?.metadata().ok()?;
        Some((m.len(), m.modified().ok()?))
    };
    let db = database()?;
    // New entries go to a second file first, which is not always there.
    Some((of(db.clone())?, of(db.with_extension("db-wal"))))
}

/// Read them from the list that Windows itself keeps. Asking for it makes Windows write that list anew, many megabytes
/// when it is long, and the official way to the words of a notification brings some builds of Windows 11 down, along with
/// whoever asked, as soon as there are three of them. It also leaves out the pictures. `None` when the list cannot be
/// read or looks different than expected. `known` are those from the last time.
fn read(known: &[Note]) -> Option<Vec<Note>> {
    notes(&Db::open(&database()?)?, crate::util::now(), crate::privacy::boot() as i64, known)
}
fn notes(db: &Db, now: i64, booted: i64, known: &[Note]) -> Option<Vec<Note>> {
    // One that has run out stays there for a while. Some are only good until Windows starts anew.
    const ALL: &CStr = c"SELECT n.Id, n.Payload, h.PrimaryId, n.ArrivalTime, CASE WHEN n.ExpiresOnReboot IN (1, 'TRUE') THEN n.BootId END, n.Tag FROM Notification n JOIN NotificationHandler h ON h.RecordId = n.HandlerId WHERE n.Type = 'toast' AND (coalesce(n.ExpiryTime, 0) = 0 OR n.ExpiryTime > ?1)";
    let mut out = vec![];
    for row in db.rows(ALL, (now + EPOCH) * SECOND)? {
        let [id, xml, sender, at, boot, tag] = <[String; 6]>::try_from(row).ok()?;
        // The clock may have been set a little since then.
        if boot.parse::<i64>().is_ok_and(|b| b != 0 && b.saturating_add(300 * SECOND) < booted) {
            continue;
        }
        let mut lines = lines(&xml);
        let title = if lines.is_empty() { String::new() } else { lines.remove(0) };
        out.push(Note {
            id: id.parse().ok()?,
            app: known.iter().find(|n| n.aumid == sender).map_or_else(|| crate::apps::sender_name(&sender), |n| n.app.clone()),
            aumid: sender,
            title,
            body: lines.join("\n"),
            at: at.parse::<i64>().unwrap_or(0) / SECOND - EPOCH,
            face: face(&xml),
            click: click(&xml, &tag),
        });
    }
    Some(out)
}
/// The official way, in case the other one stops working.
fn ask(n: &UserNotification) -> Result<Note> {
    // Windows does not say who sent it when the program was not installed as a package.
    let info = n.AppInfo().ok();
    let mut lines = vec![];
    for b in n.Notification()?.Visual()?.Bindings()? {
        for t in b.GetTextElements()? {
            let t = t.Text()?.to_string();
            if !t.trim().is_empty() {
                lines.push(t.trim().to_string());
            }
        }
    }
    let title = if lines.is_empty() { String::new() } else { lines.remove(0) };
    Ok(Note {
        id: n.Id()?,
        app: info.as_ref().and_then(|i| i.DisplayInfo().ok()?.DisplayName().ok()).map(|s| s.to_string()).unwrap_or_default(),
        aumid: info.and_then(|i| i.AppUserModelId().ok()).map(|s| s.to_string()).unwrap_or_default(),
        title,
        body: lines.join("\n"),
        at: n.CreationTime()?.UniversalTime / SECOND - EPOCH,
        face: None,
        click: None,
    })
}

/// Only the original sender knows which chat belongs to a Windows notification tag.
pub fn click_electron(aumid: &str, words: &str) -> bool {
    let Some(class) = crate::apps::electron_listener(aumid) else { return false };
    unsafe {
        let Ok(who) = CoCreateInstance::<_, INotificationActivationCallback>(&class, None, CLSCTX_LOCAL_SERVER) else { return false };
        let _ = CoAllowSetForegroundWindow(&who, None);
        who.Activate(&HSTRING::from(aumid), &HSTRING::from(words), &[]).is_ok()
    }
}

/// Removing or clearing a notification through the listener does not always take: Windows keeps handing
/// the same ones back, so they would reappear. We remember the ids the user got rid of and leave them out
/// until Windows drops them for good. `present` are the ids it lists now.
fn still_gone(gone: &mut HashSet<u32>, present: &[u32]) {
    // Once Windows forgets one, so do we, so a later notification may reuse its id.
    gone.retain(|id| present.contains(id));
}

/// A signal wakes the reader early. The regular metadata check works even without a watcher.
fn watch(tx: Sender<Cmd>) {
    crate::util::thread("notifications-watch", move || unsafe {
        let what = FILE_NOTIFY_CHANGE_LAST_WRITE | FILE_NOTIFY_CHANGE_SIZE | FILE_NOTIFY_CHANGE_FILE_NAME;
        let Some(h) = database().and_then(|p| FindFirstChangeNotificationW(&HSTRING::from(p.parent()?.as_os_str()), false, what).ok()) else { return };
        while WaitForSingleObject(h, INFINITE) == WAIT_OBJECT_0 && FindNextChangeNotification(h).is_ok() && tx.send(Cmd::Changed).is_ok() {
            // One notification is dozens of writes within a second.
            std::thread::sleep(Duration::from_millis(80));
        }
        let _ = FindCloseChangeNotification(h);
    });
}

// A directory signal can precede the commit, even if the visible WAL timestamp never changes.
fn poll_delay(changed: bool, busy: Option<Duration>) -> Duration {
    if changed || busy.is_some_and(|elapsed| elapsed < TURN) {
        FOLLOW_UP
    } else {
        TURN
    }
}

pub fn start(post: Post<Event>) -> Sender<Cmd> {
    let (tx, rx) = channel();
    let _ = tx.send(Cmd::Look);
    watch(tx.clone());
    crate::util::thread("notifications", move || {
        let Ok(l) = UserNotificationListener::Current() else { return post(Event::Denied) };
        let allowed = |s: Result<UserNotificationListenerAccessStatus>| s.is_ok_and(|s| s == UserNotificationListenerAccessStatus::Allowed);
        let mut denied = !allowed(l.GetAccessStatus()) && !allowed(l.RequestAccessAsync().and_then(|a| a.join()));
        if denied {
            post(Event::Denied);
        }
        let mut last: Vec<Note> = vec![];
        // Since when it cannot be read, and when to ask Windows instead.
        let (mut late, mut asks): (Option<Instant>, _) = (None, Asks::default());
        let mut seen: Option<HashSet<u32>> = None;
        // The ones the user removed or cleared, kept out until Windows stops listing them.
        let mut gone: HashSet<u32> = HashSet::new();
        let mut looks = Looks::default();
        let mut follow_up = false;
        loop {
            let delay = poll_delay(follow_up, late.map(|at| at.elapsed()));
            let cmd = rx.recv_timeout(delay);
            if follow_up || cmd.is_ok() {
                looks.again();
            }
            follow_up = false;
            match cmd {
                Ok(Cmd::Remove(id)) => {
                    let _ = l.RemoveNotification(id);
                    gone.insert(id);
                }
                Ok(Cmd::Clear) => {
                    let _ = l.ClearNotifications();
                    gone.extend(last.iter().map(|n| n.id));
                }
                Ok(Cmd::Look) | Err(RecvTimeoutError::Timeout) => {}
                Ok(Cmd::Changed) => follow_up = true,
                Ok(Cmd::Stop) | Err(_) => break,
            }
            // Check both the database and its WAL every turn, even when Windows sends no signal.
            if !looks.due(stamp()) {
                continue;
            }
            let access = l.GetAccessStatus();
            if !allowed(access.clone()) {
                // It can be taken back at any time. No answer is not a no.
                if access.is_ok() && !std::mem::replace(&mut denied, true) {
                    post(Event::Denied);
                }
                looks.again();
                continue;
            }
            let (ids, mut now): (Vec<u32>, Vec<Note>) = match read(&last) {
                Some(v) => {
                    late = None;
                    (v.iter().map(|n| n.id).collect(), v)
                }
                // Windows may be busy with it.
                None if late.get_or_insert_with(Instant::now).elapsed() < TURN => {
                    looks.again();
                    continue;
                }
                None => {
                    let mark = stamp();
                    if asks.due(mark, Instant::now()) {
                        let list = l.GetNotificationsAsync(NotificationKinds::Toast).and_then(|a| a.join());
                        asks.asked(Instant::now(), list.is_ok());
                        // To see how it was left.
                        looks.again();
                        let Ok(list) = list else { continue };
                        ((&list).into_iter().filter_map(|n| n.Id().ok()).collect(), list.into_iter().filter_map(|n| ask(&n).ok()).collect())
                    } else if seen.is_some() {
                        if !asks.knows(&mark) {
                            looks.again();
                        }
                        // Still the same, except for what the user got rid of.
                        (last.iter().map(|n| n.id).chain(gone.iter().copied()).collect(), last.clone())
                    } else {
                        looks.again();
                        continue;
                    }
                }
            };
            still_gone(&mut gone, &ids);
            now.retain(|n| !n.title.is_empty() || !n.body.is_empty());
            // Leave out the ones the user got rid of, so a closed panel stays cleared.
            now.retain(|n| !gone.contains(&n.id));
            now.sort_by_key(|n| std::cmp::Reverse((n.at, n.id)));
            let ids: HashSet<u32> = now.iter().map(|n| n.id).collect();
            // What was there before we started is not news.
            let new = seen.as_ref().map_or(vec![], |s| ids.difference(s).copied().collect());
            seen = Some(ids);
            // Even if there is nothing, now that it may be read.
            if std::mem::take(&mut denied) || now != last {
                last = now.clone();
                post(Event::All(now, new));
            }
        }
    });
    tx
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn regular_checks_continue_between_signals_and_busy_reads_retry_early() {
        assert_eq!(poll_delay(true, None), FOLLOW_UP);
        assert_eq!(poll_delay(false, Some(Duration::ZERO)), FOLLOW_UP);
        assert_eq!(poll_delay(false, Some(TURN)), TURN);
        assert_eq!(poll_delay(false, None), Duration::from_millis(1500));
    }

    #[test]
    fn only_current_toasts_are_read() {
        let db = Db::open(std::path::Path::new(":memory:")).unwrap();
        assert!(notes(&db, 0, 0, &[]).is_none(), "a list that looks different is not an empty one");
        for sql in [
            c"CREATE TEMP TABLE NotificationHandler (RecordId, PrimaryId)",
            c"CREATE TEMP TABLE Notification (Id, HandlerId, Type, Payload, ExpiryTime, ArrivalTime, ExpiresOnReboot, BootId, Tag)",
            c"INSERT INTO NotificationHandler VALUES (1, 'Some.App')",
            c"INSERT INTO Notification SELECT column1, 1, column2, '<toast><visual><binding><text>Hi</text><text>there</text></binding></visual></toast>', (column3 + 11644473600) * 10000000, (900 + 11644473600) * 10000000, column4, column5 * 10000000, CASE WHEN column1 = 3 THEN 'chat-7' END
              FROM (VALUES (1, 'toast', 1001, 0, 100), (2, 'toast', 1000, 0, 500), (3, 'toast', -11644473600, 1, 500), (4, 'toast', NULL, 'TRUE', 0), (5, 'badge', 1001, 0, 500),
                            (6, 'toast', NULL, 1, 100), (7, 'toast', NULL, 'TRUE', 100), (8, 'toast', NULL, 1, 450))",
        ] {
            db.rows(sql, 0).unwrap();
        }
        let known = Note { id: 9, app: "Some app".into(), aumid: "Some.App".into(), title: String::new(), body: String::new(), at: 0, face: None, click: None };
        let all = notes(&db, 1000, 500 * SECOND, std::slice::from_ref(&known)).unwrap();
        assert_eq!(all.iter().map(|n| n.id).collect::<Vec<_>>(), [1, 3, 4, 8], "2 has run out, 5 is no toast, 6 and 7 are from before the restart");
        assert_eq!(all[1].click, Some(Click::Electron("type=click&tag=chat-7".into())));
        assert_eq!(all[0], Note { id: 1, title: "Hi".into(), body: "there".into(), at: 900, ..known });
    }

    #[test]
    fn cleared_notifications_stay_gone_until_windows_drops_them() {
        // The user cleared while 1, 2 and 3 were listed.
        let mut gone = HashSet::from([1, 2, 3]);
        // Windows keeps handing the same ones back: still left out, so the reopened panel is empty.
        still_gone(&mut gone, &[3, 2, 1]);
        assert_eq!(gone, HashSet::from([1, 2, 3]));
        // Windows finally drops 2: forgotten, the other two stay out.
        still_gone(&mut gone, &[1, 3]);
        assert_eq!(gone, HashSet::from([1, 3]));
        // A genuinely new notification is not held back.
        still_gone(&mut gone, &[1, 3, 4]);
        assert!(!gone.contains(&4));
        // Once they all leave, nothing is remembered and an id may be reused.
        still_gone(&mut gone, &[]);
        assert!(gone.is_empty());
    }

    #[test]
    fn one_removed_notification_does_not_come_back() {
        // The user dismissed 7 while 7 and 8 were listed.
        let mut gone = HashSet::from([7]);
        still_gone(&mut gone, &[7, 8]);
        assert!(gone.contains(&7), "held back while Windows still lists it");
        still_gone(&mut gone, &[8]);
        assert!(gone.is_empty(), "forgotten once Windows drops it");
    }
}
