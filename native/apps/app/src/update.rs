//! Updates: the app asks a feed whether a newer version is out, and downloads, checks and installs it when the
//! user says so (Help > Check for updates…, and by itself at launch and once a day when Settings allows).
//!
//! The feed is one address answering cargo-packager's update JSON (`native/scripts/package.ps1` writes it as
//! `latest.json`), and every update is signed: the app carries the public key and installs nothing whose
//! signature doesn't match, so a feed someone else took over can't hand it a program. Both are set when the app
//! is built (`MOSHPIT_UPDATE_URL`, `MOSHPIT_UPDATE_PUBKEY`; a build without them has no updates) and can be
//! changed for a run by the same variables. The request carries the version, the system and the processor,
//! nothing else. A session driven by a script (`MOSHPIT_CONTROL_FILE` set) never checks by itself.
//!
//! On Windows the update is the installer, run in its passive mode: it replaces the installed copy and starts
//! it again. A copy that wasn't installed (the portable zip, a development build) is told about the version
//! and left alone.

use cargo_packager_updater::{Config, Update, UpdaterBuilder, semver::Version, url::Url};
use eframe::egui;
use serde_json::{Value, json};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

/// This build's version.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Seconds between the checks the app makes by itself.
const EVERY: Duration = Duration::from_secs(24 * 3600);
/// The first of them, after the window is up.
const FIRST: Duration = Duration::from_secs(8);

/// Where updates come from and the key they are signed with; None in a build without updates.
fn feed() -> Option<(Url, String)> {
    let get = |k: &str, built: Option<&'static str>| std::env::var(k).ok().or(built.map(str::to_string)).filter(|v| !v.trim().is_empty());
    let url = get("MOSHPIT_UPDATE_URL", option_env!("MOSHPIT_UPDATE_URL"))?;
    let key = get("MOSHPIT_UPDATE_PUBKEY", option_env!("MOSHPIT_UPDATE_PUBKEY"))?;
    Some((url.trim().parse().ok()?, key.trim().to_string()))
}

/// Whether this copy is one the installer put there (it can be replaced by the next installer). On Windows the
/// installer leaves its uninstaller beside the app; elsewhere the package is the app.
fn installed() -> bool {
    if std::env::var_os("MOSHPIT_UPDATE_INSTALLED").is_some() {
        return true;
    }
    if cfg!(windows) {
        return std::env::current_exe().ok().and_then(|e| Some(e.parent()?.join("uninstall.exe").exists())).unwrap_or(false);
    }
    true
}

#[derive(Clone, Debug, PartialEq)]
pub enum State {
    /// Nothing asked yet.
    Idle,
    Checking,
    /// The feed has nothing newer.
    Current,
    /// A newer version, with its notes.
    Available { version: String, notes: String },
    /// Bytes so far, and the total when the server said.
    Downloading { got: u64, total: Option<u64> },
    /// Downloaded and its signature checked.
    Ready { version: String },
    Failed(String),
}

enum Msg {
    Checked(Result<Option<Update>, String>),
    Progress(u64, Option<u64>),
    Downloaded(Result<Vec<u8>, String>),
}

pub struct Updates {
    pub state: State,
    /// The window is showing.
    pub open: bool,
    rx: Option<Receiver<Msg>>,
    found: Option<Arc<Update>>,
    bytes: Option<Vec<u8>>,
    /// The last check was asked for by the user (its answer is shown even when there is nothing new).
    asked: bool,
    /// Install as soon as the download is checked.
    then_install: bool,
    next: Instant,
    ctx: egui::Context,
}

/// What the window asks the app to do.
pub enum Ask {
    /// Download and install (the app deals with unsaved changes first).
    Install,
    /// Don't offer this version again.
    Skip(String),
}

impl Updates {
    pub fn new(ctx: &egui::Context) -> Updates {
        Updates { state: State::Idle, open: false, rx: None, found: None, bytes: None, asked: false, then_install: false, next: Instant::now() + FIRST, ctx: ctx.clone() }
    }

    /// Whether this build has a feed.
    pub fn on(&self) -> bool {
        feed().is_some()
    }

    fn busy(&self) -> bool {
        matches!(self.state, State::Checking | State::Downloading { .. })
    }

    /// Ask the feed (on another thread). `asked`: by the user, so the window opens with the answer.
    pub fn check(&mut self, asked: bool) {
        self.asked = asked;
        self.open |= asked;
        if self.busy() {
            return;
        }
        let Some((url, key)) = feed() else {
            self.state = State::Failed("This build has no update feed.".into());
            return;
        };
        self.state = State::Checking;
        self.next = Instant::now() + EVERY;
        let (tx, rx) = channel();
        self.rx = Some(rx);
        let ctx = self.ctx.clone();
        std::thread::spawn(move || {
            let r = (|| {
                let version: Version = VERSION.parse().map_err(|e| format!("{e}"))?;
                let config = Config { endpoints: vec![url], pubkey: key, ..Default::default() };
                UpdaterBuilder::new(version, config).timeout(Duration::from_secs(20)).build().map_err(|e| e.to_string())?.check().map_err(|e| e.to_string())
            })();
            let _ = tx.send(Msg::Checked(r));
            ctx.request_repaint();
        });
    }

    /// Download the version found and check its signature; `install`: install it as soon as that is done.
    pub fn download(&mut self, install: bool) {
        self.then_install = install;
        if self.busy() || self.bytes.is_some() {
            return;
        }
        let Some(update) = self.found.clone() else { return };
        self.state = State::Downloading { got: 0, total: None };
        let (tx, rx) = channel();
        self.rx = Some(rx);
        let ctx = self.ctx.clone();
        std::thread::spawn(move || {
            let got = std::cell::Cell::new(0u64);
            let (ptx, pctx) = (tx.clone(), ctx.clone());
            let r = update.download_extended(
                |n, total| {
                    got.set(got.get() + n as u64);
                    let _ = ptx.send(Msg::Progress(got.get(), total));
                    pctx.request_repaint_after(Duration::from_millis(100));
                },
                || {},
            );
            let _ = tx.send(Msg::Downloaded(r.map_err(|e| e.to_string())));
            ctx.request_repaint();
        });
    }

    /// Each frame: take what the threads sent, and check by itself when it is time (`auto`: Settings allows it,
    /// `skip`: a version the user said not to offer). True when a checked download is waiting to be installed
    /// now.
    pub fn tick(&mut self, auto: bool, skip: &str) -> bool {
        if auto && self.on() && !self.busy() && Instant::now() >= self.next && std::env::var_os("MOSHPIT_CONTROL_FILE").is_none() && matches!(self.state, State::Idle | State::Current | State::Failed(_)) {
            self.check(false);
        }
        let msgs: Vec<Msg> = self.rx.as_ref().map(|rx| rx.try_iter().collect()).unwrap_or_default();
        for m in msgs {
            match m {
                Msg::Checked(Ok(Some(u))) => {
                    self.state = State::Available { version: u.version.clone(), notes: u.body.clone().unwrap_or_default() };
                    // Found by itself: offered once, unless the user skipped this version.
                    self.open |= self.asked || u.version != skip;
                    self.bytes = None;
                    self.found = Some(Arc::new(u));
                }
                Msg::Checked(Ok(None)) => self.state = State::Current,
                Msg::Checked(Err(e)) => self.state = State::Failed(format!("Couldn't check for updates: {e}")),
                Msg::Progress(got, total) => {
                    if matches!(self.state, State::Downloading { .. }) {
                        self.state = State::Downloading { got, total };
                    }
                }
                Msg::Downloaded(Ok(b)) => {
                    self.bytes = Some(b);
                    self.state = State::Ready { version: self.found.as_ref().map(|u| u.version.clone()).unwrap_or_default() };
                }
                // A signature that doesn't match lands here: nothing of the download is kept.
                Msg::Downloaded(Err(e)) => {
                    self.then_install = false;
                    self.state = State::Failed(format!("The update wasn't installed: {e}"))
                }
            }
        }
        if self.busy() {
            self.ctx.request_repaint_after(Duration::from_millis(200));
        }
        matches!(self.state, State::Ready { .. }) && std::mem::take(&mut self.then_install)
    }

    /// Install the checked download. On Windows this starts the installer and ends the app at once (the caller
    /// has saved or snapshotted everything); elsewhere the package is replaced and the new copy started.
    pub fn install(&mut self) -> Result<(), String> {
        if !installed() {
            return Err("This copy wasn't installed, so it can't replace itself: get the new version where you got this one.".into());
        }
        let (Some(update), Some(bytes)) = (self.found.clone(), self.bytes.take()) else { return Err("No update is downloaded.".into()) };
        update.install(bytes).map_err(|e| format!("The update wasn't installed: {e}"))?;
        if let Ok(exe) = std::env::current_exe() {
            let _ = std::process::Command::new(exe).spawn();
        }
        std::process::exit(0);
    }

    /// The state for the control API's app.update.
    pub fn json(&self) -> Value {
        let (state, version, detail) = match &self.state {
            State::Idle => ("idle", None, None),
            State::Checking => ("checking", None, None),
            State::Current => ("current", None, None),
            State::Available { version, notes } => ("available", Some(version.clone()), Some(notes.clone())),
            State::Downloading { got, .. } => ("downloading", None, Some(got.to_string())),
            State::Ready { version } => ("ready", Some(version.clone()), None),
            State::Failed(e) => ("failed", None, Some(e.clone())),
        };
        json!({ "on": self.on(), "current": VERSION, "state": state, "version": version, "detail": detail, "installed": installed(), "open": self.open })
    }

    /// The window. `auto`: Settings' "check by itself", changed here too.
    pub fn window(&mut self, ctx: &egui::Context, auto: &mut bool) -> Option<Ask> {
        if !self.open {
            return None;
        }
        let mut ask = None;
        let mut keep = true;
        let mut close = false;
        egui::Window::new("Updates").open(&mut keep).collapsible(false).resizable(false).default_width(420.0).anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0]).show(ctx, |ui| {
            match self.state.clone() {
                State::Idle => {
                    ui.label(format!("This is version {VERSION}."));
                }
                State::Checking => {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label("Checking for updates…");
                    });
                }
                State::Current => {
                    ui.label(format!("Version {VERSION} is the newest."));
                }
                State::Available { version, notes } => {
                    ui.label(format!("Version {version} is out (this is {VERSION})."));
                    if !notes.trim().is_empty() {
                        egui::ScrollArea::vertical().max_height(220.0).show(ui, |ui| ui.label(notes.trim()));
                    }
                    ui.add_space(4.0);
                    if installed() {
                        ui.horizontal(|ui| {
                            if ui.button("Install and restart").on_hover_text("Downloads it, checks its signature, installs it and opens the app again").clicked() {
                                ask = Some(Ask::Install);
                            }
                            if ui.button("Later").clicked() {
                                close = true;
                            }
                            if ui.button("Skip this version").on_hover_text("Don't offer this one again (Help > Check for updates… still finds it)").clicked() {
                                ask = Some(Ask::Skip(version.clone()));
                                close = true;
                            }
                        });
                    } else {
                        ui.label("This copy wasn't installed, so it can't replace itself: get the new version where you got this one.");
                    }
                }
                State::Downloading { got, total } => {
                    let mb = |b: u64| b as f64 / 1048576.0;
                    match total.filter(|t| *t > 0) {
                        Some(t) => ui.add(egui::ProgressBar::new((got as f64 / t as f64) as f32).text(format!("{:.0} of {:.0} MB", mb(got), mb(t)))),
                        None => ui.label(format!("Downloading… {:.0} MB", mb(got))),
                    };
                }
                State::Ready { version } => {
                    ui.label(format!("Version {version} is downloaded and checked."));
                    if ui.button("Install and restart").clicked() {
                        ask = Some(Ask::Install);
                    }
                }
                State::Failed(e) => {
                    ui.label(e);
                }
            }
            ui.separator();
            ui.horizontal(|ui| {
                if ui.add_enabled(!self.busy() && self.on(), egui::Button::new("Check now")).clicked() {
                    self.check(true);
                }
                ui.add_enabled(self.on(), egui::Checkbox::new(auto, "Check by itself")).on_hover_text("At launch and once a day. It sends this version, the system and the processor, nothing else.");
            });
            if !self.on() {
                ui.label(egui::RichText::new("This build has no update feed.").small());
            }
        });
        if !keep || close {
            self.open = false;
        }
        ask
    }
}
