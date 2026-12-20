//! Sunset's first start (unofficial Xbox port, docs/xbox/UPSTREAM-CHANGES.md in the port
//! repository): the screen the console's launcher run shows instead of the "files missing" one
//! when it has no game files. The player signs in with the Microsoft account that owns Java
//! Edition, then the port's `sunset_launcher::first_start` downloads the pinned files from Mojang
//! and makes the game files in LocalState, and the app restarts to use them.
//!
//! Drawn like `no_resources`, in Horizon's design language with the bundled fonts: none of
//! Minecraft's files are there. The controller has A and B, the keyboard Enter and Esc, and the
//! mouse clicks the buttons (`game/runtime/sunset_first_start.rs` runs the window).
use crate::ui_theme::{self, Face, Ui, color};
use ::sunset_launcher::account::{self, Endpoints, Event as AccountEvent};
use ::sunset_launcher::first_start;
use ::sunset_launcher::mojang::Progress;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::sync::{Arc, Mutex};

const COLUMN: f32 = 620.0;
const BUTTON_GAP: f32 = 12.0;

/// What a button does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    SignIn,
    CancelSignIn,
    TryAgain,
    /// Clear safe graphics and restart (`sunset_safe_graphics`).
    NormalGraphics,
    Quit,
}

impl Action {
    /// The controller's button for it: A for going on, B for stopping.
    fn label(self) -> &'static str {
        match self {
            Action::SignIn => "(A) SIGN IN",
            Action::CancelSignIn => "(B) CANCEL",
            Action::TryAgain => "(A) TRY AGAIN",
            Action::NormalGraphics => "(A) TRY NORMAL GRAPHICS",
            Action::Quit => "(B) QUIT",
        }
    }

    fn primary(self) -> bool {
        matches!(
            self,
            Action::SignIn | Action::TryAgain | Action::NormalGraphics
        )
    }
}

/// The sign-in running on a worker (`account::sign_in`).
struct Signing {
    /// The code to type, where, and until when (Unix seconds).
    code: Option<(String, String, u64)>,
    step: &'static str,
    cancel: Arc<AtomicBool>,
    events: Receiver<AccountEvent>,
}

/// `first_start::run` on a worker.
struct Working {
    step: Arc<Mutex<String>>,
    progress: Arc<Progress>,
    done: Receiver<Result<(), String>>,
}

enum Stage {
    /// This build has no Java: it can't make the files.
    NoJava,
    SignedOut,
    Signing(Signing),
    Working(Working),
    /// The app was asked to restart; `ready` when the files were just made.
    Restarting {
        ready: bool,
        refused: bool,
    },
    Failed(String),
    /// The graphics device was lost early; the app is restarting into safe graphics, unless the
    /// system `refused`.
    GraphicsRestarting {
        refused: bool,
    },
    /// The graphics device was lost early even with safe graphics; `note` says why TRY NORMAL
    /// GRAPHICS didn't work.
    GraphicsFailed {
        note: Option<String>,
    },
}

/// One paragraph of the screen: its text and how it is drawn.
struct Block {
    text: String,
    face: Face,
    size: f32,
    line: f32,
    color: u32,
}

pub struct FirstStart {
    /// LocalState.
    state: PathBuf,
    stage: Stage,
    /// Why the last sign-in or run failed, shown while signed out.
    note: Option<String>,
    /// The console couldn't keep the sign-in: it lasts until the app restarts.
    unkept: bool,
    quit: bool,
}

impl FirstStart {
    /// The screen for LocalState `state`. Starts making the files at once when the player is
    /// already signed in (after the console ended Sunset partway, say).
    pub fn new(state: PathBuf) -> Self {
        let mut screen = Self {
            state,
            stage: Stage::NoJava,
            note: None,
            unkept: false,
            quit: false,
        };
        if !first_start::available() {
            log::info!("Sunset setup: no game files, and this build has no Java to make them");
        } else if let Err(why) = first_start::free(&screen.state.join("resources")) {
            log::warn!("Sunset setup: {why}");
            screen.stage = Stage::Failed(why);
        } else if account::signed_in(&screen.state).is_some() {
            log::info!("Sunset setup: no game files; signed in, making them");
            screen.work();
        } else {
            log::info!("Sunset setup: no game files; waiting for the player to sign in");
            screen.stage = Stage::SignedOut;
        }
        screen
    }

    /// A restart into safe graphics was asked for and the system refused it.
    pub fn restart_refused(&self) -> bool {
        matches!(self.stage, Stage::GraphicsRestarting { refused: true })
    }

    /// The player asked to quit.
    pub fn quits(&self) -> bool {
        self.quit
    }

    /// Something on the screen changes by itself (a countdown, the progress): draw it again
    /// now and then.
    pub fn busy(&self) -> bool {
        matches!(
            self.stage,
            Stage::Signing(_)
                | Stage::Working(_)
                | Stage::Restarting { .. }
                | Stage::GraphicsRestarting { refused: false }
        )
    }

    /// Takes what the workers said, and whether a restart was refused.
    pub fn poll(&mut self) {
        match &mut self.stage {
            Stage::Signing(_) => self.poll_sign_in(),
            Stage::Working(_) => self.poll_work(),
            Stage::Restarting { refused, .. } | Stage::GraphicsRestarting { refused } => {
                if let Some(why) = ::sunset_launcher::restart_failure() {
                    log::warn!("Sunset setup: no restart: {why}");
                    *refused = true;
                }
            }
            Stage::NoJava | Stage::SignedOut | Stage::Failed(_) | Stage::GraphicsFailed { .. } => {}
        }
    }

    /// The controller's A or Enter: the screen's going-on button, if it has one.
    pub fn accept(&mut self) {
        if let Some(action) = self.buttons().into_iter().find(|a| a.primary()) {
            self.act(action);
        }
    }

    /// The controller's B or Esc: the screen's stopping button, if it has one. Nothing while the
    /// files are being made.
    pub fn back(&mut self) {
        if let Some(action) = self.buttons().into_iter().find(|a| !a.primary()) {
            self.act(action);
        }
    }

    /// A click at `ui.cursor` (dp).
    pub fn click(&mut self, ui: &Ui) {
        let hit = self
            .layout(ui)
            .buttons
            .iter()
            .find(|b| b.contains(ui.cursor))
            .map(|b| b.action);
        if let Some(action) = hit {
            self.act(action);
        }
    }

    fn act(&mut self, action: Action) {
        match action {
            Action::SignIn => self.sign_in(),
            Action::CancelSignIn => {
                if let Stage::Signing(s) = &self.stage {
                    s.cancel.store(true, Ordering::Relaxed);
                }
            }
            Action::TryAgain => self.try_again(),
            Action::NormalGraphics => self.normal_graphics(),
            Action::Quit => self.quit = true,
        }
    }

    /// The window lost its graphics device and `sunset_safe_graphics` answered `action`: the
    /// screen says the app is restarting into safe graphics, or that even those failed. A late
    /// loss, rebuilt in place, changes nothing.
    pub fn graphics_lost(&mut self, action: crate::sunset_safe_graphics::Action) {
        use crate::sunset_safe_graphics::Action as Lost;
        match action {
            Lost::Restarting => self.stage = Stage::GraphicsRestarting { refused: false },
            Lost::ShowFailure => self.stage = Stage::GraphicsFailed { note: None },
            Lost::Recover => {}
        }
    }

    /// TRY NORMAL GRAPHICS: clears safe graphics and restarts.
    fn normal_graphics(&mut self) {
        if !matches!(self.stage, Stage::GraphicsFailed { .. }) {
            return;
        }
        match crate::sunset_safe_graphics::clear_and_restart() {
            Ok(()) => {
                self.stage = Stage::Restarting {
                    ready: false,
                    refused: false,
                }
            }
            Err(why) => {
                log::warn!("Sunset setup: {why}");
                self.stage = Stage::GraphicsFailed { note: Some(why) };
            }
        }
    }

    fn buttons(&self) -> Vec<Action> {
        match &self.stage {
            Stage::NoJava => vec![Action::Quit],
            Stage::SignedOut => vec![Action::SignIn, Action::Quit],
            Stage::Signing(s) if s.cancel.load(Ordering::Relaxed) => Vec::new(),
            Stage::Signing(_) => vec![Action::CancelSignIn],
            Stage::Working(_) => Vec::new(),
            Stage::Restarting { refused, .. } => {
                if *refused {
                    vec![Action::Quit]
                } else {
                    Vec::new()
                }
            }
            Stage::Failed(_) => vec![Action::TryAgain, Action::Quit],
            Stage::GraphicsRestarting { refused: true } => vec![Action::Quit],
            Stage::GraphicsRestarting { refused: false } => Vec::new(),
            Stage::GraphicsFailed { .. } => vec![Action::NormalGraphics, Action::Quit],
        }
    }

    fn sign_in(&mut self) {
        if !matches!(self.stage, Stage::SignedOut) {
            return;
        }
        log::info!("Sunset setup: signing in");
        self.note = None;
        let (send, events) = channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let (stop, state) = (cancel.clone(), self.state.clone());
        worker("sunset-sign-in", move || {
            account::sign_in(&Endpoints::live(), &state, &stop, &|e| {
                let _ = send.send(e);
            });
        });
        self.stage = Stage::Signing(Signing {
            code: None,
            step: "Asking Microsoft for a code…",
            cancel,
            events,
        });
    }

    /// Takes what the sign-in worker said; signed in, the files are made at once.
    fn poll_sign_in(&mut self) {
        let Stage::Signing(s) = &mut self.stage else {
            return;
        };
        let done = loop {
            match s.events.try_recv() {
                Ok(AccountEvent::Code {
                    user_code,
                    uri,
                    expires_at,
                }) => s.code = Some((user_code, uri, expires_at)),
                Ok(AccountEvent::Step(step)) => s.step = step,
                Ok(AccountEvent::Done(done)) => break Some(done),
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => break None,
            }
        };
        let cancelled = s.cancel.load(Ordering::Relaxed);
        self.stage = Stage::SignedOut;
        match done {
            // CANCEL pressed as the last check passed: the player asked for no sign-in.
            Some(Ok(_)) if cancelled => {
                if let Err(e) = account::sign_out(&self.state) {
                    log::warn!("Sunset setup: cancelled sign-in not forgotten: {e}");
                    if account::signed_in(&self.state).is_some() {
                        self.work();
                    }
                } else {
                    log::info!("Sunset setup: sign-in cancelled");
                }
            }
            Some(Ok((_, kept))) => {
                self.unkept = kept.is_some();
                match kept {
                    None => log::info!("Sunset setup: signed in"),
                    Some(why) => log::warn!("Sunset setup: signed in, not kept: {why}"),
                }
                self.work();
            }
            Some(Err(why)) => {
                log::warn!("Sunset setup: sign-in: {why}");
                self.note = (why != account::CANCELLED).then_some(why);
            }
            None => {
                log::warn!("Sunset setup: the sign-in worker stopped");
                self.note = Some("The sign-in stopped. Try again.".into());
            }
        }
    }

    /// Starts making the files on a worker.
    fn work(&mut self) {
        self.note = None;
        let step = Arc::new(Mutex::new("Starting…".to_owned()));
        let progress = Arc::new(Progress::default());
        let (send, done) = channel();
        let (state, worker_step, worker_progress) =
            (self.state.clone(), step.clone(), progress.clone());
        worker("sunset-first-start", move || {
            let said = |line: &str| {
                *worker_step.lock().unwrap_or_else(|e| e.into_inner()) = line.to_owned();
            };
            let _ = send.send(first_start::run(&state, &worker_progress, &said));
        });
        self.stage = Stage::Working(Working {
            step,
            progress,
            done,
        });
    }

    /// Takes how making the files ended: restarts into them, or says why not.
    fn poll_work(&mut self) {
        let Stage::Working(w) = &self.stage else {
            return;
        };
        let done = match w.done.try_recv() {
            Ok(done) => done,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => Err("Making the game files stopped.".into()),
        };
        match done {
            Ok(()) => {
                log::info!("Sunset setup: the game files are ready; restarting");
                self.restart(true);
            }
            Err(why) => {
                log::warn!("Sunset setup: {why}");
                if account::signed_in(&self.state).is_none() {
                    // Microsoft refused the account for good, and it was signed out.
                    self.note = Some(why);
                    self.stage = Stage::SignedOut;
                } else {
                    self.stage = Stage::Failed(why);
                }
            }
        }
    }

    /// TRY AGAIN: in place, reusing Java if it started, unless Java failed to start or is stuck
    /// in this app start, when the app restarts and goes on from where it stopped.
    fn try_again(&mut self) {
        if !matches!(self.stage, Stage::Failed(_)) {
            return;
        }
        if let Err(why) = first_start::free(&self.state.join("resources")) {
            log::warn!("Sunset setup: {why}");
            self.stage = Stage::Failed(why);
        } else if first_start::needs_restart() {
            log::info!("Sunset setup: trying again after a restart");
            self.restart(false);
        } else if account::signed_in(&self.state).is_some() {
            log::info!("Sunset setup: trying again");
            self.work();
        } else {
            self.stage = Stage::SignedOut;
        }
    }

    fn restart(&mut self, ready: bool) {
        crate::logging::flush();
        self.stage = Stage::Restarting {
            ready,
            refused: false,
        };
        ::sunset_launcher::restart();
    }

    /// The title and the paragraphs of the stage the screen is at.
    fn content(&self) -> (&'static str, Vec<Block>) {
        let body = |text: &str| Block {
            text: text.to_owned(),
            face: Face::Regular,
            size: ui_theme::body(),
            line: LINE,
            color: color::text(),
        };
        let muted = |text: &str| Block {
            color: color::muted(),
            ..body(text)
        };
        let big = |text: &str, face: Face, size: f32| Block {
            text: text.to_owned(),
            face,
            size,
            line: (size * 1.45).round(),
            color: color::accent(),
        };
        let mut blocks = Vec::new();
        let title = match &self.stage {
            Stage::NoJava => {
                blocks.push(body(
                    "This build can't make the game files (it has no Java). Use a build with \
                     Java, or copy PC-made files to LocalState\\resources.",
                ));
                "Sunset has no game files"
            }
            Stage::SignedOut => {
                blocks.push(body(
                    "Sunset needs the game files from your own Minecraft: Java Edition. Sign in \
                     with the Microsoft account that owns it.",
                ));
                blocks.push(body(
                    "Sunset then downloads about 0.5 GB from Mojang and prepares the files, \
                     which takes a few minutes. Keep Sunset open.",
                ));
                "Set up Sunset"
            }
            Stage::Signing(s) => {
                match &s.code {
                    Some((code, uri, expires_at)) if s.step == account::WAITING => {
                        blocks.push(muted("On your phone or PC, go to"));
                        let shown = uri
                            .trim_start_matches("https://")
                            .trim_start_matches("www.");
                        blocks.push(big(shown, Face::Medium, ui_theme::sizes().title));
                        blocks.push(muted("and enter this code:"));
                        blocks.push(big(code, Face::Mono, ui_theme::sizes().display));
                        let left = expires_at.saturating_sub(
                            std::time::SystemTime::now()
                                .duration_since(std::time::UNIX_EPOCH)
                                .map_or(0, |d| d.as_secs()),
                        );
                        blocks.push(body(&format!(
                            "Waiting… the code works for {}:{:02}",
                            left / 60,
                            left % 60
                        )));
                    }
                    _ => blocks.push(body(s.step)),
                }
                if s.cancel.load(Ordering::Relaxed) {
                    blocks.push(muted("Stopping…"));
                }
                "Sign in on another device"
            }
            Stage::Working(w) => {
                blocks.push(body(&w.step.lock().unwrap_or_else(|e| e.into_inner())));
                if w.progress.active.load(Ordering::Relaxed) {
                    blocks.push(muted(&w.progress.line()));
                }
                blocks.push(muted("This takes a few minutes. Keep Sunset open."));
                "Making the game files"
            }
            Stage::Restarting { ready, refused } => {
                blocks.push(body(match (*ready, *refused) {
                    (true, false) => "Game files ready. Restarting Sunset…",
                    (false, false) => "Restarting Sunset…",
                    (true, true) => "Game files ready. Close Sunset and open it again.",
                    (false, true) => "Close Sunset and open it again to try again.",
                }));
                if *ready {
                    "Game files ready"
                } else {
                    "Restarting"
                }
            }
            Stage::Failed(why) => {
                blocks.push(body(why));
                "The game files weren't made"
            }
            Stage::GraphicsRestarting { refused } => {
                blocks.push(body(if *refused {
                    crate::sunset_safe_graphics::REFUSED_TEXT
                } else {
                    "Graphics problem. Restarting Sunset with safe graphics…"
                }));
                "Restarting"
            }
            Stage::GraphicsFailed { note } => {
                blocks.push(body(crate::sunset_safe_graphics::FAILURE_TEXT));
                if let Some(note) = note {
                    blocks.push(Block {
                        color: color::accent(),
                        ..body(note)
                    });
                }
                "Graphics problem"
            }
        };
        if self.unkept && matches!(self.stage, Stage::Working(_) | Stage::Restarting { .. }) {
            blocks.push(muted(
                "The console couldn't keep the sign-in. Sign in again after the restart.",
            ));
        }
        if matches!(self.stage, Stage::SignedOut) && crate::sunset_safe_graphics::safe() {
            blocks.push(muted("Safe graphics is on."));
        }
        if let (Stage::SignedOut, Some(note)) = (&self.stage, &self.note) {
            blocks.push(Block {
                color: color::accent(),
                ..body(note)
            });
        }
        (title, blocks)
    }

    /// Where everything goes: one layout for drawing and clicks.
    fn layout(&self, ui: &Ui) -> Layout {
        let width = COLUMN.min(ui.w - 64.0).max(160.0);
        let x = ((ui.w - width) / 2.0).round();
        let (title, blocks) = self.content();
        let lines: Vec<(Block, Vec<String>)> = blocks
            .into_iter()
            .map(|b| {
                let lines = wrap(ui, b.face, b.size, &b.text, width);
                (b, lines)
            })
            .collect();
        let text_h = lines
            .iter()
            .map(|(b, l)| l.len() as f32 * b.line)
            .sum::<f32>()
            + lines.len().saturating_sub(1) as f32 * PARAGRAPH_GAP;
        let actions = self.buttons();
        let buttons_h = if actions.is_empty() {
            0.0
        } else {
            28.0 + control()
        };
        let height = TITLE_LINE + 16.0 + text_h + buttons_h;
        let y = ((ui.h - height) / 2.0).max(24.0).round();
        let buttons_y = y + TITLE_LINE + 16.0 + text_h + 28.0;
        let mut buttons = Vec::new();
        let mut bx = x;
        for action in actions {
            let w = (ui.measure(Face::Medium, button_text(), action.label()) + 40.0).round();
            buttons.push(Button {
                action,
                x: bx,
                y: buttons_y,
                w,
            });
            bx += w + BUTTON_GAP;
        }
        Layout {
            x,
            y,
            title,
            lines,
            buttons,
        }
    }

    pub fn draw(&self, ui: &mut Ui) {
        let layout = self.layout(ui);
        ui.rounded(0.0, 0.0, ui.w, ui.h, 0.0, color::bg());
        let mut y = layout.y;
        ui.text_line(
            Face::Medium,
            ui_theme::sizes().title,
            TITLE_LINE,
            layout.x,
            y,
            color::text(),
            layout.title,
        );
        y += TITLE_LINE + 16.0;
        for (block, lines) in &layout.lines {
            for line in lines {
                ui.text_line(
                    block.face,
                    block.size,
                    block.line,
                    layout.x,
                    y,
                    block.color,
                    line,
                );
                y += block.line;
            }
            y += PARAGRAPH_GAP;
        }
        for button in &layout.buttons {
            let hovered = button.contains(ui.cursor);
            let (plate, ink) = match (button.action.primary(), hovered) {
                (true, false) => (color::accent(), color::on_accent()),
                (true, true) => (color::with_alpha(color::accent(), 0.85), color::on_accent()),
                (false, false) => (color::raised(), color::text()),
                (false, true) => (color::hover(), color::text()),
            };
            let h = control();
            ui.rounded(button.x, button.y, button.w, h, h / 2.0, plate);
            let label = button.action.label();
            let lw = ui.measure(Face::Medium, button_text(), label);
            let lx = button.x + ((button.w - lw) / 2.0).round();
            ui.text_line(Face::Medium, button_text(), h, lx, button.y, ink, label);
        }
    }
}

const TITLE_LINE: f32 = 40.0;
const LINE: f32 = 24.0;
const PARAGRAPH_GAP: f32 = 10.0;
fn button_text() -> f32 {
    ui_theme::sizes().ui
}
fn control() -> f32 {
    ui_theme::sizes().control_large
}

struct Layout {
    x: f32,
    y: f32,
    title: &'static str,
    lines: Vec<(Block, Vec<String>)>,
    buttons: Vec<Button>,
}

struct Button {
    action: Action,
    x: f32,
    y: f32,
    w: f32,
}

impl Button {
    fn contains(&self, (cx, cy): (f32, f32)) -> bool {
        cx >= self.x && cx < self.x + self.w && cy >= self.y && cy < self.y + control()
    }
}

/// `text` broken at spaces into lines no wider than `width` dp (a longer word gets a line of
/// its own), as on the "files missing" screen.
fn wrap(ui: &Ui, face: Face, size: f32, text: &str, width: f32) -> Vec<String> {
    let mut lines = Vec::new();
    let mut line = String::new();
    for word in text.split(' ') {
        let candidate = if line.is_empty() {
            word.to_owned()
        } else {
            format!("{line} {word}")
        };
        if !line.is_empty() && ui.measure(face, size, &candidate) > width {
            lines.push(std::mem::replace(&mut line, word.to_owned()));
        } else {
            line = candidate;
        }
    }
    if !line.is_empty() {
        lines.push(line);
    }
    lines
}

fn worker(name: &str, work: impl FnOnce() + Send + 'static) {
    if let Err(e) = std::thread::Builder::new().name(name.into()).spawn(work) {
        log::warn!("Sunset setup: {name} did not start: {e}");
    }
}
