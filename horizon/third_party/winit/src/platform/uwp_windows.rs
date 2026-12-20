//! `winit::platform::windows` for a UWP build (unofficial Xbox port).
//!
//! A UWP app has one CoreWindow and no task bar or Win32 message loop, so the desktop Windows
//! extensions don't apply. This module keeps the few that code shared with desktop Windows names,
//! so that code compiles unchanged; each one does nothing.

use crate::event_loop::EventLoopBuilder;
use crate::icon::Icon;
use crate::window::{Window, WindowAttributes};

/// Desktop Windows window extensions; no-ops on UWP.
pub trait WindowExtWindows {
    /// The task bar icon. A UWP app's tile comes from its package, so this does nothing.
    fn set_taskbar_icon(&self, taskbar_icon: Option<Icon>);
}

impl WindowExtWindows for Window {
    #[inline]
    fn set_taskbar_icon(&self, _taskbar_icon: Option<Icon>) {}
}

/// Desktop Windows window-attribute extensions; no-ops on UWP.
pub trait WindowAttributesExtWindows {
    /// The task bar icon. A UWP app's tile comes from its package, so this does nothing.
    fn with_taskbar_icon(self, taskbar_icon: Option<Icon>) -> Self;
}

impl WindowAttributesExtWindows for WindowAttributes {
    #[inline]
    fn with_taskbar_icon(self, _taskbar_icon: Option<Icon>) -> Self {
        self
    }
}

/// Desktop Windows event-loop extensions; no-ops on UWP.
pub trait EventLoopBuilderExtWindows {
    /// The UWP loop always runs on the thread that owns the CoreWindow, so this does nothing.
    fn with_any_thread(&mut self, any_thread: bool) -> &mut Self;
}

impl<T> EventLoopBuilderExtWindows for EventLoopBuilder<T> {
    #[inline]
    fn with_any_thread(&mut self, _any_thread: bool) -> &mut Self {
        self
    }
}

/// Unofficial Xbox port: whether the controller's A and B buttons, D-pad and left stick, which the
/// CoreWindow also reports as keys, reach the app as Enter, Escape and the arrow keys. Off at
/// first: the game reads controllers through Windows.Gaming.Input. A screen shown before it does
/// turns this on, and back off when the game takes the controllers.
pub fn set_controller_as_keys(on: bool) {
    crate::platform_impl::set_controller_as_keys(on);
}

/// Unofficial Xbox port: lets the CoreWindow handle the messages waiting for it, from inside one
/// of the app's handlers that runs for seconds, so its activation completes and it shows. It
/// runs none of the app's code: what happened reaches the app as events when the loop next comes
/// round. Returns whether the window is visible now; `None` off the CoreWindow's thread (where
/// nothing happens) or when the dispatcher refuses.
pub fn pump_window() -> Option<bool> {
    crate::platform_impl::pump_window()
}

/// Unofficial Xbox port: whether the system has said the CoreWindow is hidden (another app or the
/// Home screen covers it). The system stops showing a hidden window's frames, so one that keeps
/// presenting them ends up waiting inside the swap chain, on the thread the suspend that follows
/// needs. Known from the moment the window's messages are handled, before the loop hands on
/// `WindowEvent::Occluded`. False at the start, until the system says otherwise.
pub fn window_hidden() -> bool {
    crate::platform_impl::window_hidden()
}

/// Unofficial Xbox port: whether a USB mouse has moved or clicked. The console gives the
/// CoreWindow no pointer, so the mouse comes through GameInput and the system draws no cursor:
/// the app draws its own over its menus once this is true.
pub fn mouse_seen() -> bool {
    crate::platform_impl::mouse_seen()
}

/// Unofficial Xbox port: what the console's display can do with HDR10, read from its HDMI modes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DisplayHdr {
    /// A mode at the current resolution supports SMPTE ST 2084 (PQ): the display takes HDR10.
    pub capable: bool,
    /// The current mode is BT.2020 with at least 30 bits per pixel: the console is in HDR now.
    pub active: bool,
}

/// Unofficial Xbox port: the display's HDR10 ability ([`DisplayHdr`]), read on the CoreWindow's
/// thread when the event loop is made and each time the video mode changes. `None` if it
/// couldn't be read (no HDMI display information).
pub fn display_hdr() -> Option<DisplayHdr> {
    crate::platform_impl::display_hdr().map(|(capable, active)| DisplayHdr { capable, active })
}

/// Unofficial Xbox port: names what the CoreWindow's thread is doing inside one of the app's
/// handlers (`"presenting the frame"`), for the log's note about an event loop that stopped
/// coming round. The loop names its own steps. Does nothing on another thread.
pub fn stage(name: &'static str) {
    crate::platform_impl::stage(name);
}
