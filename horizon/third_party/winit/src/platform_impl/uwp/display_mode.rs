//! The fastest refresh rate the console's display offers (unofficial Xbox port).
//!
//! A UWP app on Xbox gets the console's video mode, 60 Hz unless it asks for another. At start,
//! and each time the window shows again (the console may put its own mode back while the game is
//! in the background), this asks for the supported mode with the highest refresh rate at the
//! current resolution: 120 Hz where the display and the console's video settings allow it. The
//! resolution stays, so the window's size and scale don't change; the colour space, bit depth and
//! pixel encoding stay too where a mode at that rate has them. On a 60 Hz display nothing changes.
//!
//! The supported modes go to the log once, faster ones at other resolutions included: a player
//! can set the console to such a resolution to get them. Everything here runs on the CoreWindow's
//! thread (`HdmiDisplayInformation::GetForCurrentView` needs it); the request is polled from the
//! event loop rather than answered in a WinRT callback on another thread.

use std::collections::BTreeSet;
use std::fmt;

use windows::Graphics::Display::Core::{
    HdmiDisplayColorSpace, HdmiDisplayInformation, HdmiDisplayMode,
};
use windows_future::{AsyncStatus, IAsyncOperation};

use super::diagnostics;
use super::event_loop::{monitor, Shared};

/// A mode as plain numbers, for choosing and for the log.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Mode {
    width: u32,
    height: u32,
    millihertz: u32,
    bits: u16,
    color_space: i32,
    encoding: i32,
    stereo: bool,
    /// The mode takes SMPTE ST 2084 (PQ), i.e. HDR10.
    hdr10: bool,
}

impl Mode {
    fn of(mode: &HdmiDisplayMode) -> windows_core::Result<Self> {
        Ok(Self {
            width: mode.ResolutionWidthInRawPixels()?,
            height: mode.ResolutionHeightInRawPixels()?,
            millihertz: (mode.RefreshRate()? * 1000.0).round() as u32,
            bits: mode.BitsPerPixel()?,
            color_space: mode.ColorSpace()?.0,
            encoding: mode.PixelEncoding()?.0,
            stereo: mode.StereoEnabled()?,
            hdr10: mode.IsSmpte2084Supported().unwrap_or(false),
        })
    }

    /// Of two modes at the same resolution, the one to ask for is the larger key: the highest
    /// refresh rate, then the most like `current`.
    fn key(&self, current: &Mode) -> (u32, bool, bool, bool) {
        (
            self.millihertz,
            self.color_space == current.color_space,
            self.bits == current.bits,
            self.encoding == current.encoding,
        )
    }
}

/// A refresh rate in millihertz, written in Hz: `60`, `59.94`.
struct Rate(u32);

impl fmt::Display for Rate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (whole, part) = (self.0 / 1000, self.0 % 1000);
        if part == 0 {
            write!(f, "{whole}")
        } else {
            write!(f, "{}", format!("{whole}.{part:03}").trim_end_matches('0'))
        }
    }
}

impl fmt::Display for Mode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{}x{} at {} Hz, {} bits, colour space {}",
            self.width,
            self.height,
            Rate(self.millihertz),
            self.bits,
            color_space_name(self.color_space)
        )
    }
}

/// What the loop keeps between turns.
pub(crate) struct Fastest {
    /// A request the console hasn't answered yet, and the mode it asks for.
    pending: Option<(IAsyncOperation<bool>, Mode)>,
    was_visible: bool,
    /// The first request (with the list of modes) has been made.
    started: bool,
}

impl Fastest {
    pub(crate) fn new() -> Self {
        Self { pending: None, was_visible: true, started: false }
    }

    /// Once per loop turn, on the CoreWindow's thread: the first time asks for the fastest mode,
    /// later turns look for the console's answer, and the window showing again asks again.
    pub(crate) fn poll(&mut self, shared: &Shared) {
        let visible = shared.state().visible;
        let shown_again = visible && !self.was_visible;
        self.was_visible = visible;

        if let Some((operation, wanted)) = &self.pending {
            match operation.Status() {
                Ok(AsyncStatus::Started) => return,
                Ok(AsyncStatus::Completed) => {
                    let granted = operation.GetResults().unwrap_or(false);
                    shared.set_monitor(monitor());
                    let now = shared.monitor();
                    let rate = now
                        .refresh_rate_millihertz
                        .map_or("unknown".into(), |r| Rate(r).to_string());
                    diagnostics::line(format_args!(
                        "display: asked for {wanted}: {}; the display now runs at {rate} Hz",
                        if granted { "granted" } else { "refused" }
                    ));
                },
                status => diagnostics::line(format_args!(
                    "display: asking for {wanted} failed: {status:?}"
                )),
            }
            self.pending = None;
            return;
        }

        if !self.started || shown_again {
            let list = !self.started;
            self.started = true;
            match request(list) {
                Ok(pending) => self.pending = pending,
                Err(error) => {
                    diagnostics::line(format_args!("display: can't read the video modes: {error}"))
                },
            }
        }
    }
}

/// The HDMI colour space's name for the log.
fn color_space_name(space: i32) -> String {
    match space {
        0 => "RgbLimited".into(),
        1 => "RgbFull".into(),
        2 => "BT2020".into(),
        3 => "BT709".into(),
        other => format!("{other}"),
    }
}

/// Reads the display's HDR10 ability into `DISPLAY_HDR` (for
/// `winit::platform::windows::display_hdr`): capable if a supported mode at the current
/// resolution takes SMPTE ST 2084, active if the current mode is BT.2020 with at least 30 bits
/// per pixel. On the CoreWindow's thread.
pub(super) fn read_hdr(hdmi: &HdmiDisplayInformation) {
    let read = || -> windows_core::Result<(bool, bool)> {
        let current = Mode::of(&hdmi.GetCurrentDisplayMode()?)?;
        let mut capable = current.hdr10;
        for mode in hdmi.GetSupportedDisplayModes()? {
            let Ok(m) = Mode::of(&mode) else { continue };
            if (m.width, m.height) == (current.width, current.height) && m.hdr10 {
                capable = true;
                break;
            }
        }
        let active = current.color_space == HdmiDisplayColorSpace::BT2020.0 && current.bits >= 30;
        Ok((capable, active))
    };
    if let Ok((capable, active)) = read() {
        let bits = 1 | if capable { 2 } else { 0 } | if active { 4 } else { 0 };
        super::DISPLAY_HDR.store(bits, std::sync::atomic::Ordering::Relaxed);
    }
}

/// Asks for the fastest mode at the current resolution if it is faster than the current one.
/// `list` also logs every mode offered.
fn request(list: bool) -> windows_core::Result<Option<(IAsyncOperation<bool>, Mode)>> {
    let hdmi = HdmiDisplayInformation::GetForCurrentView()?;
    let current = Mode::of(&hdmi.GetCurrentDisplayMode()?)?;
    let mut best: Option<(Mode, HdmiDisplayMode)> = None;
    let mut offered = BTreeSet::new();
    for mode in hdmi.GetSupportedDisplayModes()? {
        let Ok(m) = Mode::of(&mode) else { continue };
        offered.insert((m.width, m.height, m.millihertz));
        if m.stereo || (m.width, m.height) != (current.width, current.height) {
            continue;
        }
        if best.as_ref().map_or(true, |(b, _)| m.key(&current) > b.key(&current)) {
            best = Some((m, mode));
        }
    }

    if list {
        let modes: Vec<String> = offered
            .iter()
            .rev()
            .map(|&(w, h, mhz)| format!("{w}x{h} at {} Hz", Rate(mhz)))
            .collect();
        let hdr = match super::display_hdr() {
            Some((true, true)) => "yes (in HDR now)",
            Some((true, false)) => "yes",
            Some((false, _)) => "no",
            None => "unknown",
        };
        diagnostics::line(format_args!(
            "display: now {current}; HDR10 offered by the display: {hdr}; offered: {}",
            modes.join(", ")
        ));
    }

    let Some((fastest, mode)) = best else { return Ok(None) };
    // 59.94 and 60 Hz, or 119.88 and 120 Hz, are the same for a game.
    if fastest.millihertz <= current.millihertz + 500 {
        if list {
            diagnostics::line(format_args!(
                "display: already at the fastest rate for {}x{}",
                current.width, current.height
            ));
        }
        return Ok(None);
    }
    diagnostics::line(format_args!("display: asking for {fastest}"));
    Ok(Some((hdmi.RequestSetCurrentDisplayModeAsync(&mode)?, fastest)))
}
