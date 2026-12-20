//! The event loop: WinRT handlers record what happens to the CoreWindow, and `run` hands it to
//! the app as winit events.
//!
//! The handlers only push plain data onto a queue; the app's handler is never called from inside
//! a WinRT callback. `run` pumps the CoreWindow's dispatcher (`CoreDispatcher::ProcessEvents`),
//! which calls those handlers, then turns the queue into winit events.

use std::cell::Cell;
use std::collections::VecDeque;
use std::marker::PhantomData;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex, MutexGuard};
use std::thread::{self, ThreadId};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use smol_str::SmolStr;
use windows::ApplicationModel::Core::CoreApplication;
use windows::ApplicationModel::{
    EnteredBackgroundEventArgs, LeavingBackgroundEventArgs, SuspendingDeferral, SuspendingEventArgs,
};
use windows::Devices::Input::{MouseDevice, MouseEventArgs};
use windows::Foundation::{DateTime, EventHandler, TypedEventHandler};
use windows::Graphics::Display::Core::HdmiDisplayInformation;
use windows::Graphics::Display::DisplayInformation;
use windows::UI::Core::{
    AcceleratorKeyEventArgs, BackRequestedEventArgs, CharacterReceivedEventArgs, CoreAcceleratorKeyEventType,
    CoreCursor, CoreCursorType, CoreDispatcher, CoreDispatcherPriority, CorePhysicalKeyStatus,
    CoreProcessEventsOption, CoreWindow, CoreWindowActivationState, CoreWindowEventArgs,
    DispatchedHandler, KeyEventArgs, PointerEventArgs, SystemNavigationManager,
    VisibilityChangedEventArgs, WindowActivatedEventArgs, WindowSizeChangedEventArgs,
};
use windows_core::{IInspectable, Interface, Ref};

use crate::dpi::{PhysicalPosition, PhysicalSize};
use crate::error::EventLoopError;
use crate::event::{
    self, DeviceEvent, ElementState, Event, Ime, KeyEvent, Modifiers, MouseButton, MouseScrollDelta,
    StartCause, TouchPhase, WindowEvent,
};
use crate::event_loop::{self, ControlFlow, DeviceEvents};
use crate::keyboard::{Key, KeyCode, KeyLocation, ModifiersState, PhysicalKey};
use crate::window::{
    CursorGrabMode, CustomCursor as RootCustomCursor, CustomCursorSource, Theme,
    WindowId as RootWindowId,
};

use super::diagnostics::{self, Diagnostics, Kind};
use super::{
    keyboard, DeviceId, KeyEventExtra, MonitorHandle, OsError, PlatformSpecificEventLoopAttributes,
    WindowId,
};

/// What a WinRT handler saw, kept as plain data until `run` hands it on.
enum Raw {
    /// The CoreWindow's new size, in view pixels.
    Resized { width: f32, height: f32 },
    Visible(bool),
    Focused(bool),
    Closed,
    Key { vk: i32, status: CorePhysicalKeyStatus, pressed: bool },
    /// A controller or remote button, which the CoreWindow also reports as a key. Only logged:
    /// the game reads controllers itself.
    ControllerKey { vk: i32, pressed: bool },
    /// One UTF-16 code unit from `CharacterReceived`.
    Char(u32),
    /// `device` is the `PointerDeviceType` (0 touch, 1 pen, 2 mouse), for the log.
    Pointer { kind: PointerKind, x: f32, y: f32, buttons: u8, device: i32 },
    Wheel { delta: i32, horizontal: bool },
    MouseMotion { x: i32, y: i32 },
    /// `left` is the time the system gave before its deadline, as of `at`. The deferral waits in
    /// `Shared::suspend`.
    Suspending { left: Option<Duration>, at: Instant },
    Resuming,
}

/// How long before the system's deadline a suspend the loop hasn't reached is let go, and the
/// bounds on that wait (also the wait when the system names no deadline: the upper one).
const SUSPEND_MARGIN: Duration = Duration::from_millis(1500);
const SUSPEND_WAIT: (Duration, Duration) =
    (Duration::from_millis(500), Duration::from_millis(3500));

thread_local! {
    /// While the loop waits in `ProcessEvents`: the app's `Suspended` handler, for a `Suspending`
    /// event the dispatcher raises inside that wait. Build 22 showed the console raises it on the
    /// window's thread from inside `ProcessEvents`, which doesn't return while the suspend's
    /// deferral is outstanding, so the loop could never hand the queued suspend to the app. The
    /// app is in none of its handlers during the wait, so calling this one there is safe.
    static SAVE_IN_WAIT: Cell<Option<*mut (dyn FnMut() + 'static)>> = const { Cell::new(None) };
}

/// Sets `SAVE_IN_WAIT` for the life of a wait, and clears it however the wait ends.
struct SaveInWait;

impl SaveInWait {
    fn set(save: &mut dyn FnMut()) -> Self {
        let save: *mut (dyn FnMut() + '_) = save;
        // SAFETY: only the lifetime is erased. The guard clears the pointer before `save`'s
        // borrow ends, and only this thread can read it.
        let save: *mut (dyn FnMut() + 'static) = unsafe { std::mem::transmute(save) };
        SAVE_IN_WAIT.with(|cell| cell.set(Some(save)));
        SaveInWait
    }
}

impl Drop for SaveInWait {
    fn drop(&mut self) {
        SAVE_IN_WAIT.with(|cell| cell.set(None));
    }
}

/// Tells the unofficial Xbox port's host that the suspend is handed back to the system (the
/// app's save is done, or the system goes on without it): its run state, `SUNSET_RUN_STATE`, says
/// `suspended`, so a process the system ends from here on is not taken for a crash. Until then it
/// says `suspending`, and a crash in the save is kept as one.
fn mark_suspended() {
    if let Some(path) = std::env::var_os("SUNSET_RUN_STATE") {
        let _ = std::fs::write(path, "suspended");
    }
}

/// Runs the app's `Suspended` handler now if the loop is waiting on this thread; false if it
/// isn't (another thread, or inside one of the app's handlers, as during `pump_window`).
fn save_in_wait() -> bool {
    let Some(save) = SAVE_IN_WAIT.with(|cell| cell.take()) else { return false };
    let previous = diagnostics::current_stage();
    diagnostics::stage("the app's suspend handler (saving, inside the system's event)");
    // SAFETY: set by `SaveInWait` for the wait this runs inside, on this thread; taken out of the
    // cell while it runs, so it can't be entered twice.
    unsafe { (*save)() };
    SAVE_IN_WAIT.with(|cell| cell.set(Some(save)));
    diagnostics::stage(previous);
    true
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PointerKind {
    Moved,
    Entered,
    Exited,
}

const BUTTONS: [(u8, MouseButton); 5] = [
    (1 << 0, MouseButton::Left),
    (1 << 1, MouseButton::Right),
    (1 << 2, MouseButton::Middle),
    (1 << 3, MouseButton::Back),
    (1 << 4, MouseButton::Forward),
];

/// The window's state, shared between the loop (on the CoreWindow's thread) and `Window`, which
/// the app may use from any thread.
pub(crate) struct WindowState {
    /// The CoreWindow's size, in physical pixels.
    pub(crate) size: PhysicalSize<u32>,
    pub(crate) scale_factor: f64,
    pub(crate) focused: bool,
    pub(crate) visible: bool,
    pub(crate) title: String,
    pub(crate) cursor_visible: bool,
    pub(crate) cursor_grab: CursorGrabMode,
    /// The cursor settings changed and the loop hasn't applied them to the CoreWindow yet.
    pub(crate) cursor_dirty: bool,
}

pub(crate) struct Shared {
    /// The thread that owns the CoreWindow, which `run` must run on.
    pub(crate) ui_thread: ThreadId,
    pub(crate) dispatcher: CoreDispatcher,
    /// The CoreWindow's `ICoreWindow` pointer. One reference to it is held for the life of the
    /// process (the CoreWindow lives that long anyway), so the pointer stays valid; it's kept as
    /// a number because `CoreWindow` itself may only be used on its own thread.
    pub(crate) core_window: usize,
    /// The display as last read: `display_mode` changes its refresh rate after the start.
    monitor: Mutex<MonitorHandle>,
    pub(crate) state: Mutex<WindowState>,
    pub(crate) redraw_requested: AtomicBool,
    /// The app holds a `Window` (there can be only one: the CoreWindow).
    pub(crate) window_exists: AtomicBool,
    /// A `Window` was made and the loop hasn't sent its first events yet.
    pub(crate) window_created: AtomicBool,
    /// `EventLoopProxy` sent something since the loop last looked.
    user_event_pending: AtomicBool,
    queue: Mutex<VecDeque<Raw>>,
    /// The deferral of a suspend the app hasn't saved for yet. The loop takes it when it hands
    /// the suspend to the app; a loop that doesn't get there in time loses it to the suspend's
    /// own thread, which lets the system go on (`register`).
    suspend: Mutex<Option<SuspendingDeferral>>,
    /// What reached the loop, for the port's log.
    pub(crate) diagnostics: Arc<Diagnostics>,
    /// GameInput reads the mouse (`game_input`), so `MouseDevice::MouseMoved` would count its
    /// motion twice if the console ever sent it.
    game_input_mouse: AtomicBool,
}

impl Shared {
    pub(crate) fn state(&self) -> MutexGuard<'_, WindowState> {
        self.state.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub(crate) fn monitor(&self) -> MonitorHandle {
        self.monitor.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).clone()
    }

    pub(super) fn set_monitor(&self, monitor: MonitorHandle) {
        *self.monitor.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = monitor;
    }

    fn push(&self, raw: Raw) {
        self.queue.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).push_back(raw);
    }

    fn take_queue(&self) -> VecDeque<Raw> {
        std::mem::take(&mut *self.queue.lock().unwrap_or_else(|poisoned| poisoned.into_inner()))
    }

    fn queue_is_empty(&self) -> bool {
        self.queue.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).is_empty()
    }

    fn take_suspend(&self) -> Option<SuspendingDeferral> {
        self.suspend.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).take()
    }

    /// While the window is said to be hidden: asks the CoreWindow itself, and queues the change
    /// if it is visible after all, so a `VisibilityChanged` that never came can't leave the app
    /// without frames.
    fn recheck_hidden(&self) {
        if !super::WINDOW_HIDDEN.load(Ordering::Relaxed) {
            return;
        }
        if self.core_window().and_then(|window| window.Visible().ok()) == Some(true) {
            diagnostics::line(format_args!(
                "the CoreWindow says it is visible, and no event said so"
            ));
            super::WINDOW_HIDDEN.store(false, Ordering::Relaxed);
            self.push(Raw::Visible(true));
        }
    }

    pub(crate) fn on_ui_thread(&self) -> bool {
        thread::current().id() == self.ui_thread
    }

    /// Wakes the loop if it's waiting in `ProcessEvents`, by queueing an empty callback.
    pub(crate) fn wake(&self) {
        let _ = self
            .dispatcher
            .RunAsync(CoreDispatcherPriority::Normal, &DispatchedHandler::new(|| Ok(())));
    }

    /// Asks for a redraw; from another thread this also wakes the loop.
    pub(crate) fn request_redraw(&self) {
        let was = self.redraw_requested.swap(true, Ordering::AcqRel);
        if !was && !self.on_ui_thread() {
            self.wake();
        }
    }

    /// The CoreWindow, on its own thread.
    fn core_window(&self) -> Option<CoreWindow> {
        if !self.on_ui_thread() {
            return None;
        }
        let raw = self.core_window as *mut std::ffi::c_void;
        // SAFETY: `core_window` is an `ICoreWindow` pointer with a reference this struct keeps
        // for the life of the process, and this is the window's own thread.
        unsafe { CoreWindow::from_raw_borrowed(&raw).cloned() }
    }

    /// Shows or hides the pointer. Hiding it (a null cursor) also makes the mouse relative:
    /// the pointer stays put and `MouseDevice::MouseMoved` reports the motion.
    fn apply_cursor(&self) {
        let (visible, grab) = {
            let mut state = self.state();
            if !state.cursor_dirty {
                return;
            }
            state.cursor_dirty = false;
            (state.cursor_visible, state.cursor_grab)
        };
        let Some(window) = self.core_window() else { return };
        let shown = visible && grab == CursorGrabMode::None;
        let result = if shown {
            CoreCursor::CreateCursor(CoreCursorType::Arrow, 0)
                .and_then(|cursor| window.SetPointerCursor(&cursor))
        } else {
            window.SetPointerCursor(None)
        };
        static LOGGED: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        if LOGGED.fetch_add(1, Ordering::Relaxed) < 20 {
            diagnostics::line(format_args!(
                "pointer {} (visible {visible}, grab {grab:?}): {}",
                if shown { "shown as an arrow" } else { "hidden" },
                match &result {
                    Ok(()) => "done".to_string(),
                    Err(error) => format!("failed: {error}"),
                }
            ));
        }
    }
}

/// The WinRT handlers this loop registered, removed again when it's dropped.
struct Registrations {
    window: CoreWindow,
    dispatcher: CoreDispatcher,
    mouse: Option<(MouseDevice, i64)>,
    navigation: Option<(SystemNavigationManager, i64)>,
    window_tokens: Vec<(fn(&CoreWindow, i64) -> windows_core::Result<()>, i64)>,
    accelerator: Option<i64>,
    suspending: Option<i64>,
    resuming: Option<i64>,
    /// `EnteredBackground` and `LeavingBackground`, which are only logged.
    background: [Option<i64>; 2],
}

impl Drop for Registrations {
    fn drop(&mut self) {
        for (remove, token) in self.window_tokens.drain(..) {
            let _ = remove(&self.window, token);
        }
        if let Some(token) = self.accelerator {
            let _ = self.dispatcher.RemoveAcceleratorKeyActivated(token);
        }
        if let Some((mouse, token)) = self.mouse.take() {
            let _ = mouse.RemoveMouseMoved(token);
        }
        if let Some((navigation, token)) = self.navigation.take() {
            let _ = navigation.RemoveBackRequested(token);
        }
        if let Some(token) = self.suspending {
            let _ = CoreApplication::RemoveSuspending(token);
        }
        if let Some(token) = self.resuming {
            let _ = CoreApplication::RemoveResuming(token);
        }
        if let Some(token) = self.background[0] {
            let _ = CoreApplication::RemoveEnteredBackground(token);
        }
        if let Some(token) = self.background[1] {
            let _ = CoreApplication::RemoveLeavingBackground(token);
        }
    }
}

fn os(error: windows::core::Error) -> EventLoopError {
    EventLoopError::Os(os_error!(OsError::WinRt(error)))
}

fn pointer_buttons(point: &windows::UI::Input::PointerPoint) -> u8 {
    let Ok(properties) = point.Properties() else { return 0 };
    let mut buttons = 0;
    for (bit, pressed) in [
        (1 << 0, properties.IsLeftButtonPressed()),
        (1 << 1, properties.IsRightButtonPressed()),
        (1 << 2, properties.IsMiddleButtonPressed()),
        (1 << 3, properties.IsXButton1Pressed()),
        (1 << 4, properties.IsXButton2Pressed()),
    ] {
        if pressed.unwrap_or(false) {
            buttons |= bit;
        }
    }
    buttons
}

fn pointer_event(args: &PointerEventArgs, kind: PointerKind) -> Option<Raw> {
    let point = args.CurrentPoint().ok()?;
    let position = point.Position().ok()?;
    let device = point.PointerDevice().and_then(|d| d.PointerDeviceType()).map_or(-1, |t| t.0);
    Some(Raw::Pointer {
        kind,
        x: position.X,
        y: position.Y,
        buttons: pointer_buttons(&point),
        device,
    })
}

pub(super) fn monitor() -> MonitorHandle {
    let mut monitor = MonitorHandle { size: (1920, 1080), refresh_rate_millihertz: None, bit_depth: 24 };
    let hdmi = HdmiDisplayInformation::GetForCurrentView();
    if let Ok(hdmi) = &hdmi {
        super::display_mode::read_hdr(hdmi);
    }
    if let Ok(mode) = hdmi.and_then(|hdmi| hdmi.GetCurrentDisplayMode()) {
        if let (Ok(width), Ok(height)) =
            (mode.ResolutionWidthInRawPixels(), mode.ResolutionHeightInRawPixels())
        {
            monitor.size = (width, height);
        }
        if let Ok(rate) = mode.RefreshRate() {
            monitor.refresh_rate_millihertz = Some((rate * 1000.0).round() as u32);
        }
        if let Ok(bits) = mode.BitsPerPixel() {
            monitor.bit_depth = bits;
        }
    } else if let Ok(info) = DisplayInformation::GetForCurrentView() {
        if let (Ok(width), Ok(height)) = (info.ScreenWidthInRawPixels(), info.ScreenHeightInRawPixels()) {
            monitor.size = (width, height);
        }
    }
    monitor
}

fn scale_factor() -> f64 {
    DisplayInformation::GetForCurrentView()
        .and_then(|info| info.RawPixelsPerViewPixel())
        .ok()
        .filter(|scale| scale.is_finite() && *scale > 0.0)
        .unwrap_or(1.0)
}

fn physical_size(width: f32, height: f32, scale: f64) -> PhysicalSize<u32> {
    PhysicalSize::new(
        ((width as f64) * scale).round().max(1.0) as u32,
        ((height as f64) * scale).round().max(1.0) as u32,
    )
}

/// Which modifier keys are down, left and right apart.
#[derive(Default, Clone, Copy, PartialEq, Eq)]
struct ModifierKeys {
    shift: [bool; 2],
    control: [bool; 2],
    alt: [bool; 2],
    super_key: [bool; 2],
}

impl ModifierKeys {
    /// Records a modifier key going down or up; false if `code` isn't a modifier.
    fn set(&mut self, code: KeyCode, pressed: bool) -> bool {
        let slot = match code {
            KeyCode::ShiftLeft => &mut self.shift[0],
            KeyCode::ShiftRight => &mut self.shift[1],
            KeyCode::ControlLeft => &mut self.control[0],
            KeyCode::ControlRight => &mut self.control[1],
            KeyCode::AltLeft => &mut self.alt[0],
            KeyCode::AltRight => &mut self.alt[1],
            KeyCode::SuperLeft => &mut self.super_key[0],
            KeyCode::SuperRight => &mut self.super_key[1],
            _ => return false,
        };
        *slot = pressed;
        true
    }

    fn state(&self) -> ModifiersState {
        let mut state = ModifiersState::empty();
        state.set(ModifiersState::SHIFT, self.shift[0] || self.shift[1]);
        state.set(ModifiersState::CONTROL, self.control[0] || self.control[1]);
        state.set(ModifiersState::ALT, self.alt[0] || self.alt[1]);
        state.set(ModifiersState::SUPER, self.super_key[0] || self.super_key[1]);
        state
    }
}

/// What the loop remembers between events.
#[derive(Default)]
struct InputState {
    modifiers: ModifierKeys,
    buttons: u8,
    cursor: Option<PhysicalPosition<f64>>,
    /// A high surrogate waiting for its low half.
    high_surrogate: Option<u16>,
}

pub struct EventLoop<T: 'static> {
    window_target: event_loop::ActiveEventLoop,
    user_events_sender: mpsc::Sender<T>,
    user_events_receiver: mpsc::Receiver<T>,
    _registrations: Registrations,
}

impl<T: 'static> EventLoop<T> {
    pub(crate) fn new(_: &PlatformSpecificEventLoopAttributes) -> Result<Self, EventLoopError> {
        let window = CoreWindow::GetForCurrentThread().map_err(|_| {
            EventLoopError::Os(os_error!(OsError::Unsupported(
                "no CoreWindow on this thread: start the game from IFrameworkView::Run"
            )))
        })?;
        let dispatcher = window.Dispatcher().map_err(os)?;
        // Take down the splash screen now, in case the app is slow to make its window.
        let _ = window.Activate();

        let scale = scale_factor();
        let bounds = window.Bounds().map_err(os)?;
        let shared = Arc::new(Shared {
            ui_thread: thread::current().id(),
            dispatcher: dispatcher.clone(),
            core_window: window.clone().into_raw() as usize,
            monitor: Mutex::new(monitor()),
            state: Mutex::new(WindowState {
                size: physical_size(bounds.Width, bounds.Height, scale),
                scale_factor: scale,
                focused: true,
                visible: window.Visible().unwrap_or(true),
                title: String::new(),
                cursor_visible: true,
                cursor_grab: CursorGrabMode::None,
                // Set the arrow at the start: on Xbox the CoreWindow may start without a cursor.
                cursor_dirty: true,
            }),
            redraw_requested: AtomicBool::new(false),
            window_exists: AtomicBool::new(false),
            window_created: AtomicBool::new(false),
            user_event_pending: AtomicBool::new(false),
            queue: Mutex::new(VecDeque::new()),
            suspend: Mutex::new(None),
            diagnostics: Diagnostics::new(),
            game_input_mouse: AtomicBool::new(false),
        });

        let registrations = register(&window, &dispatcher, &shared).map_err(os)?;
        let (user_events_sender, user_events_receiver) = mpsc::channel();

        Ok(Self {
            window_target: event_loop::ActiveEventLoop {
                p: ActiveEventLoop {
                    shared,
                    control_flow: Cell::new(ControlFlow::default()),
                    exit: Cell::new(false),
                },
                _marker: PhantomData,
            },
            user_events_sender,
            user_events_receiver,
            _registrations: registrations,
        })
    }

    pub fn window_target(&self) -> &event_loop::ActiveEventLoop {
        &self.window_target
    }

    pub fn create_proxy(&self) -> EventLoopProxy<T> {
        EventLoopProxy {
            user_events_sender: self.user_events_sender.clone(),
            shared: self.window_target.p.shared.clone(),
        }
    }

    pub fn run<F>(self, mut handler: F) -> Result<(), EventLoopError>
    where
        F: FnMut(Event<T>, &event_loop::ActiveEventLoop),
    {
        let target = &self.window_target;
        let shared = target.p.shared.clone();
        if !shared.on_ui_thread() {
            return Err(EventLoopError::Os(os_error!(OsError::Unsupported(
                "the event loop must run on the CoreWindow's thread"
            ))));
        }

        let mut input = InputState::default();
        let mut display = super::display_mode::Fastest::new();
        let mut mouse = super::game_input::Mouse::open();
        shared.game_input_mouse.store(mouse.is_some(), Ordering::Relaxed);
        // The pointer GameInput moves, in view pixels; it starts in the middle of the window.
        let mut pointer: Option<(f32, f32)> = None;
        let mut start_cause = StartCause::Init;
        {
            let state = shared.state();
            diagnostics::line(format_args!(
                "event loop started on the CoreWindow's thread: {}x{} pixels, scale {}, focused {}, \
                 visible {}",
                state.size.width,
                state.size.height,
                state.scale_factor,
                state.focused,
                state.visible
            ));
        }
        shared.diagnostics.watch();

        'main: loop {
            {
                let (focused, visible) = {
                    let state = shared.state();
                    (state.focused, state.visible)
                };
                shared.diagnostics.beat(focused, visible);
            }
            diagnostics::stage("the app's NewEvents handler");
            handler(Event::NewEvents(start_cause), target);
            if start_cause == StartCause::Init {
                diagnostics::stage("the app's first Resumed handler");
                handler(Event::Resumed, target);
            }
            diagnostics::stage("the app's handlers for queued events");
            shared.recheck_hidden();

            while let Ok(event) = self.user_events_receiver.try_recv() {
                handler(Event::UserEvent(event), target);
            }

            self.announce_window(&shared, &mut handler);

            if let Some(mouse) = mouse.as_mut() {
                read_mouse(mouse, &shared, &mut pointer);
            }
            let queue = shared.take_queue();
            if self.dispatch(queue, &shared, &mut input, &mut handler) {
                break 'main;
            }
            self.announce_window(&shared, &mut handler);
            shared.apply_cursor();
            display.poll(&shared);

            if shared.window_exists.load(Ordering::Acquire)
                && shared.redraw_requested.swap(false, Ordering::AcqRel)
            {
                shared.diagnostics.event(Kind::Frame, || "RedrawRequested sent".into());
                diagnostics::stage("the app's RedrawRequested handler");
                handler(window_event(WindowEvent::RedrawRequested), target);
            }

            diagnostics::stage("the app's AboutToWait handler");
            handler(Event::AboutToWait, target);
            diagnostics::stage("the loop, between the app's handlers");
            shared.apply_cursor();

            if target.p.exiting() {
                break 'main;
            }

            let control_flow = target.p.control_flow();
            let mut save = || handler(Event::Suspended, target);
            start_cause = {
                let _save = SaveInWait::set(&mut save);
                self.wait(&shared, control_flow)
            };
            if target.p.exiting() {
                break 'main;
            }
        }

        shared.diagnostics.stop();
        diagnostics::line(format_args!("event loop exiting"));
        handler(Event::LoopExiting, target);
        Ok(())
    }

    /// The first events for a window the app just made.
    fn announce_window<F>(&self, shared: &Shared, handler: &mut F)
    where
        F: FnMut(Event<T>, &event_loop::ActiveEventLoop),
    {
        if !shared.window_created.swap(false, Ordering::AcqRel) {
            return;
        }
        let (size, focused) = {
            let state = shared.state();
            (state.size, state.focused)
        };
        let target = &self.window_target;
        handler(window_event(WindowEvent::Resized(size)), target);
        handler(window_event(WindowEvent::Focused(focused)), target);
        shared.redraw_requested.store(true, Ordering::Release);
    }

    /// Hands queued events to the app; true when the window closed.
    fn dispatch<F>(
        &self,
        mut queue: VecDeque<Raw>,
        shared: &Shared,
        input: &mut InputState,
        handler: &mut F,
    ) -> bool
    where
        F: FnMut(Event<T>, &event_loop::ActiveEventLoop),
    {
        let target = &self.window_target;
        let has_window = shared.window_exists.load(Ordering::Acquire);
        let send = |event: WindowEvent, handler: &mut F| {
            if has_window {
                handler(window_event(event), target);
            }
        };

        while let Some(raw) = queue.pop_front() {
            match raw {
                Raw::Resized { width, height } => {
                    let scale = scale_factor();
                    let size = physical_size(width, height, scale);
                    let changed = {
                        let mut state = shared.state();
                        let changed = state.size != size;
                        state.size = size;
                        state.scale_factor = scale;
                        changed
                    };
                    if changed {
                        send(WindowEvent::Resized(size), handler);
                        shared.redraw_requested.store(true, Ordering::Release);
                    }
                },
                Raw::Visible(visible) => {
                    diagnostics::line(format_args!("window visible: {visible}"));
                    shared.state().visible = visible;
                    send(WindowEvent::Occluded(!visible), handler);
                },
                Raw::Focused(focused) => {
                    let changed = {
                        let mut state = shared.state();
                        let changed = state.focused != focused;
                        state.focused = focused;
                        changed
                    };
                    if !focused && input.modifiers != ModifierKeys::default() {
                        input.modifiers = ModifierKeys::default();
                        send(WindowEvent::ModifiersChanged(Modifiers::from(ModifiersState::empty())), handler);
                    }
                    if changed {
                        diagnostics::line(format_args!("window focused: {focused}"));
                        send(WindowEvent::Focused(focused), handler);
                    }
                    if focused {
                        // The system may have put the pointer back while the game was away.
                        shared.state().cursor_dirty = true;
                    }
                },
                Raw::Closed => {
                    diagnostics::line(format_args!("window closed"));
                    send(WindowEvent::CloseRequested, handler);
                    send(WindowEvent::Destroyed, handler);
                    return true;
                },
                Raw::Key { vk, status, pressed } => {
                    shared.diagnostics.event(Kind::Key, || {
                        format!(
                            "virtual key {vk}, scan code {:#x}{}, {}",
                            status.ScanCode,
                            if status.IsExtendedKey { " (extended)" } else { "" },
                            if pressed { "pressed" } else { "released" }
                        )
                    });
                    // Text typed with this key arrives as `CharacterReceived` right after it.
                    let mut units = Vec::new();
                    if pressed {
                        while let Some(Raw::Char(unit)) = queue.front() {
                            units.push(*unit);
                            queue.pop_front();
                        }
                    }
                    let typed = (!units.is_empty()).then(|| decode(input, &units)).flatten();
                    let (event, modifiers_changed) = key_event(input, vk, status, pressed, typed);
                    if modifiers_changed {
                        send(
                            WindowEvent::ModifiersChanged(Modifiers::from(input.modifiers.state())),
                            handler,
                        );
                    }
                    send(
                        WindowEvent::KeyboardInput {
                            device_id: device_id(),
                            event,
                            is_synthetic: false,
                        },
                        handler,
                    );
                },
                Raw::ControllerKey { vk, pressed } => {
                    let key = keyboard::CONTROLLER_AS_KEYS
                        .load(Ordering::Relaxed)
                        .then(|| keyboard::controller_key(vk))
                        .flatten();
                    shared.diagnostics.event(Kind::ControllerKey, || {
                        format!(
                            "virtual key {vk}, {} ({})",
                            if pressed { "pressed" } else { "released" },
                            match key {
                                Some((code, _)) => format!("passed on as {code:?}"),
                                None => "not passed on: the game reads controllers through \
                                         Windows.Gaming.Input"
                                    .to_string(),
                            }
                        )
                    });
                    if let Some((code, named)) = key {
                        let event = KeyEvent {
                            physical_key: PhysicalKey::Code(code),
                            logical_key: Key::Named(named),
                            text: None,
                            location: KeyLocation::Standard,
                            state: if pressed {
                                ElementState::Pressed
                            } else {
                                ElementState::Released
                            },
                            repeat: false,
                            platform_specific: KeyEventExtra {
                                key_without_modifiers: Key::Named(named),
                                text_with_all_modifiers: None,
                            },
                        };
                        send(
                            WindowEvent::KeyboardInput {
                                device_id: device_id(),
                                event,
                                is_synthetic: false,
                            },
                            handler,
                        );
                    }
                },
                Raw::Char(unit) => {
                    shared.diagnostics.event(Kind::Text, || format!("U+{unit:04X}"));
                    // Text without a key: an on-screen keyboard, or the second half of a pair.
                    if let Some(text) = decode(input, &[unit]) {
                        if !text.chars().any(char::is_control) {
                            send(WindowEvent::Ime(Ime::Commit(text.to_string())), handler);
                        }
                    }
                },
                Raw::Pointer { kind, x, y, buttons, device } => {
                    shared.diagnostics.event(Kind::Pointer, || {
                        let device = match device {
                            0 => "touch",
                            1 => "pen",
                            2 => "mouse",
                            _ => "unknown device",
                        };
                        format!("{device} at ({x}, {y}) view pixels, buttons {buttons:#b}")
                    });
                    let scale = shared.state().scale_factor;
                    let position = PhysicalPosition::new(x as f64 * scale, y as f64 * scale);
                    match kind {
                        PointerKind::Entered => {
                            send(WindowEvent::CursorEntered { device_id: device_id() }, handler)
                        },
                        PointerKind::Exited => {
                            send(WindowEvent::CursorLeft { device_id: device_id() }, handler)
                        },
                        PointerKind::Moved => {},
                    }
                    if input.cursor != Some(position) {
                        input.cursor = Some(position);
                        send(WindowEvent::CursorMoved { device_id: device_id(), position }, handler);
                    }
                    let changed = input.buttons ^ buttons;
                    for (bit, button) in BUTTONS {
                        if changed & bit != 0 {
                            let state = if buttons & bit != 0 {
                                ElementState::Pressed
                            } else {
                                ElementState::Released
                            };
                            send(
                                WindowEvent::MouseInput { device_id: device_id(), state, button },
                                handler,
                            );
                        }
                    }
                    input.buttons = buttons;
                },
                Raw::Wheel { delta, horizontal } => {
                    shared.diagnostics.event(Kind::Wheel, || {
                        format!("{delta}{}", if horizontal { " (horizontal)" } else { "" })
                    });
                    let lines = delta as f32 / 120.0;
                    // Like winit's Win32 backend: a tilt to the right scrolls left.
                    let delta = if horizontal {
                        MouseScrollDelta::LineDelta(-lines, 0.0)
                    } else {
                        MouseScrollDelta::LineDelta(0.0, lines)
                    };
                    send(
                        WindowEvent::MouseWheel {
                            device_id: device_id(),
                            delta,
                            phase: TouchPhase::Moved,
                        },
                        handler,
                    );
                },
                Raw::MouseMotion { x, y } => {
                    shared.diagnostics.event(Kind::MouseMotion, || format!("({x}, {y})"));
                    handler(
                        Event::DeviceEvent {
                            device_id: device_id(),
                            event: DeviceEvent::MouseMotion { delta: (x as f64, y as f64) },
                        },
                        target,
                    );
                },
                Raw::Suspending { left, at } => {
                    // Taken before the app saves, so a long save isn't cut short by the
                    // suspend's own thread.
                    let deferral = shared.take_suspend();
                    let left = left.map(|left| left.saturating_sub(at.elapsed()));
                    match (&deferral, left) {
                        (None, _) => diagnostics::line(format_args!(
                            "suspending: reached the loop {} ms late; the system had gone on",
                            at.elapsed().as_millis()
                        )),
                        (Some(_), Some(left)) => diagnostics::line(format_args!(
                            "suspending: {} ms left before the system's deadline",
                            left.as_millis()
                        )),
                        (Some(_), None) => diagnostics::line(format_args!("suspending")),
                    }
                    // The app saves now; the system suspends the process once this returns.
                    let started = Instant::now();
                    diagnostics::stage("the app's suspend handler (saving)");
                    handler(Event::Suspended, target);
                    diagnostics::line(format_args!(
                        "suspending: the app took {} ms",
                        started.elapsed().as_millis()
                    ));
                    if let Some(deferral) = deferral {
                        mark_suspended();
                        let _ = deferral.Complete();
                    }
                    diagnostics::stage("the app's handlers for queued events");
                },
                Raw::Resuming => {
                    diagnostics::line(format_args!("resuming"));
                    diagnostics::stage("the app's resume handler");
                    handler(Event::Resumed, target);
                    diagnostics::stage("the app's handlers for queued events");
                    shared.state().cursor_dirty = true;
                    shared.redraw_requested.store(true, Ordering::Release);
                },
            }
        }
        false
    }

    /// Waits as the control flow asks, and says why it stopped.
    fn wait(&self, shared: &Shared, control_flow: ControlFlow) -> StartCause {
        let ready = |shared: &Shared| {
            !shared.queue_is_empty()
                || shared.redraw_requested.load(Ordering::Acquire)
                || shared.window_created.load(Ordering::Acquire)
        };
        let dispatcher = &shared.dispatcher;
        diagnostics::stage("the loop's wait (the window's messages)");
        match control_flow {
            ControlFlow::Poll => {
                let _ = dispatcher.ProcessEvents(CoreProcessEventsOption::ProcessAllIfPresent);
                diagnostics::handled();
                StartCause::Poll
            },
            ControlFlow::Wait => {
                let start = Instant::now();
                let _ = dispatcher.ProcessEvents(CoreProcessEventsOption::ProcessAllIfPresent);
                diagnostics::handled();
                // `ProcessOneAndAllPending` blocks until something arrives: input, a window
                // change, or a callback `EventLoopProxy` or another thread queued to wake us.
                if !ready(shared) && !self.has_user_events() {
                    shared.diagnostics.set_waiting(true);
                    let _ = dispatcher.ProcessEvents(CoreProcessEventsOption::ProcessOneAndAllPending);
                    diagnostics::handled();
                    shared.diagnostics.set_waiting(false);
                }
                StartCause::WaitCancelled { start, requested_resume: None }
            },
            ControlFlow::WaitUntil(requested_resume) => {
                let start = Instant::now();
                shared.diagnostics.set_waiting(true);
                let cause = loop {
                    let _ = dispatcher.ProcessEvents(CoreProcessEventsOption::ProcessAllIfPresent);
                    diagnostics::handled();
                    if ready(shared) || self.has_user_events() {
                        break StartCause::WaitCancelled {
                            start,
                            requested_resume: Some(requested_resume),
                        };
                    }
                    let now = Instant::now();
                    if now >= requested_resume {
                        break StartCause::ResumeTimeReached { start, requested_resume };
                    }
                    // Std's sleep uses a high-resolution timer, so short sleeps are accurate;
                    // waking each millisecond keeps input from waiting on a long frame limit.
                    thread::sleep((requested_resume - now).min(Duration::from_millis(1)));
                };
                shared.diagnostics.set_waiting(false);
                cause
            },
        }
    }

    fn has_user_events(&self) -> bool {
        // `mpsc::Receiver` can't peek; the proxy's wake-up callback covers `Wait`, and the
        // polling `WaitUntil` loop checks the flag the proxy sets.
        self.window_target.p.shared.user_event_pending.swap(false, Ordering::AcqRel)
    }
}

/// Queues what the mouse did since the last look, as the CoreWindow's own mouse events would
/// have: raw motion always, and a pointer that moves within the window while it isn't grabbed.
fn read_mouse(mouse: &mut super::game_input::Mouse, shared: &Shared, pointer: &mut Option<(f32, f32)>) {
    let Some(change) = mouse.poll() else { return };
    super::MOUSE_SEEN.store(true, Ordering::Relaxed);
    let (size, scale, free) = {
        let state = shared.state();
        (state.size, state.scale_factor, state.cursor_grab == CursorGrabMode::None)
    };
    let (width, height) = (size.width as f32 / scale as f32, size.height as f32 / scale as f32);
    let (mut x, mut y) = pointer.unwrap_or((width / 2.0, height / 2.0));
    let clamp = |v: i64| v.clamp(i32::MIN as i64, i32::MAX as i64) as i32;
    if change.dx != 0 || change.dy != 0 {
        shared.push(Raw::MouseMotion { x: clamp(change.dx), y: clamp(change.dy) });
        if free {
            x = (x + change.dx as f32 / scale as f32).clamp(0.0, (width - 1.0).max(0.0));
            y = (y + change.dy as f32 / scale as f32).clamp(0.0, (height - 1.0).max(0.0));
        }
    }
    *pointer = Some((x, y));
    shared.push(Raw::Pointer {
        kind: PointerKind::Moved,
        x,
        y,
        buttons: change.buttons,
        device: 2,
    });
    if change.wheel_y != 0 {
        shared.push(Raw::Wheel { delta: clamp(change.wheel_y), horizontal: false });
    }
    if change.wheel_x != 0 {
        shared.push(Raw::Wheel { delta: clamp(change.wheel_x), horizontal: true });
    }
}

fn window_event<T>(event: WindowEvent) -> Event<T> {
    Event::WindowEvent { window_id: RootWindowId(WindowId::CORE), event }
}

fn device_id() -> event::DeviceId {
    event::DeviceId(DeviceId)
}

/// Joins UTF-16 code units into text, keeping a lone high surrogate for the next call.
fn decode(input: &mut InputState, units: &[u32]) -> Option<SmolStr> {
    let mut code_units: Vec<u16> = input.high_surrogate.take().into_iter().collect();
    code_units.extend(units.iter().map(|&unit| unit as u16));
    if let Some(&last) = code_units.last() {
        if (0xD800..0xDC00).contains(&last) {
            input.high_surrogate = Some(last);
            code_units.pop();
        }
    }
    let text: String = char::decode_utf16(code_units).filter_map(Result::ok).collect();
    (!text.is_empty()).then(|| SmolStr::new(text))
}

/// Builds the winit key event; the bool says whether the modifier keys changed.
fn key_event(
    input: &mut InputState,
    vk: i32,
    status: CorePhysicalKeyStatus,
    pressed: bool,
    typed: Option<SmolStr>,
) -> (KeyEvent, bool) {
    let scancode = keyboard::scancode(status.ScanCode, status.IsExtendedKey);
    let physical_key = keyboard::scancode_to_physicalkey(scancode);
    let modifiers_changed = match physical_key {
        PhysicalKey::Code(code) => {
            let before = input.modifiers.state();
            input.modifiers.set(code, pressed) && before != input.modifiers.state()
        },
        PhysicalKey::Unidentified(_) => false,
    };
    let control = input.modifiers.state().control_key();

    let unmodified = keyboard::unmodified_character(vk);
    let named = keyboard::named_key(vk, physical_key);
    // Like winit elsewhere, `text` ignores Ctrl: Ctrl+A types "a" there and U+0001 here.
    let text = match &typed {
        Some(text) if control && text.chars().all(|c| (c as u32) < 0x20) && named.is_none() => {
            unmodified.clone()
        },
        other => other.clone(),
    };
    let logical_key = match (named, &text) {
        (Some(named), _) => Key::Named(named),
        (None, Some(text)) if !text.chars().any(char::is_control) => Key::Character(text.clone()),
        (None, _) => match &unmodified {
            Some(character) => Key::Character(character.clone()),
            None => keyboard::unidentified(vk),
        },
    };
    let key_without_modifiers = match (named, &unmodified) {
        (Some(named), _) => Key::Named(named),
        (None, Some(character)) => Key::Character(character.clone()),
        (None, None) => logical_key.clone(),
    };

    let event = KeyEvent {
        physical_key,
        logical_key,
        text: if pressed { text } else { None },
        location: keyboard::location(physical_key, vk),
        state: if pressed { ElementState::Pressed } else { ElementState::Released },
        repeat: pressed && status.WasKeyDown,
        platform_specific: KeyEventExtra {
            key_without_modifiers,
            text_with_all_modifiers: if pressed { typed } else { None },
        },
    };
    (event, modifiers_changed)
}

/// Registers the WinRT handlers that feed the queue.
fn register(
    window: &CoreWindow,
    dispatcher: &CoreDispatcher,
    shared: &Arc<Shared>,
) -> windows_core::Result<Registrations> {
    let mut registrations = Registrations {
        window: window.clone(),
        dispatcher: dispatcher.clone(),
        mouse: None,
        navigation: None,
        window_tokens: Vec::new(),
        accelerator: None,
        suspending: None,
        resuming: None,
        background: [None; 2],
    };

    macro_rules! on_window {
        ($event:ident, $remove:ident, $args:ty, |$a:ident| $body:expr) => {{
            let shared = shared.clone();
            let token = window.$event(&TypedEventHandler::<CoreWindow, $args>::new(
                move |_, args: Ref<'_, $args>| {
                    if let Some($a) = args.as_ref() {
                        if let Some(raw) = $body {
                            shared.push(raw);
                        }
                    }
                    Ok(())
                },
            ))?;
            registrations.window_tokens.push((CoreWindow::$remove, token));
        }};
    }

    on_window!(SizeChanged, RemoveSizeChanged, WindowSizeChangedEventArgs, |args| {
        args.Size().ok().map(|size| Raw::Resized { width: size.Width, height: size.Height })
    });
    on_window!(VisibilityChanged, RemoveVisibilityChanged, VisibilityChangedEventArgs, |args| {
        args.Visible().ok().map(|visible| {
            // Known to the app's drawing at once (`window_hidden`), not a round of the loop later.
            super::WINDOW_HIDDEN.store(!visible, Ordering::Relaxed);
            Raw::Visible(visible)
        })
    });
    on_window!(Activated, RemoveActivated, WindowActivatedEventArgs, |args| {
        args.WindowActivationState()
            .ok()
            .map(|state| Raw::Focused(state != CoreWindowActivationState::Deactivated))
    });
    on_window!(Closed, RemoveClosed, CoreWindowEventArgs, |_args| Some(Raw::Closed));
    on_window!(KeyDown, RemoveKeyDown, KeyEventArgs, |args| key(args, true));
    on_window!(KeyUp, RemoveKeyUp, KeyEventArgs, |args| key(args, false));
    on_window!(CharacterReceived, RemoveCharacterReceived, CharacterReceivedEventArgs, |args| {
        args.KeyCode().ok().map(Raw::Char)
    });
    on_window!(PointerMoved, RemovePointerMoved, PointerEventArgs, |args| {
        pointer_event(args, PointerKind::Moved)
    });
    on_window!(PointerPressed, RemovePointerPressed, PointerEventArgs, |args| {
        pointer_event(args, PointerKind::Moved)
    });
    on_window!(PointerReleased, RemovePointerReleased, PointerEventArgs, |args| {
        pointer_event(args, PointerKind::Moved)
    });
    on_window!(PointerEntered, RemovePointerEntered, PointerEventArgs, |args| {
        pointer_event(args, PointerKind::Entered)
    });
    on_window!(PointerExited, RemovePointerExited, PointerEventArgs, |args| {
        pointer_event(args, PointerKind::Exited)
    });
    on_window!(PointerWheelChanged, RemovePointerWheelChanged, PointerEventArgs, |args| {
        args.CurrentPoint().ok().and_then(|point| point.Properties().ok()).and_then(|properties| {
            Some(Raw::Wheel {
                delta: properties.MouseWheelDelta().ok()?,
                horizontal: properties.IsHorizontalMouseWheel().unwrap_or(false),
            })
        })
    });

    // `KeyDown` skips system keys (Alt, F10 and keys pressed with Alt); the dispatcher's
    // accelerator event sees those.
    {
        let shared = shared.clone();
        let token = dispatcher.AcceleratorKeyActivated(&TypedEventHandler::<
            CoreDispatcher,
            AcceleratorKeyEventArgs,
        >::new(move |_, args: Ref<'_, AcceleratorKeyEventArgs>| {
            let Some(args) = args.as_ref() else { return Ok(()) };
            let pressed = match args.EventType()? {
                CoreAcceleratorKeyEventType::SystemKeyDown => true,
                CoreAcceleratorKeyEventType::SystemKeyUp => false,
                _ => return Ok(()),
            };
            let vk = args.VirtualKey()?.0;
            if keyboard::is_navigation_key(vk) {
                shared.push(Raw::ControllerKey { vk, pressed });
            } else {
                shared.push(Raw::Key { vk, status: args.KeyStatus()?, pressed });
                // Keep the system from treating Alt as a menu key.
                let _ = args.SetHandled(true);
            }
            Ok(())
        }))?;
        registrations.accelerator = Some(token);
    }

    // Raw mouse motion, which keeps coming while the pointer is hidden (relative mode).
    if let Ok(mouse) = MouseDevice::GetForCurrentView() {
        let shared = shared.clone();
        if let Ok(token) = mouse.MouseMoved(&TypedEventHandler::<MouseDevice, MouseEventArgs>::new(
            move |_, args: Ref<'_, MouseEventArgs>| {
                if shared.game_input_mouse.load(Ordering::Relaxed) {
                    return Ok(());
                }
                if let Some(args) = args.as_ref() {
                    let delta = args.MouseDelta()?;
                    shared.push(Raw::MouseMotion { x: delta.X, y: delta.Y });
                }
                Ok(())
            },
        )) {
            registrations.mouse = Some((mouse, token));
        }
    }

    // On Xbox, B on a controller is the system's Back button. Unhandled, it sends the game to
    // the dashboard; the game reads B itself, so mark it handled.
    if let Ok(navigation) = SystemNavigationManager::GetForCurrentView() {
        if let Ok(token) = navigation.BackRequested(&EventHandler::<BackRequestedEventArgs>::new(
            move |_, args: Ref<'_, BackRequestedEventArgs>| {
                if let Some(args) = args.as_ref() {
                    let _ = args.SetHandled(true);
                }
                Ok(())
            },
        )) {
            registrations.navigation = Some((navigation, token));
        }
    }

    {
        let shared = shared.clone();
        registrations.suspending = Some(CoreApplication::Suspending(
            &EventHandler::<SuspendingEventArgs>::new(move |_, args: Ref<'_, SuspendingEventArgs>| {
                if let Some(args) = args.as_ref() {
                    let operation = args.SuspendingOperation()?;
                    let left = operation.Deadline().ok().and_then(time_until);
                    let thread = if shared.on_ui_thread() { "the window's" } else { "another" };
                    let mib = |bytes: u64| bytes / (1024 * 1024);
                    let memory = match (
                        windows::System::MemoryManager::AppMemoryUsage(),
                        windows::System::MemoryManager::AppMemoryUsageLimit(),
                    ) {
                        (Ok(used), Ok(limit)) => format!("{} of {} MiB", mib(used), mib(limit)),
                        _ => "unread".to_string(),
                    };
                    diagnostics::line(format_args!(
                        "the system is suspending the app: {}; told on {thread} thread; the loop \
                         is in: {}; memory {memory}",
                        match left {
                            Some(left) => format!("{} ms before its deadline", left.as_millis()),
                            None => "no deadline read".to_string(),
                        },
                        diagnostics::current_stage()
                    ));
                    // Raised inside the loop's wait: the app saves here, and the system suspends
                    // the process once this returns (still inside `ProcessEvents`).
                    let started = Instant::now();
                    if save_in_wait() {
                        diagnostics::line(format_args!(
                            "suspending: saved inside the system's event; the app took {} ms",
                            started.elapsed().as_millis()
                        ));
                        mark_suspended();
                        return Ok(());
                    }
                    let deferral = operation.GetDeferral()?;
                    *shared.suspend.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) =
                        Some(deferral);
                    shared.push(Raw::Suspending { left, at: Instant::now() });
                    shared.wake();
                    // The loop saves and completes the deferral when it next comes round. If it
                    // can't (its thread is busy or stuck in the app), the system would end the
                    // process at the deadline; letting it suspend the process as it stands keeps
                    // the game, which goes on where it was on resume.
                    let wait = left
                        .map_or(SUSPEND_WAIT.1, |left| left.saturating_sub(SUSPEND_MARGIN))
                        .clamp(SUSPEND_WAIT.0, SUSPEND_WAIT.1);
                    let shared = shared.clone();
                    let _ = thread::Builder::new().name("winit-uwp-suspend".into()).spawn(move || {
                        thread::sleep(wait);
                        if let Some(deferral) = shared.take_suspend() {
                            diagnostics::line(format_args!(
                                "suspending: the loop didn't get to it in {} ms (in: {}); the \
                                 system goes on without the app's save",
                                wait.as_millis(),
                                diagnostics::current_stage()
                            ));
                            mark_suspended();
                            let _ = deferral.Complete();
                        }
                    });
                }
                Ok(())
            }),
        )?);
    }
    {
        let shared = shared.clone();
        registrations.resuming = Some(CoreApplication::Resuming(
            &EventHandler::<IInspectable>::new(move |_, _| {
                shared.push(Raw::Resuming);
                shared.wake();
                Ok(())
            }),
        )?);
    }

    // Only logged: when the system takes the app off the screen and puts it back, which a
    // tester's log otherwise shows only as a window that turned hidden.
    registrations.background[0] = CoreApplication::EnteredBackground(&EventHandler::<
        EnteredBackgroundEventArgs,
    >::new(|_, _| {
        diagnostics::line(format_args!(
            "the app entered the background (the loop is in: {})",
            diagnostics::current_stage()
        ));
        Ok(())
    }))
    .ok();
    registrations.background[1] = CoreApplication::LeavingBackground(&EventHandler::<
        LeavingBackgroundEventArgs,
    >::new(|_, _| {
        diagnostics::line(format_args!("the app is leaving the background"));
        Ok(())
    }))
    .ok();

    Ok(registrations)
}

/// The time from now until `deadline`, a WinRT `DateTime` (100 ns ticks since 1601-01-01 UTC);
/// `None` once it has passed.
fn time_until(deadline: DateTime) -> Option<Duration> {
    /// 1970-01-01 in `DateTime` ticks.
    const UNIX_EPOCH_TICKS: i64 = 116_444_736_000_000_000;
    let now = SystemTime::now().duration_since(UNIX_EPOCH).ok()?;
    let now = UNIX_EPOCH_TICKS.checked_add(i64::try_from(now.as_nanos() / 100).ok()?)?;
    let left = u64::try_from(deadline.UniversalTime.checked_sub(now)?).ok()?;
    Some(Duration::from_nanos(left.checked_mul(100)?))
}

fn key(args: &KeyEventArgs, pressed: bool) -> Option<Raw> {
    let vk = args.VirtualKey().ok()?.0;
    // Controller and remote buttons also arrive as keys; the game reads the controller itself,
    // so they're only logged, and left unhandled for the system.
    if keyboard::is_navigation_key(vk) {
        return Some(Raw::ControllerKey { vk, pressed });
    }
    let status = args.KeyStatus().ok()?;
    let _ = args.SetHandled(true);
    Some(Raw::Key { vk, status, pressed })
}

pub struct EventLoopProxy<T: 'static> {
    user_events_sender: mpsc::Sender<T>,
    shared: Arc<Shared>,
}

impl<T: 'static> EventLoopProxy<T> {
    pub fn send_event(&self, event: T) -> Result<(), event_loop::EventLoopClosed<T>> {
        self.user_events_sender
            .send(event)
            .map_err(|mpsc::SendError(event)| event_loop::EventLoopClosed(event))?;
        self.shared.user_event_pending.store(true, Ordering::Release);
        self.shared.wake();
        Ok(())
    }
}

impl<T: 'static> Clone for EventLoopProxy<T> {
    fn clone(&self) -> Self {
        Self { user_events_sender: self.user_events_sender.clone(), shared: self.shared.clone() }
    }
}

impl<T> Unpin for EventLoopProxy<T> {}

pub struct ActiveEventLoop {
    pub(crate) shared: Arc<Shared>,
    control_flow: Cell<ControlFlow>,
    exit: Cell<bool>,
}

impl ActiveEventLoop {
    pub fn create_custom_cursor(&self, source: CustomCursorSource) -> RootCustomCursor {
        let _ = source.inner;
        RootCustomCursor { inner: super::PlatformCustomCursor }
    }

    pub fn primary_monitor(&self) -> Option<MonitorHandle> {
        Some(self.shared.monitor())
    }

    pub fn available_monitors(&self) -> VecDeque<MonitorHandle> {
        VecDeque::from([self.shared.monitor()])
    }

    #[inline]
    pub fn listen_device_events(&self, _allowed: DeviceEvents) {}

    #[cfg(feature = "rwh_05")]
    #[inline]
    pub fn raw_display_handle_rwh_05(&self) -> rwh_05::RawDisplayHandle {
        rwh_05::RawDisplayHandle::Windows(rwh_05::WindowsDisplayHandle::empty())
    }

    #[inline]
    pub fn system_theme(&self) -> Option<Theme> {
        Some(Theme::Dark)
    }

    #[cfg(feature = "rwh_06")]
    #[inline]
    pub fn raw_display_handle_rwh_06(
        &self,
    ) -> Result<rwh_06::RawDisplayHandle, rwh_06::HandleError> {
        Ok(rwh_06::RawDisplayHandle::Windows(rwh_06::WindowsDisplayHandle::new()))
    }

    pub fn set_control_flow(&self, control_flow: ControlFlow) {
        self.control_flow.set(control_flow)
    }

    pub fn control_flow(&self) -> ControlFlow {
        self.control_flow.get()
    }

    pub(crate) fn exit(&self) {
        self.exit.set(true);
    }

    pub(crate) fn exiting(&self) -> bool {
        self.exit.get()
    }

    pub(crate) fn owned_display_handle(&self) -> OwnedDisplayHandle {
        OwnedDisplayHandle
    }
}

#[derive(Clone)]
pub(crate) struct OwnedDisplayHandle;

impl OwnedDisplayHandle {
    #[cfg(feature = "rwh_05")]
    #[inline]
    pub fn raw_display_handle_rwh_05(&self) -> rwh_05::RawDisplayHandle {
        rwh_05::WindowsDisplayHandle::empty().into()
    }

    #[cfg(feature = "rwh_06")]
    #[inline]
    pub fn raw_display_handle_rwh_06(
        &self,
    ) -> Result<rwh_06::RawDisplayHandle, rwh_06::HandleError> {
        Ok(rwh_06::WindowsDisplayHandle::new().into())
    }
}
