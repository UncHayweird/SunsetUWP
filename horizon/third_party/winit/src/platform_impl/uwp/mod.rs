//! UWP backend: one `CoreWindow`, driven by its `CoreDispatcher` (unofficial Xbox port).
//!
//! Written for a sideloaded UWP game on Xbox Developer Mode, where a process gets exactly one
//! window from `CoreApplication` and can't make Win32 windows. The event loop must run on the
//! thread that owns that CoreWindow: the one `IFrameworkView::Run` is called on. Everything here
//! comes from the public WinRT API (Windows.UI.Core, Windows.ApplicationModel.Core,
//! Windows.Devices.Input, Windows.Graphics.Display, Windows.Graphics.Display.Core).

use std::fmt;

use smol_str::SmolStr;

use crate::dpi::{PhysicalPosition, PhysicalSize};
use crate::keyboard::{Key, PhysicalKey};

mod diagnostics;
mod display_mode;
mod event_loop;
mod game_input;
mod keyboard;
mod window;

pub(crate) use self::event_loop::{ActiveEventLoop, EventLoop, EventLoopProxy, OwnedDisplayHandle};
pub use self::window::Window;

pub(crate) use crate::cursor::{
    NoCustomCursor as PlatformCustomCursor, NoCustomCursor as PlatformCustomCursorSource,
};
pub(crate) use crate::icon::NoIcon as PlatformIcon;

#[derive(Default, Debug, Copy, Clone, PartialEq, Eq, Hash)]
pub(crate) struct PlatformSpecificEventLoopAttributes {}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct PlatformSpecificWindowAttributes;

/// The CoreWindow is the only window, so every id is the same one.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct WindowId(u64);

impl WindowId {
    pub const fn dummy() -> Self {
        WindowId(0)
    }

    pub(crate) const CORE: WindowId = WindowId(1);
}

impl From<WindowId> for u64 {
    fn from(id: WindowId) -> Self {
        id.0
    }
}

impl From<u64> for WindowId {
    fn from(raw: u64) -> Self {
        WindowId(raw)
    }
}

/// Input devices aren't told apart: one keyboard, one pointer.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct DeviceId;

impl DeviceId {
    pub const fn dummy() -> Self {
        DeviceId
    }
}

#[derive(Clone, Debug)]
pub enum OsError {
    WinRt(windows::core::Error),
    Unsupported(&'static str),
}

impl From<windows::core::Error> for OsError {
    fn from(error: windows::core::Error) -> Self {
        OsError::WinRt(error)
    }
}

impl fmt::Display for OsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            OsError::WinRt(error) => write!(f, "{error}"),
            OsError::Unsupported(what) => f.write_str(what),
        }
    }
}

/// The screen: the console's video output, as the HDMI mode and the CoreWindow describe it.
#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct MonitorHandle {
    pub(crate) size: (u32, u32),
    pub(crate) refresh_rate_millihertz: Option<u32>,
    pub(crate) bit_depth: u16,
}

impl MonitorHandle {
    pub fn name(&self) -> Option<String> {
        Some("Display".to_string())
    }

    pub fn size(&self) -> PhysicalSize<u32> {
        PhysicalSize::new(self.size.0, self.size.1)
    }

    pub fn position(&self) -> PhysicalPosition<i32> {
        PhysicalPosition::new(0, 0)
    }

    pub fn scale_factor(&self) -> f64 {
        1.0
    }

    pub fn refresh_rate_millihertz(&self) -> Option<u32> {
        self.refresh_rate_millihertz
    }

    pub fn video_modes(&self) -> impl Iterator<Item = VideoModeHandle> {
        std::iter::once(VideoModeHandle { monitor: self.clone() })
    }
}

/// The one mode: the current one. At start the backend asks the console for its fastest refresh
/// rate at the current resolution (`display_mode`); the app can't pick another mode.
#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub struct VideoModeHandle {
    monitor: MonitorHandle,
}

impl VideoModeHandle {
    pub fn size(&self) -> PhysicalSize<u32> {
        self.monitor.size()
    }

    pub fn bit_depth(&self) -> u16 {
        self.monitor.bit_depth
    }

    pub fn refresh_rate_millihertz(&self) -> u32 {
        self.monitor.refresh_rate_millihertz.unwrap_or(60_000)
    }

    pub fn monitor(&self) -> MonitorHandle {
        self.monitor.clone()
    }
}

#[derive(Debug, Clone, Eq, PartialEq, Hash)]
pub struct KeyEventExtra {
    pub key_without_modifiers: Key,
    pub text_with_all_modifiers: Option<SmolStr>,
}

/// `winit::platform::windows::set_controller_as_keys`.
pub(crate) fn set_controller_as_keys(on: bool) {
    keyboard::CONTROLLER_AS_KEYS.store(on, std::sync::atomic::Ordering::Relaxed);
}

/// `winit::platform::windows::pump_window`. The CoreWindow's handlers only queue what happened,
/// and the app's handlers never run inside `ProcessEvents` (`event_loop`), so this runs no app
/// code; the loop hands the queued events over when it next comes round.
pub(crate) fn pump_window() -> Option<bool> {
    use windows::UI::Core::{CoreProcessEventsOption, CoreWindow};

    let window = CoreWindow::GetForCurrentThread().ok()?;
    window.Dispatcher().ok()?.ProcessEvents(CoreProcessEventsOption::ProcessAllIfPresent).ok()?;
    diagnostics::handled();
    window.Visible().ok()
}

/// The system said the CoreWindow is hidden (`VisibilityChanged`), as of the handler itself, not
/// of the loop's next round. False until it says so: the window starts hidden and the app draws
/// its first frames to show it.
pub(crate) static WINDOW_HIDDEN: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

/// `winit::platform::windows::window_hidden`.
pub(crate) fn window_hidden() -> bool {
    WINDOW_HIDDEN.load(std::sync::atomic::Ordering::Relaxed)
}

/// GameInput has reported a mouse's movement or click (`game_input`).
pub(crate) static MOUSE_SEEN: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

/// `winit::platform::windows::mouse_seen`.
pub(crate) fn mouse_seen() -> bool {
    MOUSE_SEEN.load(std::sync::atomic::Ordering::Relaxed)
}

/// The display's HDR10 ability as last read (`display_mode::read_hdr`): 0 not read yet, else
/// bit 0 set plus bit 1 for "capable" and bit 2 for "active".
pub(crate) static DISPLAY_HDR: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

/// `winit::platform::windows::display_hdr`: (capable, active), or `None` before the first read.
pub(crate) fn display_hdr() -> Option<(bool, bool)> {
    let bits = DISPLAY_HDR.load(std::sync::atomic::Ordering::Relaxed);
    (bits & 1 != 0).then_some((bits & 2 != 0, bits & 4 != 0))
}

/// `winit::platform::windows::stage`.
pub(crate) fn stage(name: &'static str) {
    diagnostics::stage(name);
}

pub(crate) fn scancode_to_physicalkey(scancode: u32) -> PhysicalKey {
    keyboard::scancode_to_physicalkey(scancode)
}

pub(crate) fn physicalkey_to_scancode(physical_key: PhysicalKey) -> Option<u32> {
    keyboard::physicalkey_to_scancode(physical_key)
}
