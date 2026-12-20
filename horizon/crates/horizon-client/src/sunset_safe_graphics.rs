//! Sunset's safe graphics (unofficial Xbox port, docs/xbox/UPSTREAM-CHANGES.md in the port
//! repository): what the window does when its graphics device is lost. An early loss (the port's
//! `safe_graphics::early`: no frame presented, or few and soon after the first) writes the port's
//! marker in LocalState and restarts the app; the host then starts it with
//! `HORIZON_SAFE_RENDERER=1` (`gfx::safe_renderer`). An early loss once safe graphics was tried
//! ([`tried`]) shows a failure message instead of restarting again. A later loss rebuilds the
//! renderer in place, as before, and so does any loss with `SUNSET_SAFE_GRAPHICS=0` (the player
//! asked for normal graphics: no marker, no restart). Only on the console (UWP, with the
//! host's `SUNSET_LOCAL_STATE`): elsewhere every loss is [`Action::Recover`], as before.
//!
//! `HORIZON_SIMULATE_DEVICE_LOSS=first-frame` treats the first presented frame as a loss, once
//! per run, so a console that never loses its device can run the whole fallback.
use ::sunset_launcher::safe_graphics as marker;
pub use ::sunset_launcher::safe_graphics::{Action, FAILURE_TEXT, Stage};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

/// The first loss's answer: a run decides once, so a renderer rebuilt to show a message that
/// loses its device too doesn't restart the app twice.
static DECIDED: Mutex<Option<Action>> = Mutex::new(None);

/// Whether this run's graphics are safe (`HORIZON_SAFE_RENDERER`).
pub fn safe() -> bool {
    crate::gfx::safe_renderer::on()
}

/// Whether safe graphics was already tried, so an early loss doesn't restart again: this run has
/// them (`HORIZON_SAFE_RENDERER`), or the host set `SUNSET_SAFE_GRAPHICS` (from the marker or
/// `environment.txt`), or the marker is there. Not only the first: `environment.txt` is applied
/// after the host's switches and can turn `HORIZON_SAFE_RENDERER` off again.
pub fn tried() -> bool {
    safe() || std::env::var_os("SUNSET_SAFE_GRAPHICS").is_some_and(|v| !v.is_empty()) || marked()
}

/// `SUNSET_SAFE_GRAPHICS=0` (from `environment.txt`): the player asked for normal graphics.
fn refused_by_player() -> bool {
    std::env::var("SUNSET_SAFE_GRAPHICS").is_ok_and(|v| v.trim() == "0")
}

/// LocalState, when the console's host started this run.
fn local_state() -> Option<std::path::PathBuf> {
    if cfg!(target_vendor = "uwp") {
        marker::local_state()
    } else {
        None
    }
}

/// Handles a lost device at `stage` after `presented` frames this run, `since_first` after the
/// first of them (`None` for a window that draws every frame: frames alone decide); `reason` is
/// what the renderer said. The first call decides for the run (see the module); later ones
/// repeat it.
pub fn on_device_lost(
    stage: Stage,
    presented: u64,
    since_first: Option<Duration>,
    reason: &str,
) -> Action {
    let mut decided = DECIDED.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(action) = *decided {
        return action;
    }
    let Some(state) = local_state() else {
        return Action::Recover;
    };
    if refused_by_player() {
        log::warn!(
            "Sunset safe graphics: the graphics device was lost ({reason}) after {presented} \
             presented frames; SUNSET_SAFE_GRAPHICS=0, so rebuilding the renderer instead"
        );
        return Action::Recover;
    }
    let tried = tried();
    log::warn!(
        "Sunset safe graphics: the graphics device was lost ({reason}) after {presented} \
         presented frames{}",
        if tried {
            ", with safe graphics tried already"
        } else {
            ""
        }
    );
    crate::logging::flush();
    let action = marker::on_device_lost(
        &state,
        stage,
        presented,
        since_first,
        tried,
        reason,
        option_env!("XBOX_BUILD_ID").unwrap_or("local"),
    );
    // A late loss may be followed by an early-looking one after the rebuild; only an early
    // answer holds for the rest of the run.
    if action != Action::Recover {
        *decided = Some(action);
    }
    action
}

/// The answer this run already gave, if a loss restarted it or showed the failure.
pub fn decided() -> Option<Action> {
    *DECIDED.lock().unwrap_or_else(|e| e.into_inner())
}

/// After an early loss answered [`Action::Restarting`]: whether the restart is still on its way
/// (frames can fail quietly until the system ends the run). False once
/// `sunset_launcher::restart_failure` reported a refusal, which it does once; this remembers
/// it, so a later loss in the run rebuilds instead of waiting for a restart that won't come.
/// For the game's window; the setup screen reads the refusal itself.
pub fn restart_pending() -> bool {
    static REFUSED: AtomicBool = AtomicBool::new(false);
    if REFUSED.load(Ordering::Relaxed) {
        return false;
    }
    match ::sunset_launcher::restart_failure() {
        None => true,
        Some(why) => {
            log::warn!("Sunset safe graphics: no restart: {why}");
            REFUSED.store(true, Ordering::Relaxed);
            false
        }
    }
}

/// What the player is told when the restart into safe graphics was refused.
pub const REFUSED_TEXT: &str =
    "Graphics problem. Close Sunset and open it again: it starts with safe graphics.";

/// What the player is told when a window that lost its device late can't draw again.
pub const LOST_TEXT: &str =
    "Graphics problem. Sunset can't draw any more: close it and open it again.";

/// Shows `text` in a message box over the window (for when nothing can be drawn), on the
/// window's thread: once a run, so a window asking every frame shows one.
pub fn show_message(text: &str) {
    static SHOWN: AtomicBool = AtomicBool::new(false);
    if SHOWN.swap(true, Ordering::Relaxed) {
        return;
    }
    if let Err(why) = marker::show_message("Graphics problem", text) {
        log::warn!("Sunset safe graphics: no message box: {why}");
    }
}

/// Whether the safe graphics marker is there (this run or the next uses safe graphics).
pub fn marked() -> bool {
    local_state()
        .and_then(|state| marker::read(&state))
        .is_some()
}

/// TRY NORMAL GRAPHICS: removes the marker and restarts, so the next start uses normal
/// graphics. Errs when the marker can't be removed; a refused restart shows up in
/// `sunset_launcher::restart_failure`.
pub fn clear_and_restart() -> Result<(), String> {
    let state = local_state().ok_or("safe graphics is only built for the console")?;
    marker::clear(&state).map_err(|e| format!("{} not removed: {e}", marker::FILE))?;
    log::info!("Sunset safe graphics: cleared; restarting with normal graphics");
    crate::logging::flush();
    ::sunset_launcher::restart();
    Ok(())
}

/// `HORIZON_SIMULATE_DEVICE_LOSS=first-frame`: true once, for a run that has presented a frame.
pub fn simulated_loss(presented: u64) -> bool {
    static FIRED: AtomicBool = AtomicBool::new(false);
    presented > 0
        && local_state().is_some()
        && std::env::var("HORIZON_SIMULATE_DEVICE_LOSS").is_ok_and(|v| v.trim() == "first-frame")
        && !FIRED.swap(true, Ordering::Relaxed)
}
