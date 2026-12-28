//! State shared by the TUI and the GUI: one background action, its log, and periodic status.
use crate::about;
use crate::ai::{self, Model};
use crate::assistant::{self, Assistant, Call};
use crate::config::Config;
use crate::images::{self, Images};
use crate::offers::Offers;
use crate::ops::{self, Action, Status};
use crate::plan::{self, Facts, Plan};
use crate::run::{Runner, Sink};
use crate::settings::Form;
use crate::tools::{self, ToolInfo};
use crate::update::{self, Release};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

const STATUS_INTERVAL: Duration = Duration::from_secs(15);
const UPDATE_INTERVAL: Duration = Duration::from_secs(60 * 60);
const MAX_LOG: usize = 5000;

enum Event {
    Line(String),
    Done(Action, Result<(), String>),
    Status(Result<Status, String>),
    Images(Result<Images, String>),
    Tools(Result<Vec<ToolInfo>, String>),
    Offers(Offers),
    Models(Source, Result<Vec<Model>, String>),
    /// Whether the user asked for it, and the newer version if there is one.
    Update(bool, Result<Option<Release>, String>),
    Stars(Option<u64>),
    /// With the number of the request, as a later one makes it useless.
    Facts(usize, Result<Facts, String>),
}

/// Provider of the assistant, address and key: what decides which models there are.
type Source = [String; 3];

pub struct Session {
    config_path: Option<PathBuf>,
    pub log: Vec<String>,
    pub running: Option<Action>,
    pub status: Option<Result<Status, String>>,
    /// `None` until first asked for with `load_images`.
    pub images: Option<Result<Images, String>>,
    pub images_loading: bool,
    /// `None` until first asked for with `load_tools`.
    pub tools: Option<Result<Vec<ToolInfo>, String>>,
    tools_loading: bool,
    /// `None` until read, see `load_offers`.
    pub offers: Option<Offers>,
    offers_loading: bool,
    /// Models of the assistant, and with what they were read.
    models: Option<(Source, Result<Vec<Model>, String>)>,
    models_loading: Option<Source>,
    /// Result of the last check for a new version of mkctl, `None` before the first one.
    pub update: Option<Result<Option<Release>, String>>,
    pub update_checking: bool,
    /// On GitHub, `None` until read.
    pub stars: Option<u64>,
    stars_loading: bool,
    /// A new version was installed, this process is still the old one.
    pub updated: bool,
    update_at: Option<Instant>,
    pub assistant: Assistant,
    /// Settings were saved outside of the form that is open.
    pub settings_changed: bool,
    facts: Option<Result<Facts, String>>,
    facts_id: usize,
    status_pending: bool,
    status_at: Option<Instant>,
    tx: Sender<Event>,
    rx: Receiver<Event>,
}

fn form_source(form: &Form) -> Source {
    ["ai_provider", "ai_url", "ai_key"].map(|key| form.values[key].clone())
}

impl Session {
    pub fn new(config_path: Option<PathBuf>) -> Self {
        let (tx, rx) = channel();
        let assistant = Assistant::new(config_path.clone(), "pkexec");
        Self { assistant, settings_changed: false, config_path, log: vec![], running: None, status: None, images: None, images_loading: false, tools: None, tools_loading: false, offers: None, offers_loading: false, models: None, models_loading: None, update: None, update_checking: false, stars: None, stars_loading: false, updated: false, update_at: None, facts: None, facts_id: 0, status_pending: false, status_at: None, tx, rx }
    }

    /// Read again for every use, so edits apply without a restart.
    fn config(&self) -> Result<Config, String> {
        Config::load(self.config_path.as_deref()).map_err(|e| format!("{e:#}"))
    }

    /// A settings form filled from the saved config.
    pub fn form(&self) -> Result<Form, String> {
        self.config().map(Form::new)
    }

    pub fn save_path(&self) -> Result<PathBuf, String> {
        Config::save_path(self.config_path.as_deref()).map_err(|e| format!("{e:#}"))
    }

    /// Saves the form and refills it from what was written.
    pub fn save(&mut self, form: &mut Form) -> Result<String, String> {
        let path = self.save_path()?;
        let cfg = form.to_config().map_err(|e| format!("{e:#}"))?;
        cfg.save(&path).map_err(|e| format!("{e:#}"))?;
        if form.is_changed("github_token") {
            crate::github::set_token(&cfg.github_token);
            self.with_new_token();
        }
        // Switched on just now: do not wait for the next hour.
        if self.update.is_none() {
            self.update_at = None;
        }
        *form = Form::new(cfg);
        self.status_at = None;
        Ok(format!("Saved to {}", crate::tools::short(&path)))
    }

    /// The question to ask before `action`, if it needs one.
    pub fn confirmation(&self, action: &Action) -> Option<String> {
        action.confirmation(&self.config().ok()?)
    }

    pub fn load_images(&mut self) {
        if self.images_loading {
            return;
        }
        self.images_loading = true;
        let (tx, cfg) = (self.tx.clone(), self.config());
        std::thread::spawn(move || {
            let list = cfg.map(|c| images::list(&c));
            let _ = tx.send(Event::Images(list));
        });
    }

    pub fn load_tools(&mut self) {
        if self.tools_loading {
            return;
        }
        self.tools_loading = true;
        let (tx, cfg) = (self.tx.clone(), self.config());
        std::thread::spawn(move || {
            let _ = tx.send(Event::Tools(cfg.map(|c| tools::read(&c))));
        });
    }

    /// Reads what a new cluster can be made of, unless it is known. Call whenever the settings are shown.
    pub fn load_offers(&mut self) {
        if self.offers_loading || self.offers.is_some() {
            return;
        }
        self.offers_loading = true;
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(Event::Offers(Offers::read()));
        });
    }

    /// The models for the provider in the form, `None` until they are read.
    pub fn models(&self, form: &Form) -> Option<&Result<Vec<Model>, String>> {
        self.models.as_ref().filter(|(source, _)| *source == form_source(form)).map(|(_, models)| models)
    }

    #[cfg(test)]
    pub fn set_models(&mut self, form: &Form, models: Result<Vec<Model>, String>) {
        self.models = Some((form_source(form), models));
    }

    pub fn models_loading(&self, form: &Form) -> bool {
        self.models_loading.as_ref() == Some(&form_source(form))
    }

    /// Reads the models for what is in the form, saved or not. It sends the key to the address there.
    pub fn load_models(&mut self, form: &Form) {
        if self.models_loading(form) {
            return;
        }
        let source = form_source(form);
        let cfg = form.to_config().map_err(|e| format!("{e:#}"));
        self.models = None;
        self.models_loading = Some(source.clone());
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let models = cfg.and_then(|cfg| ai::models(&cfg).map_err(|e| format!("{e:#}")));
            let _ = tx.send(Event::Models(source, models));
        });
    }

    /// Reads the models without being asked, unless that could send the key to an address that is only half typed or
    /// belongs to another provider.
    pub fn offer_models(&mut self, form: &Form) {
        let local = ["claude", "codex"].contains(&form.values["ai_provider"].as_str());
        let saved = !["ai_provider", "ai_url", "ai_key"].iter().any(|key| form.is_changed(key));
        if (local || saved) && self.models(form).is_none() {
            self.load_models(form);
        }
    }

    /// Asks again what GitHub may have refused before.
    fn with_new_token(&mut self) {
        self.retry_offers();
        if self.tools.is_some() {
            self.load_tools();
        }
        if matches!(self.update, Some(Err(_))) {
            self.check_update(false);
        }
    }

    /// Tries again what could not be read, for when the settings are opened.
    pub fn retry_offers(&mut self) {
        self.offers.take_if(|o| o.failed());
    }

    /// Looks for a new version of mkctl. What the user did not ask for stays out of the output.
    pub fn check_update(&mut self, asked: bool) {
        if self.update_checking || self.updated {
            return;
        }
        self.update_checking = true;
        self.update_at = Some(Instant::now());
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(Event::Update(asked, update::check().map_err(|e| format!("{e:#}"))));
        });
    }

    /// Reads the number of stars. A failure says nothing: it only leaves the number out.
    pub fn load_stars(&mut self) {
        if !std::mem::replace(&mut self.stars_loading, true) {
            let tx = self.tx.clone();
            std::thread::spawn(move || {
                let _ = tx.send(Event::Stars(about::stars().ok()));
            });
        }
    }

    /// Shows a page in the browser. Returns false if it cannot, and says why in the output.
    pub fn browse(&mut self, url: &str) -> bool {
        let result = about::open(url);
        if let Err(e) = &result {
            self.push(format!("ERROR: {e:#}"));
        }
        result.is_ok()
    }

    /// The version to offer.
    pub fn new_version(&self) -> Option<&Release> {
        self.update.as_ref()?.as_ref().ok()?.as_ref().filter(|_| !self.updated)
    }

    /// Reads what `plan` needs for this action.
    pub fn load_facts(&mut self, action: &Action) {
        self.facts = None;
        self.facts_id += 1;
        let (tx, cfg, action, id) = (self.tx.clone(), self.config(), action.clone(), self.facts_id);
        std::thread::spawn(move || {
            let facts = cfg.and_then(|c| Facts::read(&action, &c).map_err(|e| format!("{e:#}")));
            let _ = tx.send(Event::Facts(id, facts));
        });
    }

    #[cfg(test)]
    pub fn facts_ready(&mut self) {
        self.facts_id += 1;
        self.facts = Some(Ok(Facts::default()));
    }

    /// What the action would do with the settings in the form. `None` while still reading.
    pub fn plan(&self, action: &Action, form: &Form) -> Option<Result<Plan, String>> {
        let facts = match self.facts.as_ref()? {
            Ok(facts) => facts,
            Err(e) => return Some(Err(e.clone())),
        };
        Some(form.to_config().map(|cfg| plan::plan(action, &cfg, facts)).map_err(|e| format!("{e:#}")))
    }

    /// Saves the settings if they were changed, then runs the action with them.
    pub fn save_and_start(&mut self, action: Action, form: &mut Form) -> Result<(), String> {
        if form.dirty() {
            let saved = self.save(form)?;
            self.push(saved);
        }
        self.start(action);
        Ok(())
    }

    pub fn start(&mut self, action: Action) {
        if self.running.is_some() {
            return;
        }
        if self.assistant.changing() {
            return self.push("ERROR: the assistant is changing the cluster, wait until it is done".into());
        }
        self.push(format!("== {}", action.title()));
        let cfg = match self.config() {
            Ok(cfg) => cfg,
            Err(e) => return self.push(format!("ERROR: {e}")),
        };
        self.running = Some(action.clone());
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let lines = tx.clone();
            let sink: Sink = Arc::new(move |line| {
                let _ = lines.send(Event::Line(line));
            });
            let result = ops::execute(action.clone(), &cfg, &Runner { sink, elevate: "pkexec" });
            let _ = tx.send(Event::Done(action, result.map_err(|e| format!("{e:#}"))));
        });
    }

    /// Runs what the assistant proposed, but never together with another action.
    pub fn approve(&mut self) {
        if self.running.is_none() {
            self.assistant.approve();
        }
    }

    /// Who answers in the assistant.
    pub fn assistant_name(&self) -> String {
        self.config().map_or_else(|e| e, |cfg| ai::name(&cfg))
    }

    /// What a command of the assistant would change in the settings.
    pub fn setting_changes(&self, call: &Call) -> Vec<String> {
        self.config().map_or_else(|e| vec![e], |cfg| assistant::setting_changes(call, cfg))
    }

    /// Closing now would cut a change off in the middle.
    pub fn changing(&self) -> bool {
        self.running.is_some() || self.assistant.changing()
    }

    /// Takes in finished work and refreshes the status when it is due. Call once per frame.
    pub fn poll(&mut self) {
        self.assistant.poll();
        if std::mem::take(&mut self.assistant.changed) {
            self.settings_changed = true;
            self.status_at = None;
            self.offers = None;
            if self.images.is_some() {
                self.load_images();
            }
        }
        while let Ok(event) = self.rx.try_recv() {
            match event {
                Event::Facts(id, facts) if id == self.facts_id => self.facts = Some(facts),
                Event::Facts(..) => {}
                Event::Line(line) => self.push(line),
                Event::Done(action, result) => {
                    self.running = None;
                    self.status_at = None;
                    if self.images.is_some() {
                        self.load_images();
                    }
                    if result.is_ok() && matches!(action, Action::Update(_)) {
                        self.updated = true;
                    }
                    if matches!(action, Action::InstallTools(_)) {
                        self.load_tools();
                        // They depend on the version of minikube.
                        self.offers = None;
                    }
                    self.push(match result {
                        Ok(()) => format!("OK: {}", action.title()),
                        Err(e) => format!("ERROR: {e}"),
                    });
                }
                Event::Update(asked, found) => {
                    self.update_checking = false;
                    if asked {
                        self.push(match &found {
                            Ok(Some(new)) => format!("mkctl {} is available, this is {}", new.version, update::CURRENT),
                            Ok(None) => format!("mkctl {} is the newest version", update::CURRENT),
                            Err(e) => format!("ERROR: {e}"),
                        });
                    }
                    // Without a network a version found before is still worth offering.
                    if asked || found.is_ok() || self.new_version().is_none() {
                        self.update = Some(found);
                    }
                }
                Event::Stars(stars) => {
                    self.stars = stars.or(self.stars);
                    self.stars_loading = false;
                }
                Event::Images(images) => {
                    self.images = Some(images);
                    self.images_loading = false;
                }
                Event::Offers(offers) => {
                    self.offers = Some(offers);
                    self.offers_loading = false;
                }
                Event::Models(source, models) => {
                    // An answer for a provider that is not in the form any more.
                    if self.models_loading.as_ref() == Some(&source) {
                        self.models = Some((source, models));
                        self.models_loading = None;
                    }
                }
                Event::Tools(tools) => {
                    self.tools = Some(tools);
                    self.tools_loading = false;
                }
                Event::Status(status) => {
                    self.status = Some(status);
                    self.status_pending = false;
                }
            }
        }
        if self.update_at.is_none_or(|t| t.elapsed() > UPDATE_INTERVAL) {
            self.update_at = Some(Instant::now());
            if self.config().is_ok_and(|c| c.check_updates) {
                self.check_update(false);
                self.load_stars();
            }
        }
        if !self.status_pending && self.status_at.is_none_or(|t| t.elapsed() > STATUS_INTERVAL) {
            self.status_pending = true;
            self.status_at = Some(Instant::now());
            let (tx, cfg) = (self.tx.clone(), self.config());
            std::thread::spawn(move || {
                let _ = tx.send(Event::Status(cfg.map(|c| ops::status(&c))));
            });
        }
    }

    fn push(&mut self, line: String) {
        self.log.push(line);
        if self.log.len() > MAX_LOG {
            self.log.drain(..MAX_LOG / 10);
        }
    }
}

#[derive(PartialEq)]
pub enum LineKind {
    Heading,
    Command,
    Ok,
    Error,
    Plain,
}

pub fn line_kind(line: &str) -> LineKind {
    match line {
        l if l.starts_with("== ") => LineKind::Heading,
        l if l.starts_with("$ ") => LineKind::Command,
        l if l.starts_with("OK: ") => LineKind::Ok,
        l if l.starts_with("ERROR: ") => LineKind::Error,
        _ => LineKind::Plain,
    }
}
