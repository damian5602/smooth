//! Home Assistant setup lives only for the lifetime of the settings subpage.
use crate::{
    app::App,
    jobs::Msg,
    state::{Field, Page, What},
    views::topic,
};
use smooth_core::i18n::tr;
use smooth_core::{config::Island, edit::TextBox};
use smooth_platform::{
    util,
    web::assistant::{self, Entity, Error, Light, Session, Target},
};
use std::sync::{Arc, Weak};

#[derive(Clone)]
pub enum Action {
    Start,
    Scan,
    Choose(String),
    AllowHttp,
    Advanced,
    Login,
    Existing,
    Manual,
    Toggle(String),
    Move(usize, usize),
    Edit,
    Light(String),
    EntityPage(usize),
    Save,
    Remove,
}

#[derive(Default)]
pub struct Setup {
    pub servers: Vec<(String, String)>,
    pub scanning: bool,
    pub browser: bool,
    pub chosen: bool,
    pub job: Option<Arc<()>>,
    pub http: bool,
    pub advanced: bool,
    pub error: Option<Error>,
    pub session: Option<Session>,
    pub entities: Vec<Entity>,
    pub page: usize,
}

pub enum Outcome {
    Servers(Vec<(String, String)>),
    Catalog(Session, Vec<Entity>),
    Saved(Session, Vec<Entity>),
}

pub fn label(e: &Entity, light: Option<Light>) -> String {
    if let Some(l) = light {
        if let Some(p) = l.percent {
            return format!("{p}%");
        }
        return if l.on { tr("On") } else { tr("Off") }.to_owned();
    }
    match e.value.as_str() {
        "unavailable" | "unknown" => tr("Not available").into(),
        "on" => tr("On").into(),
        "off" => tr("Off").into(),
        _ => e.value.clone(),
    }
}

#[derive(Default)]
pub struct Controls {
    pending: std::collections::BTreeMap<String, Target>,
    active: Option<(String, Target)>,
    wheel: (String, i32),
}

impl Controls {
    pub fn preview(&self, entity: &Entity) -> Option<Light> {
        let mut light = entity.light?;
        if let Some(target) = self.pending.get(&entity.id).or_else(|| self.active.as_ref().filter(|(id, _)| id == &entity.id).map(|(_, target)| target)) {
            light.apply(*target);
        }
        Some(light)
    }

    fn queue(&mut self, entity: &Entity, wheel: Option<i32>) -> bool {
        let Some(light) = self.preview(entity) else { return false };
        let target = if let Some(delta) = wheel {
            if !light.dimmable {
                return false;
            }
            if self.wheel.0 != entity.id {
                self.wheel = (entity.id.clone(), 0);
            }
            self.wheel.1 += delta;
            let steps = self.wheel.1 / 120;
            self.wheel.1 %= 120;
            if steps == 0 {
                return false;
            }
            let before = if light.on { light.percent.unwrap_or(100) } else { 0 };
            let level = (i32::from(before) + steps * 5).clamp(0, 100) as u8;
            if level == before {
                return false;
            }
            if level == 0 {
                Target::Off
            } else {
                Target::Level(level)
            }
        } else {
            self.wheel = Default::default();
            if light.on {
                Target::Off
            } else {
                Target::On
            }
        };
        self.pending.insert(entity.id.clone(), target);
        true
    }

    pub fn next_command(&mut self) -> Option<(String, Target)> {
        self.active = self.pending.pop_first();
        self.active.clone()
    }
    pub fn waiting(&self) -> bool {
        !self.pending.is_empty()
    }
}

impl App {
    pub fn ha_light(&mut self, id: &str, wheel: Option<i32>) {
        let Some(entity) = self.st.assistant.iter().flatten().find(|e| e.id == id) else { return };
        if self.st.lights.queue(entity, wheel) {
            self.dirty |= topic::GITHUB;
            self.later(crate::app::Tick::Assistant, if wheel.is_some() { 110 } else { 0 });
        }
    }

    pub fn light_result(&mut self, token: std::time::Instant, session: Session, result: Result<(), Error>) {
        if self.st.ha_query != Some(token) {
            return;
        }
        self.st.ha_query = None;
        self.st.ha_session = Some(session);
        if let Some((id, target)) = self.st.lights.active.take() {
            if let Err(error) = result {
                self.say("Home Assistant", if error == Error::Denied { tr("Access denied") } else { tr("That did not work") });
            } else if let Some(light) = self.st.assistant.iter_mut().flatten().find(|e| e.id == id).and_then(|e| e.light.as_mut()) {
                light.apply(target);
            }
        }
        self.dirty |= topic::GITHUB | topic::VIEW;
        self.later(crate::app::Tick::Assistant, if self.st.lights.waiting() { 0 } else { 750 });
    }
}

impl Setup {
    fn reorder(&mut self, i: usize, j: usize) {
        let Some(session) = &mut self.session else { return };
        let mut ids = session.account().entities.clone();
        if i < ids.len() && j < ids.len() {
            ids.swap(i, j);
            session.select(ids);
        }
    }
    fn toggle(&mut self, id: String) {
        let Some(session) = &mut self.session else { return };
        let mut selected = session.account().entities.clone();
        if selected.contains(&id) {
            selected.retain(|v| *v != id);
        } else if selected.len() < 6 && self.entities.iter().any(|e| e.id == id) {
            selected.push(id);
        }
        session.select(selected);
    }
}

impl App {
    pub fn ha_clear(&mut self) {
        self.st.ha = Setup::default();
        for field in [Field::HaSearch, Field::HaToken, Field::HaUrl, Field::HaIds] {
            self.st.drafts.remove(&field);
        }
    }

    pub fn ha_action(&mut self, action: Action) {
        self.set_field(None);
        self.dirty |= topic::VIEW;
        use Action::*;
        match action {
            Start => {
                self.ha_clear();
                if let Some(a) = &self.st.cfg.feeds.assistant {
                    self.st.drafts.insert(Field::HaUrl, TextBox::new(&a.url));
                    self.st.drafts.insert(Field::HaIds, TextBox::new(&a.entities.join(", ")));
                }
                if self.st.cfg.feeds.assistant.is_none() {
                    self.ha_action(Scan);
                }
            }
            Scan => {
                self.st.ha.scanning = true;
                self.ha_run(|_| assistant::discover().map(Outcome::Servers));
            }
            Choose(url) => {
                let Some(url) = assistant::address(&url) else {
                    self.st.ha.error = Some(Error::Failed);
                    return;
                };
                self.st.ha.chosen = true;
                self.st.ha.job = None;
                self.st.ha.scanning = false;
                if self.st.cfg.feeds.assistant.as_ref().is_none_or(|a| a.url != url) {
                    self.st.drafts.remove(&Field::HaIds);
                }
                self.st.ha.http = false;
                self.st.ha.error = None;
                self.st.drafts.remove(&Field::HaToken);
                self.st.drafts.insert(Field::HaUrl, TextBox::new(&url));
            }
            AllowHttp => self.st.ha.http ^= true,
            Advanced => {
                self.st.ha.advanced ^= true;
                self.st.drafts.remove(&Field::HaToken);
            }
            Login | Existing | Manual => {
                let st = &self.st;
                if st.ha.job.is_some() && !st.ha.scanning {
                    return;
                }
                let Some(url) = assistant::address(st.draft(Field::HaUrl)) else {
                    self.st.ha.error = Some(Error::Failed);
                    return;
                };
                if url.starts_with("http://") && !st.ha.http {
                    return;
                }
                let old = st.cfg.feeds.assistant.as_ref().filter(|a| a.url == url);
                let ids = old.map(|a| a.entities.clone()).unwrap_or_default();
                let manual = matches!(action, Manual);
                let account = if matches!(action, Login) {
                    None
                } else {
                    let Some(a) = assistant::configure(&url, if manual { st.draft(Field::HaIds) } else { "" }, if manual { st.draft(Field::HaToken).trim() } else { "" }, old) else {
                        self.st.ha.error = Some(Error::Failed);
                        return;
                    };
                    Some(a)
                };
                self.st.drafts.remove(&Field::HaToken);
                self.st.ha.scanning = false;
                self.st.ha.browser = account.is_none();
                self.ha_run(move |job| {
                    let mut session = match account {
                        Some(a) => Session::new(a),
                        None => assistant::login(&url, || job.upgrade().is_none(), util::open)?,
                    };
                    if job.upgrade().is_none() {
                        return Err(Error::Timeout);
                    }
                    if manual && !session.account().entities.is_empty() {
                        let rows = session.states()?;
                        return Ok(Outcome::Saved(session, rows));
                    }
                    let catalog = session.catalog()?;
                    session.select(ids);
                    Ok(Outcome::Catalog(session, catalog))
                });
            }
            Toggle(id) => self.st.ha.toggle(id),
            Move(i, j) => self.st.ha.reorder(i, j),
            Light(id) => self.ha_light(&id, None),
            Edit => {
                if self.shown.settings.as_ref().is_none_or(|p| p.what != What::Settings(Page::Assistant)) {
                    self.open(What::Settings(Page::Assistant), None, None);
                }
                let Some(account) = self.st.cfg.feeds.assistant.clone() else { return };
                self.ha_clear();
                self.st.drafts.insert(Field::HaUrl, TextBox::new(&account.url));
                self.st.ha.http = account.url.starts_with("http://");
                self.ha_action(Existing);
            }
            EntityPage(n) => self.st.ha.page = n,
            Save => {
                self.st.ha.browser = false;
                if self.st.ha.job.is_some() {
                    return;
                }
                let Some(mut session) = self.st.ha.session.clone() else { return };
                self.ha_run(move |_| {
                    let rows = session.states()?;
                    Ok(Outcome::Saved(session, rows))
                });
            }
            Remove => {
                if let Some(account) = self.st.cfg.feeds.assistant.clone() {
                    util::thread("ha-logout", move || assistant::revoke(&account));
                }
                self.set(|c| {
                    c.feeds.assistant = None;
                    c.bar.order.retain(|i| *i != Island::Assistant);
                });
                self.ha_action(Start);
            }
        }
    }

    fn ha_run(&mut self, task: impl FnOnce(&Weak<()>) -> Result<Outcome, Error> + Send + 'static) {
        let owner = Arc::new(());
        let job = Arc::downgrade(&owner);
        self.st.ha.job = Some(owner);
        self.st.ha.error = None;
        let link = self.link.clone();
        util::thread("ha-setup", move || {
            let result = task(&job);
            link.send(Msg::HaSetup(job, result));
        });
    }

    pub fn ha_result(&mut self, job: Weak<()>, result: Result<Outcome, Error>) {
        if job.upgrade().is_none() {
            return;
        }
        self.st.ha.job = None;
        self.st.ha.scanning = false;
        self.dirty |= topic::VIEW;
        match result {
            Err(e) => self.st.ha.error = Some(e),
            Ok(Outcome::Servers(servers)) => self.st.ha.servers = servers,
            Ok(Outcome::Catalog(session, entities)) => {
                self.st.ha.session = Some(session);
                self.st.ha.entities = entities;
            }
            Ok(Outcome::Saved(session, rows)) => {
                if let Some(old) = self.st.cfg.feeds.assistant.clone().filter(|a| a.token != session.account().token) {
                    util::thread("ha-logout", move || assistant::revoke(&old));
                }
                self.set(|c| {
                    c.feeds.assistant = Some(session.account().clone());
                    if !c.bar.order.contains(&Island::Assistant) {
                        c.bar.order.push(Island::Assistant);
                    }
                });
                self.st.ha_query = None;
                self.st.lights = Default::default();
                self.st.ha_session = Some(session);
                self.st.assistant = Some(rows);
                self.dirty |= topic::GITHUB;
                self.open(What::Settings(Page::Feeds), None, None);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn wheel_combines_steps_and_keeps_lights_separate() {
        let mut controls = Controls::default();
        let lamp = |id: &str, dim| Entity { id: id.into(), light: Some(Light { on: false, dimmable: dim, percent: None }), ..Default::default() };
        let desk = lamp("light.desk", true);
        let hall = lamp("light.hall", false);
        assert!(!controls.queue(&hall, Some(120)));
        assert!(!controls.queue(&desk, Some(60)));
        assert!(controls.queue(&desk, Some(60)));
        assert!(controls.queue(&desk, Some(240)));
        assert_eq!(controls.next_command(), Some((desk.id.clone(), Target::Level(15))));
        assert!(controls.queue(&desk, Some(-120)));
        assert_eq!(controls.preview(&desk).unwrap().percent, Some(10));
        assert!(controls.queue(&hall, None));
        assert!(controls.queue(&desk, Some(3600)));
        assert_eq!(controls.preview(&desk).unwrap().percent, Some(100));
        assert!(controls.queue(&desk, Some(-2400)));
        assert_eq!(controls.next_command(), Some((desk.id.clone(), Target::Off)));
        assert_eq!(controls.next_command(), Some((hall.id, Target::On)));
        assert!(!controls.waiting());
    }

    #[test]
    fn selection_is_ordered_limited_and_reversible() {
        let mut setup = Setup {
            session: Some(Session::new(smooth_core::config::Assistant { url: "https://example.org".into(), entities: vec![], token: vec![] })),
            entities: (0..7).map(|i| Entity { id: format!("sensor.room{i}"), name: String::new(), value: String::new(), light: None }).collect(),
            ..Default::default()
        };
        setup.toggle("sensor.other".into());
        for i in 0..7 {
            setup.toggle(format!("sensor.room{i}"));
        }
        assert_eq!(setup.session.as_ref().unwrap().account().entities.len(), 6);
        setup.reorder(0, 1);
        assert_eq!(setup.session.as_ref().unwrap().account().entities[0], "sensor.room1");
        setup.toggle("sensor.room0".into());
        setup.toggle("sensor.room6".into());
        assert_eq!(setup.session.unwrap().account().entities, ["sensor.room1", "sensor.room2", "sensor.room3", "sensor.room4", "sensor.room5", "sensor.room6"]);
    }
}
