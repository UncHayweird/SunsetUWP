//! Unofficial Xbox port: the console's launcher run started with no game files (no
//! `horizon-resources.json`). Instead of the "files missing" screen (`no_resources`), a window
//! signs the player in and makes the files (`horizon_client::sunset_first_start`), then the app
//! restarts to use them. Set up like `no_resources`: its own winit loop, the bundled fonts.
use super::*;
use horizon_client::sunset_first_start::FirstStart;
use horizon_client::sunset_safe_graphics::{self as safe_graphics, Action as Lost};
use winit::event::MouseButton;

struct Setup {
    window: Option<Arc<Window>>,
    renderer: Option<Renderer>,
    gui: UiResources,
    screen: FirstStart,
    /// The pointer in physical pixels.
    pointer: (f64, f64),
    api: horizon_client::graphics::GraphicsApi,
    settings: Settings,
    error: Option<Box<dyn std::error::Error>>,
    /// The last redraw asked for while the screen changes by itself.
    last_redraw: Instant,
    /// Frames presented this run, and when the first was, for `sunset_safe_graphics`'s
    /// early-loss rule: this window draws only when something changes, so its frames come
    /// slowly and time counts too.
    presented: u64,
    first_presented: Option<Instant>,
    /// A renderer was rebuilt after a device loss: a second loss draws nothing more.
    rebuilt: bool,
    /// The message box for a window that can't draw was shown.
    told: bool,
    /// The controllers: A goes on, B stops or quits.
    #[cfg(all(target_vendor = "uwp", feature = "controllers"))]
    pads: Option<gilrs::Gilrs>,
}

/// Shows the screen until the player quits or the app restarts. `looked_in` is the empty
/// resources folder the host chose, `LocalState\resources`.
pub(super) fn show(looked_in: &std::path::Path, settings: &Settings) -> Result<()> {
    // LocalState, from the port's host; else the resources folder's parent, which it is.
    let state = std::env::var_os("SUNSET_LOCAL_STATE")
        .map(std::path::PathBuf::from)
        .or_else(|| looked_in.parent().map(std::path::Path::to_path_buf))
        .unwrap_or_else(|| looked_in.to_path_buf());
    let mut app = Setup {
        window: None,
        renderer: None,
        gui: UiResources {
            atlas: HudAtlas::build(&horizon_assets::resource_source::ResourceSource::directory(
                looked_in.to_path_buf(),
            ))?,
            panorama: Arc::new(horizon_client::gfx::panorama::Faces::colour([0; 4])),
            splashes: Arc::from(""),
        },
        screen: FirstStart::new(state),
        pointer: (0.0, 0.0),
        api: settings.horizon.effective_api(),
        settings: settings.clone(),
        error: None,
        last_redraw: Instant::now(),
        presented: 0,
        first_presented: None,
        rebuilt: false,
        told: false,
        #[cfg(all(target_vendor = "uwp", feature = "controllers"))]
        pads: gilrs::Gilrs::new()
            .map_err(|e| log::warn!("Horizon: controllers are unavailable: {e}"))
            .ok(),
    };

    EventLoop::new()?.run_app(&mut app)?;
    app.error.map_or(Ok(()), Err)
}

impl Setup {
    fn size(&self) -> [u32; 2] {
        self.renderer
            .as_ref()
            .map_or([1280, 720], |r| [r.config.width, r.config.height])
    }

    /// `f` over a Ui of the window's size, the cursor where the pointer is.
    fn with_ui<R>(
        &self,
        batch: &mut HudBatch,
        f: impl FnOnce(&mut horizon_client::ui_theme::Ui) -> R,
    ) -> R {
        let cursor = (
            self.pointer.0 as f32 / batch.scale,
            self.pointer.1 as f32 / batch.scale,
        );
        let mut ui = horizon_client::ui_theme::Ui::new(&self.gui.atlas, batch, cursor);
        let result = f(&mut ui);
        ui.finish();
        result
    }

    fn draw(&mut self) {
        if self.renderer.as_ref().is_some_and(Renderer::device_lost) {
            self.device_lost("lost before the frame", true);
            return;
        }
        let mut batch = HudBatch::new(self.size(), self.settings.gui_scale_inputs());
        self.with_ui(&mut batch, |ui| self.screen.draw(ui));
        let Some(renderer) = &mut self.renderer else {
            return;
        };
        let failed = match renderer.render(&loading_frame(&batch)) {
            Ok(true) => {
                self.presented += 1;
                self.first_presented.get_or_insert_with(Instant::now);
                if safe_graphics::simulated_loss(self.presented) {
                    self.device_lost("simulated by HORIZON_SIMULATE_DEVICE_LOSS", false);
                }
                return;
            }
            Ok(false) => None,
            Err(e) => {
                log::warn!("Horizon: frame failed: {e}");
                Some(e.to_string())
            }
        };
        // Asking for frames from a lost device again and again was the endless purple screen.
        if renderer.device_lost() {
            self.device_lost(failed.as_deref().unwrap_or("lost during the frame"), true);
            return;
        }
        // The frame was not shown (the first one often isn't): the glyphs it
        // rasterized never reached the atlas, so draw them again next frame.
        horizon_client::ui_theme::reset_atlas();
        if let Some(window) = &self.window {
            window.request_redraw();
        }
    }

    /// The window's renderer for `window`.
    fn open_renderer(&self, window: Arc<Window>) -> Result<Renderer> {
        loading_renderer(
            window,
            false,
            Some(&self.gui.atlas),
            Some(&self.gui.panorama),
            None,
            self.api,
            false,
            horizon_client::graphics::RayTracingMode::Auto,
        )
    }

    /// The graphics device was lost (`real`), or a test said so: `sunset_safe_graphics` restarts
    /// into safe graphics or says even those failed, and the screen shows which. A lost device
    /// draws nothing more, so one new renderer shows it; when that can't be made, or loses its
    /// device too, no more frames are asked for and a message box says what happened.
    fn device_lost(&mut self, reason: &str, real: bool) {
        let action = safe_graphics::on_device_lost(
            safe_graphics::Stage::Setup,
            self.presented,
            Some(
                self.first_presented
                    .map_or(Duration::ZERO, |first| first.elapsed()),
            ),
            reason,
        );
        self.screen.graphics_lost(action);
        if !real {
            self.redraw();
            return;
        }
        self.renderer = None;
        let window = self.window.clone();
        let rebuilt = match window {
            Some(window) if !self.rebuilt => {
                self.rebuilt = true;
                log::warn!("Sunset setup: rebuilding the renderer after the graphics device loss");
                self.open_renderer(window)
                    .map_err(|e| log::warn!("Sunset setup: no new renderer: {e}"))
                    .ok()
            }
            _ => None,
        };
        match rebuilt {
            Some(renderer) => {
                self.renderer = Some(renderer);
                self.redraw();
            }
            None if action == Lost::ShowFailure => self.tell(safe_graphics::FAILURE_TEXT),
            None if action == Lost::Recover => self.tell(safe_graphics::LOST_TEXT),
            // Restarting: the system ends this run soon; a refusal is told in `about_to_wait`.
            None => {}
        }
    }

    /// The message box `text`, once, for a window that can't draw.
    fn tell(&mut self, text: &str) {
        if !self.told {
            self.told = true;
            log::warn!("Sunset setup: nothing can be drawn; showing a message box");
            safe_graphics::show_message(text);
        }
    }

    fn click(&mut self) {
        let mut batch = HudBatch::new(self.size(), self.settings.gui_scale_inputs());
        let cursor = (
            self.pointer.0 as f32 / batch.scale,
            self.pointer.1 as f32 / batch.scale,
        );
        let ui = horizon_client::ui_theme::Ui::new(&self.gui.atlas, &mut batch, cursor);
        self.screen.click(&ui);
        ui.finish();
    }

    fn redraw(&self) {
        if let Some(window) = &self.window {
            window.request_redraw();
        }
    }
}

impl ApplicationHandler for Setup {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let attributes =
            horizon_client::window::with_icon(Window::default_attributes().with_title("Sunset"))
                .with_inner_size(winit::dpi::LogicalSize::new(1040.0, 700.0));
        let made = event_loop
            .create_window(attributes)
            .map_err(Into::into)
            .and_then(|window| {
                let window = Arc::new(window);
                let renderer = self.open_renderer(window.clone())?;
                Ok((window, renderer))
            });
        match made {
            Ok((window, renderer)) => {
                window.request_redraw();
                self.window = Some(window);
                self.renderer = Some(renderer);
            }
            Err(e) => {
                self.error = Some(e);
                event_loop.exit();
            }
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        let Some(window) = self.window.clone().filter(|w| w.id() == id) else {
            return;
        };
        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::Resized(size) => {
                if let Some(r) = &mut self.renderer {
                    r.resize(size.width, size.height);
                }
                window.request_redraw();
            }
            WindowEvent::RedrawRequested => self.draw(),
            WindowEvent::CursorMoved { position, .. } => {
                self.pointer = (position.x, position.y);
                window.request_redraw();
            }
            WindowEvent::MouseInput {
                state: ElementState::Released,
                button: MouseButton::Left,
                ..
            } => {
                self.click();
                window.request_redraw();
            }
            WindowEvent::KeyboardInput { event, .. } if event.state == ElementState::Pressed => {
                match event.physical_key {
                    PhysicalKey::Code(KeyCode::Enter | KeyCode::NumpadEnter) => {
                        self.screen.accept()
                    }
                    PhysicalKey::Code(KeyCode::Escape) => self.screen.back(),
                    _ => {}
                }
                window.request_redraw();
            }
            _ => {}
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        if horizon_threads::stop_requests() > 0 {
            event_loop.exit();
            return;
        }
        #[cfg(all(target_vendor = "uwp", feature = "controllers"))]
        self.read_pads();
        let before = self.screen.busy();
        self.screen.poll();
        if self.screen.quits() {
            event_loop.exit();
            return;
        }
        // The restart into safe graphics was refused and nothing can be drawn to say so.
        if self.renderer.is_none() && self.window.is_some() && self.screen.restart_refused() {
            self.tell(safe_graphics::REFUSED_TEXT);
        }
        // The countdown and the progress change by themselves; a stage that ended changes the
        // screen too.
        let due = self.last_redraw.elapsed() >= Duration::from_millis(250);
        if ((before || self.screen.busy()) && due) || before != self.screen.busy() {
            self.last_redraw = Instant::now();
            self.redraw();
        }
        event_loop.set_control_flow(ControlFlow::WaitUntil(
            Instant::now() + Duration::from_millis(250),
        ));
    }
}

#[cfg(all(target_vendor = "uwp", feature = "controllers"))]
impl Setup {
    /// Reads the controllers' events: A goes on, B stops or quits.
    fn read_pads(&mut self) {
        let Some(pads) = &mut self.pads else {
            return;
        };
        let mut pressed = Vec::new();
        while let Some(gilrs::Event { id, event, .. }) = pads.next_event() {
            match event {
                gilrs::EventType::Connected => {
                    log::info!("Controller connected: {}", pads.gamepad(id).name());
                }
                gilrs::EventType::ButtonPressed(button, _) => pressed.push(button),
                _ => {}
            }
        }
        for button in pressed {
            match button {
                gilrs::Button::South => self.screen.accept(),
                gilrs::Button::East => self.screen.back(),
                _ => continue,
            }
            self.redraw();
        }
    }
}
