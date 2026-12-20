//! Safe graphics: what a start that lost its graphics device early leaves for the next one.
//!
//! A device lost early (no frame presented yet, or fewer than [`EARLY_FRAMES`] within
//! [`EARLY_SECS`] of the first: [`early`]) writes [`FILE`] in LocalState with `state=wanted` and
//! restarts the app. The host (`xbox/uwp-host`) reads it before the game
//! starts, sets `HORIZON_SAFE_RENDERER=1` and the other safe switches, and turns `wanted` into
//! `on`: safe graphics then stays on until the player clears it (the failure screen's
//! TRY NORMAL GRAPHICS, `SUNSET_SAFE_GRAPHICS=0` in `environment.txt`, or deleting the file). A
//! device lost early again once safe graphics was tried (the caller's `tried`: safe graphics on,
//! or the host found the marker or `SUNSET_SAFE_GRAPHICS`) writes `state=failed` and shows a
//! message instead of restarting once more, and a marker that can't be written restarts nothing,
//! so the app never restarts in a loop.
use std::path::{Path, PathBuf};
use std::time::Duration;

/// The marker in LocalState.
pub const FILE: &str = "sunset-safe-graphics.txt";
/// Written in LocalState when even safe graphics couldn't draw: what the player saw.
pub const FAILED_FILE: &str = "sunset-graphics-failed.txt";
/// A device lost before this many presented frames is an early loss: about 10 s at 60 Hz.
pub const EARLY_FRAMES: u64 = 600;
/// And within this many seconds of the first presented frame, for a window that draws only when
/// something changes (the setup screen), whose frame count grows slowly.
pub const EARLY_SECS: u64 = 10;

/// The text shown when even safe graphics can't draw.
pub const FAILURE_TEXT: &str = "Sunset couldn't draw on this console, even with safe graphics. \
     Logs: LocalState\\output.txt";

/// How far safe graphics got.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    /// An early loss asked for it; the host hasn't started a run with it yet.
    Wanted,
    /// The host started a run with it.
    On,
    /// A run with it lost the device early too.
    Failed,
}

impl State {
    fn name(self) -> &'static str {
        match self {
            State::Wanted => "wanted",
            State::On => "on",
            State::Failed => "failed",
        }
    }

    fn parse(name: &str) -> Option<Self> {
        match name {
            "wanted" => Some(State::Wanted),
            "on" => Some(State::On),
            "failed" => Some(State::Failed),
            _ => None,
        }
    }
}

/// Where the device was lost.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    /// The first start's setup screen (no game files).
    Setup,
    /// The loading screen before the game's window client.
    Loading,
    /// The launcher page or the game.
    Game,
}

impl Stage {
    pub fn name(self) -> &'static str {
        match self {
            Stage::Setup => "setup",
            Stage::Loading => "loading",
            Stage::Game => "game",
        }
    }

    /// How the log names it.
    fn described(self) -> &'static str {
        match self {
            Stage::Setup => "the setup screen",
            Stage::Loading => "the loading screen",
            Stage::Game => "the game",
        }
    }
}

/// The marker's contents: one `key=value` a line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Marker {
    pub state: State,
    pub reason: String,
    pub stage: String,
    pub frames: u64,
    pub build: String,
}

impl Marker {
    /// The marker `text` holds; `None` without a known `state`.
    pub fn parse(text: &str) -> Option<Self> {
        let value = |key: &str| {
            text.lines().find_map(|line| {
                let (k, v) = line.split_once('=')?;
                (k.trim() == key).then(|| v.trim().to_owned())
            })
        };
        Some(Self {
            state: State::parse(&value("state")?)?,
            reason: value("reason").unwrap_or_default(),
            stage: value("stage").unwrap_or_default(),
            frames: value("frames").and_then(|f| f.parse().ok()).unwrap_or(0),
            build: value("build").unwrap_or_default(),
        })
    }

    pub fn serialize(&self) -> String {
        format!(
            "state={}\nreason={}\nstage={}\nframes={}\nbuild={}\n",
            self.state.name(),
            self.reason.replace('\n', " "),
            self.stage,
            self.frames,
            self.build
        )
    }
}

/// The marker in LocalState `local_state`, if there is one with a known state.
pub fn read(local_state: &Path) -> Option<Marker> {
    Marker::parse(&std::fs::read_to_string(local_state.join(FILE)).ok()?)
}

pub fn write(local_state: &Path, marker: &Marker) -> std::io::Result<()> {
    std::fs::write(local_state.join(FILE), marker.serialize())
}

/// Removes the marker and the failure note: the next start uses normal graphics.
pub fn clear(local_state: &Path) -> std::io::Result<()> {
    let _ = std::fs::remove_file(local_state.join(FAILED_FILE));
    match std::fs::remove_file(local_state.join(FILE)) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

/// LocalState, from the host (`SUNSET_LOCAL_STATE`).
pub fn local_state() -> Option<PathBuf> {
    std::env::var_os("SUNSET_LOCAL_STATE").map(PathBuf::from)
}

/// What to do about a lost device.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    /// The app is restarting into safe graphics: draw nothing more.
    Restarting,
    /// Even safe graphics lost the device (or the app can't restart): say so, don't restart.
    ShowFailure,
    /// A late loss: rebuild the renderer in place, as before.
    Recover,
}

/// Whether a device lost after `presented` frames, `since_first` after the first of them (`None`
/// when the caller doesn't keep time: frames alone decide), is an early loss.
pub fn early(presented: u64, since_first: Option<Duration>) -> bool {
    presented == 0
        || (presented < EARLY_FRAMES
            && since_first.is_none_or(|time| time < Duration::from_secs(EARLY_SECS)))
}

/// What a device loss calls for: `early` ([`early`]), and `tried` when this run already has
/// safe graphics or the host found them asked for.
pub fn decide(early: bool, tried: bool) -> Action {
    match (early, tried) {
        (false, _) => Action::Recover,
        (true, false) => Action::Restarting,
        (true, true) => Action::ShowFailure,
    }
}

/// Handles a device lost at `stage` after `presented` frames, `since_first` after the first
/// ([`early`]), `tried` when safe graphics was already tried ([`decide`]), `reason` what the
/// renderer said. Writes the marker in `local_state`; for [`Action::Restarting`], also asks for
/// the restart (`crate::restart`, whose refusal shows up in `crate::restart_failure`). A marker
/// that can't be written makes it [`Action::Recover`]: the next start wouldn't find it, so a
/// restart could repeat with no end. The caller flushes its log first.
pub fn on_device_lost(
    local_state: &Path,
    stage: Stage,
    presented: u64,
    since_first: Option<Duration>,
    tried: bool,
    reason: &str,
    build: &str,
) -> Action {
    let action = decide(early(presented, since_first), tried);
    let state = match action {
        Action::Recover => {
            eprintln!(
                "Sunset safe graphics: the graphics device was lost at {} after {presented} \
                 frames; rebuilding the renderer",
                stage.described()
            );
            return action;
        }
        Action::Restarting => State::Wanted,
        Action::ShowFailure => State::Failed,
    };
    let marker = Marker {
        state,
        reason: reason.to_owned(),
        stage: stage.name().to_owned(),
        frames: presented,
        build: build.to_owned(),
    };
    if let Err(e) = write(local_state, &marker) {
        eprintln!(
            "Sunset safe graphics: {FILE} not written ({e}); rebuilding the renderer instead of \
             restarting"
        );
        return Action::Recover;
    }
    match action {
        Action::Restarting => {
            eprintln!(
                "Sunset safe graphics: the graphics device was lost at {} after {presented} \
                 frames; restarting with safe graphics",
                stage.described()
            );
            crate::restart();
        }
        _ => {
            eprintln!(
                "Sunset safe graphics: the graphics device was lost again with safe graphics on \
                 ({} after {presented} frames); showing the failure message (no more restarts)",
                stage.described()
            );
            let _ = std::fs::write(local_state.join(FAILED_FILE), format!("{FAILURE_TEXT}\n"));
        }
    }
    action
}

/// Shows `text` in a system message box over the window (UWP's `MessageDialog`), without
/// waiting for it to close: for when the game can't draw at all. Call it on the window's thread.
pub fn show_message(title: &str, text: &str) -> Result<(), String> {
    #[cfg(target_vendor = "uwp")]
    {
        use windows::UI::Popups::MessageDialog;
        use windows::core::HSTRING;
        let dialog = MessageDialog::CreateWithTitle(&HSTRING::from(text), &HSTRING::from(title))
            .map_err(|e| e.to_string())?;
        dialog.ShowAsync().map(drop).map_err(|e| e.to_string())
    }
    #[cfg(not(target_vendor = "uwp"))]
    {
        let _ = (title, text);
        Err("message boxes are only built for the console".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn early_losses_restart_once_then_fail_and_late_ones_recover() {
        assert_eq!(decide(early(0, None), false), Action::Restarting);
        assert_eq!(decide(early(EARLY_FRAMES - 1, None), false), Action::Restarting);
        assert_eq!(decide(early(0, None), true), Action::ShowFailure);
        assert_eq!(decide(early(EARLY_FRAMES, None), false), Action::Recover);
        assert_eq!(decide(early(EARLY_FRAMES * 10, None), true), Action::Recover);
    }

    #[test]
    fn a_few_frames_long_after_the_first_are_late_but_none_at_all_is_early() {
        let long = Some(Duration::from_secs(20 * 60));
        assert!(!early(30, long));
        assert!(early(30, Some(Duration::from_secs(2))));
        assert!(early(0, long));
    }

    #[test]
    fn the_marker_reads_back_and_unknown_states_are_none() {
        let marker = Marker {
            state: State::Wanted,
            reason: "Unknown: Device is lost\nagain".into(),
            stage: "setup".into(),
            frames: 0,
            build: "72".into(),
        };
        let back = Marker::parse(&marker.serialize()).unwrap();
        assert_eq!(back.state, State::Wanted);
        assert_eq!(back.reason, "Unknown: Device is lost again");
        assert_eq!((back.stage.as_str(), back.frames, back.build.as_str()), ("setup", 0, "72"));
        assert_eq!(Marker::parse("state=maybe\n"), None);
        assert_eq!(Marker::parse(""), None);
        assert_eq!(Marker::parse("state = on").unwrap().state, State::On);
    }

    #[test]
    fn an_early_loss_with_safe_graphics_writes_failed_and_clear_removes_both_files() {
        let dir = tempfile::tempdir().unwrap();
        let action = on_device_lost(dir.path(), Stage::Setup, 3, None, true, "Unknown", "72");
        assert_eq!(action, Action::ShowFailure);
        assert_eq!(read(dir.path()).unwrap().state, State::Failed);
        assert!(dir.path().join(FAILED_FILE).is_file());
        clear(dir.path()).unwrap();
        assert_eq!(read(dir.path()), None);
        assert!(!dir.path().join(FAILED_FILE).exists());
        clear(dir.path()).unwrap();
    }

    #[test]
    fn a_late_loss_leaves_no_marker() {
        let dir = tempfile::tempdir().unwrap();
        let action =
            on_device_lost(dir.path(), Stage::Game, EARLY_FRAMES, None, false, "Unknown", "72");
        assert_eq!(action, Action::Recover);
        assert_eq!(read(dir.path()), None);
    }

    #[test]
    fn an_unwritable_marker_restarts_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("missing");
        let action = on_device_lost(&missing, Stage::Setup, 0, None, false, "Unknown", "72");
        assert_eq!(action, Action::Recover);
    }
}
