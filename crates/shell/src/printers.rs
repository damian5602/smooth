//! Printer polling, selection and connection settings.
use crate::app::{App, Tick};
use crate::jobs::Msg;
use crate::state::{Field, Page, What};
use crate::views::topic;
use smooth_compose::Bitmap;
use smooth_core::config::{Island, Printer, PrinterProtocol};
use smooth_core::edit::TextBox;
use smooth_core::i18n::tr;
use smooth_platform::{
    image::Pixels,
    util::thread,
    web::printer::{self, Phase, Report},
};
use std::collections::{HashMap, VecDeque};
use std::sync::Arc;
use std::time::Instant;

#[derive(Default, PartialEq, Eq, Clone, Copy)]
pub struct Mode {
    bar: bool,
    widget: bool,
    settings: bool,
    enabled: bool,
}
impl Mode {
    fn interval(self) -> Option<u64> {
        if self.widget {
            Some(5000)
        } else if self.enabled || self.settings {
            Some(30_000)
        } else {
            None
        }
    }
    fn refresh(self, old: Self) -> bool {
        self.widget && !old.widget || self.bar && !old.bar || self.settings && !old.settings || self.enabled && !old.enabled
    }
}

#[derive(Default)]
pub struct Monitor {
    pub mode: Mode,
    pub selected: usize,
    pub reports: HashMap<usize, Report>,
    pending: HashMap<usize, Instant>,
    active_jobs: HashMap<usize, String>,
    reached: HashMap<usize, u8>,
    pub temperatures: HashMap<usize, VecDeque<[Option<f64>; 2]>>,
    pub models: HashMap<usize, std::rc::Rc<Bitmap>>,
    pub(crate) notices: VecDeque<(usize, Phase, String)>,
    camera: Option<Instant>,
    checked: bool,
    pub image: Option<std::rc::Rc<Bitmap>>,
    pub confirm: bool,
    pub homing: Option<(usize, Instant)>,
    pub feedback: Option<(usize, &'static str)>,
    pub editing: Option<usize>,
    pub protocol: PrinterProtocol,
    devices: HashMap<usize, Arc<printer::Device>>,
    pub invalid: bool,
}

impl Monitor {
    pub fn connected(&self, count: usize) -> bool {
        self.reports.iter().any(|(&i, r)| i < count && !matches!(r.phase, Phase::Denied | Phase::Invalid | Phase::Offline))
    }
    /// Follow the running job on the bar without taking over an open preview.
    pub fn on_bar(&self) -> usize {
        self.reports
            .iter()
            .filter_map(|(&i, r)| {
                let priority = match r.phase {
                    Phase::Printing => 0,
                    Phase::Paused => 1,
                    Phase::Fault => 2,
                    _ => return None,
                };
                Some((priority, i != self.selected, i))
            })
            .min()
            .map_or(self.selected, |(_, _, i)| i)
    }

    pub fn accept(&mut self, i: usize, token: Instant, report: Report) -> bool {
        if self.pending.get(&i) != Some(&token) {
            return false;
        }
        self.pending.remove(&i);
        if let Some(pic) = &report.model.thumbnail {
            if !self.reports.get(&i).and_then(|old| old.model.thumbnail.as_ref()).is_some_and(|old| Arc::ptr_eq(old, pic)) {
                self.models.insert(i, Bitmap::new(pic.w, pic.h, pic.bgra.clone()));
            }
        } else {
            self.models.remove(&i);
        }
        let samples = self.temperatures.entry(i).or_default();
        samples.push_back([report.heat[0].actual, report.heat[1].actual]);
        if samples.len() > 60 {
            samples.pop_front();
        }
        match report.phase {
            Phase::Printing | Phase::Paused => {
                let fresh = self.active_jobs.get(&i).is_none_or(|old| !old.is_empty() && !report.detail.is_empty() && old != &report.detail);
                if fresh {
                    self.reached.remove(&i);
                }
                if let Some(v) = report.progress {
                    let step = ((v * 4.) as u8).min(3);
                    let prev = self.reached.entry(i).or_insert(step);
                    for level in (*prev + 1)..=step {
                        self.notices.push_back((i, Phase::Printing, format!("{} · {}%", report.detail, level * 25)));
                    }
                    *prev = step.max(*prev);
                }
                if !report.detail.is_empty() || !self.active_jobs.contains_key(&i) {
                    self.active_jobs.insert(i, report.detail.clone());
                }
            }
            Phase::Finished => {
                if let Some(file) = self.active_jobs.remove(&i) {
                    if file.is_empty() || report.detail.is_empty() || file == report.detail {
                        self.notices.push_back((i, Phase::Finished, if file.is_empty() { report.detail.clone() } else { file }));
                    }
                }
            }
            Phase::Fault => {
                if let Some(file) = self.active_jobs.remove(&i) {
                    let detail = if report.detail.is_empty() { file } else { report.detail.clone() };
                    self.notices.push_back((i, Phase::Fault, detail));
                }
            }
            Phase::Idle | Phase::Cancelled => {
                self.active_jobs.remove(&i);
            }
            // A missed poll doesn't end the job.
            Phase::Offline | Phase::Denied | Phase::Invalid | Phase::Busy => {}
        }
        if i == self.selected && !report.can_home {
            self.confirm = false;
        }
        self.reports.insert(i, report);
        true
    }
    pub fn select(&mut self, i: usize) {
        self.selected = i;
        self.confirm = false;
        self.feedback = None;
        self.clear_preview();
    }

    pub fn clear_preview(&mut self) {
        self.camera = None;
        self.checked = false;
        self.image = None;
    }
    pub fn frame(&mut self, i: usize, token: Instant, pixels: Option<Pixels>) -> bool {
        if self.camera != Some(token) || self.selected != i || !self.mode.widget {
            return false;
        }
        self.camera = None;
        self.checked = true;
        self.image = pixels.map(|p| Bitmap::new(p.w, p.h, p.bgra));
        true
    }
    pub fn label(&self, i: usize) -> &'static str {
        match self.reports.get(&i).map(|r| r.phase) {
            None => tr("Connecting…"),
            Some(Phase::Printing) => tr("Printing"),
            Some(Phase::Finished) => tr("Finished"),
            Some(Phase::Paused) => tr("Paused"),
            Some(Phase::Idle) => tr("Ready"),
            Some(Phase::Busy) => tr("Busy"),
            Some(Phase::Cancelled) => tr("Cancelled"),
            Some(Phase::Denied) => tr("Access denied"),
            Some(Phase::Offline) => tr("Not connected"),
            Some(Phase::Invalid) => tr("Connection failed"),
            Some(Phase::Fault) => tr("Stopped by an error"),
        }
    }
    pub fn failed(&self, i: usize) -> bool {
        self.reports.get(&i).is_some_and(|r| matches!(r.phase, Phase::Denied | Phase::Invalid | Phase::Offline | Phase::Fault))
    }
    pub fn busy(&self) -> bool {
        !self.checked && (self.camera.is_some() || self.pending.contains_key(&self.selected))
    }
}

impl App {
    pub fn printer_demand(&mut self, visible: bool) {
        let enabled = self.st.cfg.bar.order.contains(&Island::Printers);
        let mode = Mode {
            enabled,
            bar: visible && enabled,
            widget: self.panel() == Some(&What::Widget(Island::Printers)),
            settings: self.shown.settings.as_ref().is_some_and(|p| p.what == What::Settings(Page::Printers)),
        };
        let old = std::mem::replace(&mut self.st.printers.mode, mode);
        if !mode.widget {
            self.st.printers.confirm = false;
            self.st.printers.clear_preview();
        }
        if mode.interval().is_none() || self.st.cfg.bar.printers.is_empty() {
            self.st.printers.devices.clear();
            self.st.printers.pending.clear();
            self.cancel(Tick::Printers);
        } else if mode.refresh(old) {
            self.later(Tick::Printers, 0);
        } else if old.widget && !mode.widget {
            self.later(Tick::Printers, 30_000);
        }
    }

    pub fn poll_printers(&mut self) {
        let m = &mut self.st.printers;
        let Some(ms) = m.mode.interval() else { return };
        for (i, p) in self.st.cfg.bar.printers.iter().enumerate() {
            if m.pending.get(&i).is_some_and(|t| t.elapsed().as_secs() < 20) {
                continue;
            }
            let token = Instant::now();
            m.pending.insert(i, token);
            let link = self.link.clone();
            let device = m.devices.entry(i).or_insert_with(|| Arc::new(printer::Device::new(p.clone()))).clone();
            let preview = m.mode.widget && m.selected == i;
            thread("printer", move || link.send(Msg::Printer(i, token, device.poll(preview))));
        }
        self.dirty |= topic::PRINTERS;
        self.after(Tick::Printers, ms);
    }

    pub fn preview_printer(&mut self, i: usize, token: Instant) {
        let m = &mut self.st.printers;
        if !m.mode.widget || m.selected != i || m.camera.is_some_and(|t| t.elapsed().as_secs() < 20) {
            return;
        }
        let p = &self.st.cfg.bar.printers[i];
        if p.camera.is_empty() && matches!(m.reports[&i].phase, Phase::Offline | Phase::Denied | Phase::Invalid) {
            m.clear_preview();
            m.checked = true;
            return;
        }
        let Some(device) = m.devices.get(&i).cloned() else { return };
        let link = self.link.clone();
        m.camera = Some(token);
        thread("printer-camera", move || link.send(Msg::PrinterImage(i, token, device.camera())));
    }

    pub fn home_printer(&mut self, i: usize) {
        let m = &mut self.st.printers;
        if !m.mode.widget || !m.confirm || m.selected != i || m.homing.is_some() || !m.reports.get(&i).is_some_and(|r| r.can_home) {
            return;
        }
        let Some(p) = self.st.cfg.bar.printers.get(i).cloned() else { return };
        let token = Instant::now();
        m.confirm = false;
        m.homing = Some((i, token));
        self.dirty |= topic::PRINTERS;
        let link = self.link.clone();
        thread("printer-home", move || link.send(Msg::PrinterHome(i, token, printer::home(&p))));
    }

    pub fn edit_printer(&mut self, i: Option<usize>) {
        if matches!(self.st.field, Some(Field::PrinterName | Field::PrinterUrl | Field::PrinterUser | Field::PrinterKey | Field::PrinterCamera)) {
            self.set_field(None);
        }
        let p = i.and_then(|i| self.st.cfg.bar.printers.get(i)).cloned().unwrap_or_default();
        self.st.printers.editing = i;
        self.st.printers.protocol = p.protocol;
        self.st.printers.invalid = false;
        self.st.drafts.remove(&Field::PrinterKey);
        for (f, s) in [(Field::PrinterName, p.name), (Field::PrinterUrl, p.url), (Field::PrinterUser, p.user), (Field::PrinterCamera, p.camera)] {
            self.st.drafts.insert(f, TextBox::new(&s));
        }
        self.dirty |= topic::VIEW;
    }
    pub fn save_printer(&mut self) {
        let draft = |f| self.st.draft(f).trim().to_owned();
        let editing = self.st.printers.editing;
        let p = Printer {
            name: draft(Field::PrinterName),
            url: draft(Field::PrinterUrl),
            camera: draft(Field::PrinterCamera),
            protocol: self.st.printers.protocol,
            user: draft(Field::PrinterUser),
            ..Default::default()
        };
        let Some(mut p) = printer::configure(p, self.st.draft(Field::PrinterKey).trim()) else {
            self.st.printers.invalid = true;
            self.dirty |= topic::VIEW;
            return;
        };
        let list = &self.st.cfg.bar.printers;
        let i = editing.unwrap_or(list.len());
        if list.iter().enumerate().any(|(j, other)| j != i && other.url == p.url && !(p.protocol == PrinterProtocol::Repetier && other.protocol == p.protocol && other.user != p.user)) {
            self.st.printers.invalid = true;
            self.dirty |= topic::VIEW;
            return;
        }
        if let Some(old) = list.get(i).filter(|old| old.url == p.url && old.protocol == p.protocol && old.user == p.user && p.sealed.is_empty()) {
            p.sealed.clone_from(&old.sealed);
        }
        if p.protocol == PrinterProtocol::Bambu && p.sealed.is_empty() {
            self.st.printers.invalid = true;
            self.dirty |= topic::VIEW;
            return;
        }
        self.edit_printer(None);
        self.set(|c| {
            if let Some(existing) = c.bar.printers.get_mut(i) {
                *existing = p
            } else {
                if c.bar.printers.is_empty() && !c.bar.order.contains(&Island::Printers) {
                    c.bar.order.push(Island::Printers);
                }
                c.bar.printers.push(p);
            }
        });
        self.st.printers.selected = i;
        self.later(Tick::Printers, 0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn printer_cadence_and_reopening() {
        let hidden = Mode { enabled: true, ..Default::default() };
        let bar = Mode { bar: true, ..hidden };
        let open = Mode { widget: true, ..bar };
        assert_eq!(Mode::default().interval(), None);
        assert_eq!(bar.interval(), Some(30000));
        assert_eq!(open.interval(), Some(5000));
        assert!(bar.refresh(hidden) && open.refresh(bar));
        assert!(!open.refresh(open));
    }
    #[test]
    fn print_notices_are_once_per_observed_job_and_per_printer() {
        use Phase::*;
        let mut m = Monitor::default();
        let mut send = |i, phase, file: &str| {
            let token = Instant::now();
            m.pending.insert(i, token);
            assert!(m.accept(i, token, Report { model: Default::default(), phase, detail: file.into(), remaining: None, progress: None, heat: Default::default(), can_home: false }));
        };
        send(0, Finished, "old");
        send(0, Printing, "part");
        send(1, Paused, "lid");
        send(0, Offline, "");
        send(0, Busy, "");
        send(0, Finished, "");
        send(0, Finished, "part");
        send(1, Finished, "lid");
        send(0, Printing, "part");
        send(0, Finished, "part");
        for state in [Cancelled, Fault, Idle] {
            send(0, Printing, "part");
            send(0, state, "");
            send(0, Finished, "part");
        }
        send(1, Printing, "lid");
        send(1, Finished, "different");
        send(2, Fault, "old error");
        send(2, Printing, "gear");
        send(2, Denied, "");
        send(2, Fault, "heater");
        send(2, Offline, "");
        send(2, Fault, "heater");
        send(2, Finished, "gear");
        send(2, Paused, "gear");
        send(2, Fault, "heater");
        assert_eq!(
            m.notices,
            [(0, Finished, "part".into()), (1, Finished, "lid".into()), (0, Finished, "part".into()), (0, Fault, "part".into()), (2, Fault, "heater".into()), (2, Fault, "heater".into())]
        );
    }
    #[test]
    fn milestones_skip_old_values_and_survive_repeated_samples() {
        let mut m = Monitor::default();
        for v in [0.2, 0.25, 0.25, 0.76, 0.49, 0.78, 1.] {
            let time = Instant::now();
            m.pending.insert(0, time);
            m.accept(0, time, Report { phase: Phase::Printing, detail: "test".into(), remaining: None, progress: Some(v), model: Default::default(), heat: Default::default(), can_home: false });
        }
        assert_eq!(m.notices.iter().map(|n| &n.2).collect::<Vec<_>>(), ["test · 25%", "test · 50%", "test · 75%"]);
    }
    #[test]
    fn bar_follows_jobs_and_preserves_manual_selection() {
        use Phase::*;
        let mut m = Monitor::default();
        for (i, phase, expected) in
            [(0, Idle, 0), (1, Fault, 1), (3, Paused, 3), (2, Printing, 2), (1, Printing, 1), (0, Printing, 0), (0, Finished, 1), (1, Cancelled, 2), (2, Finished, 3), (3, Idle, 0)]
        {
            let token = Instant::now();
            m.pending.insert(i, token);
            assert!(m.accept(i, token, Report { model: Default::default(), phase, detail: String::new(), remaining: None, progress: None, heat: Default::default(), can_home: false }));
            assert_eq!(m.on_bar(), expected);
            assert_eq!(m.selected, 0);
        }
    }
    #[test]
    fn late_printer_replies_are_discarded() {
        let mut m = Monitor::default();
        let r = Report { model: Default::default(), phase: Phase::Printing, detail: String::new(), remaining: None, progress: Some(0.4), heat: Default::default(), can_home: false };
        let token = Instant::now();
        assert!(!m.accept(0, token, r.clone()));
        assert!(m.reports.is_empty());
        m.mode.widget = true;
        m.camera = Some(token);
        m.pending.insert(0, token);
        assert!(m.accept(0, token, r));
        assert!(m.pending.is_empty() && m.busy());
        assert!(m.connected(1));
        assert!(!m.connected(0));
        m.reports.get_mut(&0).unwrap().phase = Phase::Offline;
        assert!(!m.connected(1));
        m.clear_preview();
        assert!(!m.frame(0, token, None));
    }
}
