use std::ffi::OsString;
use std::time::{Duration, Instant};

use smithay::desktop::{PopupManager, Space, Window};
use smithay::input::keyboard::{KeyboardHandle, Keysym};
use smithay::input::pointer::PointerHandle;
use smithay::input::touch::TouchHandle;
use smithay::input::{Seat, SeatState};
use smithay::output::{Mode, Output, PhysicalProperties, Subpixel};
use smithay::reexports::calloop::channel::Sender;
use smithay::reexports::calloop::{LoopHandle, LoopSignal};
use smithay::reexports::wayland_server::DisplayHandle;
use smithay::utils::{Logical, Rectangle, SERIAL_COUNTER, Transform};
use smithay::wayland::compositor::CompositorState;
use smithay::wayland::dmabuf::{DmabufFeedbackBuilder, DmabufGlobal, DmabufState};
use smithay::wayland::output::OutputManagerState;
use smithay::wayland::seat::WaylandFocus;
use smithay::wayland::selection::data_device::DataDeviceState;
use smithay::wayland::selection::primary_selection::PrimarySelectionState;
use smithay::wayland::shell::xdg::XdgShellState;
use smithay::wayland::shm::ShmState;
use smithay::wayland::viewporter::ViewporterState;
use smithay::wayland::xwayland_shell::XWaylandShellState;
use smithay::xwayland::X11Wm;
use wayai_core::{AppId, Command, CommandError, MouseButton, Resolution, ScreenFrame, ScreenPoint};

use crate::CompositorError;
use crate::apps::App;
use crate::apps::{self, AppRegistry, ProcessEvent};
use crate::config::RendererChoice;
use crate::geometry;
use crate::input::{self, KeyLookup};
use crate::keyboard_focus::KeyboardFocus;
use crate::loop_data::LoopData;
use crate::loop_wiring::LoopWiring;
use crate::output_renderer::OutputRenderer;
use crate::popup_grabs::PopupGrabs;
use crate::telemetry;
use crate::wayland_selections::WaylandSelections;
use crate::window_stack::{self, WindowStack};
use crate::x11_clients::X11Clients;

/// Refresh rate advertised for the virtual output, in millihertz.
const REFRESH_MHZ: i32 = 60_000;

/// All compositor state. Lives on the event loop thread only.
#[expect(
    clippy::struct_field_names,
    reason = "smithay names protocol state fields `*_state`"
)]
pub struct State {
    pub compositor_state: CompositorState,
    pub xdg_shell_state: XdgShellState,
    pub shm_state: ShmState,
    pub data_device_state: DataDeviceState,
    pub primary_selection_state: PrimarySelectionState,
    #[expect(
        dead_code,
        reason = "kept alive so the wp_viewporter global stays registered"
    )]
    viewporter_state: ViewporterState,
    pub xwayland_shell_state: XWaylandShellState,
    pub dmabuf_state: DmabufState,
    /// The linux-dmabuf global, only when compositing on a GPU.
    #[expect(
        dead_code,
        reason = "kept alive so the linux-dmabuf global stays registered"
    )]
    dmabuf_global: Option<DmabufGlobal>,
    /// The X11 window manager, once Xwayland is ready.
    pub xwm: Option<X11Wm>,
    /// Xwayland's display number, for `DISPLAY` in launched apps. `None` without Xwayland.
    pub x11_display: Option<u32>,
    /// Finds which process owns an X11 window. `None` without Xwayland.
    pub x11_clients: Option<X11Clients>,
    #[expect(
        dead_code,
        reason = "kept alive so the xdg-output global stays registered"
    )]
    output_manager_state: OutputManagerState,
    pub seat_state: SeatState<Self>,
    /// The agent's seat. Its input is injected by the compositor, never read from hardware.
    pub seat: Seat<Self>,
    pub pointer: PointerHandle<Self>,
    pub touch: TouchHandle<Self>,
    pub keyboard: KeyboardHandle<Self>,
    pub keys: KeyLookup,
    pub input: input::InputQueue,
    /// The generated keymap the agent keyboard is on, or `None` while it is on the layout.
    /// Switched back lazily; see `input::keyboard`.
    pub generated_keymap: Option<Vec<Keysym>>,
    /// Hidden until the agent first uses the pointer, so untouched screenshots show only apps.
    pub cursor_visible: bool,
    last_frame: Option<(Option<ScreenPoint>, ScreenFrame)>,
    pub space: Space<Window>,
    pub popups: PopupManager,
    pub popup_grabs: PopupGrabs,
    pub wayland_selections: WaylandSelections,
    /// A button whose press dismissed grabbed popups; its release is not delivered either.
    pub swallowed_release: Option<MouseButton>,
    pub windows: WindowStack,
    pub apps: AppRegistry,
    pub loop_handle: LoopHandle<'static, LoopData>,
    pub process_events: Sender<ProcessEvent>,
    pub socket_name: OsString,
    pub output: Output,
    pub display_handle: DisplayHandle,
    /// Extra environment for launched apps; see `CompositorConfig::app_env`.
    pub app_env: Vec<(String, String)>,
    /// The output's current size: the visible app's resolution.
    pub resolution: Resolution,
    /// The session's resolution, for apps launched without one.
    pub default_resolution: Resolution,
    /// The app launched last, until it shows a window or exits. The output already has its
    /// resolution, because apps such as the Android emulator size themselves to the screen
    /// at startup.
    pub arriving: Option<AppId>,
    /// The window shown last, and since when; a different window showing up is a change of
    /// the screen for `QuietFor`.
    shown: Option<Window>,
    pub visible_since: Instant,
    pub renderer: OutputRenderer,
    loop_signal: LoopSignal,
    started: Instant,
}

impl State {
    pub fn new(
        display: &DisplayHandle,
        wiring: LoopWiring,
        resolution: Resolution,
        renderer: &RendererChoice,
    ) -> Result<Self, CompositorError> {
        let output = create_output(display, resolution);
        let mut space = Space::default();
        space.map_output(&output, (0, 0));
        let mut renderer = OutputRenderer::new(renderer, &output, resolution)?;
        let mut dmabuf_state = DmabufState::new();
        let dmabuf_global = create_dmabuf_global(display, &mut renderer, &mut dmabuf_state)?;
        let mut seat_state = SeatState::new();
        let mut seat = seat_state.new_wl_seat(display, "agent");
        let pointer = seat.add_pointer();
        let touch = seat.add_touch();
        let keyboard = seat
            .add_keyboard(input::xkb_config(), 200, 25)
            .map_err(|err| CompositorError::Keyboard(err.to_string()))?;
        let keys = KeyLookup::new(&input::xkb_config())
            .map_err(|err| CompositorError::Keyboard(err.to_string()))?;

        Ok(Self {
            compositor_state: CompositorState::new::<Self>(display),
            xdg_shell_state: XdgShellState::new::<Self>(display),
            shm_state: ShmState::new::<Self>(display, []),
            data_device_state: DataDeviceState::new::<Self>(display),
            primary_selection_state: PrimarySelectionState::new::<Self>(display),
            viewporter_state: ViewporterState::new::<Self>(display),
            xwayland_shell_state: XWaylandShellState::new::<Self>(display),
            dmabuf_state,
            dmabuf_global,
            xwm: None,
            x11_display: None,
            x11_clients: None,
            output_manager_state: OutputManagerState::new_with_xdg_output::<Self>(display),
            seat_state,
            seat,
            pointer,
            touch,
            keyboard,
            keys,
            input: input::InputQueue::default(),
            generated_keymap: None,
            cursor_visible: false,
            last_frame: None,
            space,
            popups: PopupManager::default(),
            popup_grabs: PopupGrabs::default(),
            wayland_selections: WaylandSelections::default(),
            swallowed_release: None,
            windows: WindowStack::default(),
            apps: AppRegistry::default(),
            loop_handle: wiring.handle,
            process_events: wiring.process_events,
            socket_name: wiring.socket_name,
            output,
            display_handle: display.clone(),
            app_env: Vec::new(),
            resolution,
            default_resolution: resolution,
            arriving: None,
            shown: None,
            visible_since: Instant::now(),
            renderer,
            loop_signal: wiring.signal,
            started: Instant::now(),
        })
    }

    pub fn handle_command(&mut self, command: Command) {
        match command {
            Command::Screenshot(reply) => {
                let _ = reply.send(self.snapshot(true).map(|frame| frame.image));
            }
            Command::CleanScreenshot(reply) => {
                let _ = reply.send(self.snapshot(false).map(|frame| frame.clean));
            }
            Command::Snapshot { cursor, reply } => {
                let _ = reply.send(self.snapshot(cursor));
            }
            Command::Input(action, reply) => input::enqueue(self, action, reply),
            Command::BeginDrive(control, reply) => {
                let _ = reply.send(Ok(input::begin_drive(self, &control)));
            }
            Command::PersonInput(event, reply) => {
                let _ = reply.send(input::apply_person(self, event));
            }
            Command::Launch(spec, reply) => {
                let _ = reply.send(apps::commands::launch(self, spec));
            }
            Command::ListApps(reply) => {
                let _ = reply.send(Ok(apps::commands::list(self)));
            }
            Command::Logs { id, lines, reply } => {
                let _ = reply.send(apps::commands::logs(self, id, lines));
            }
            Command::SwitchTo(id, reply) => {
                let _ = reply.send(apps::commands::switch_to(self, id));
            }
            Command::Kill(id, reply) => apps::commands::kill(self, id, reply),
            Command::Restart(id, reply) => apps::commands::restart(self, id, reply),
            Command::SetResolution {
                app,
                resolution,
                reply,
            } => {
                let _ = reply.send(apps::commands::set_resolution(self, app, resolution));
            }
            Command::Fit {
                app,
                resolution,
                control,
                driving,
                reply,
            } => {
                let allowed = control.can_resize(driving)
                    && self.windows.visible().and_then(window_stack::app_of) == Some(app)
                    && self.screen_app() == Some(app)
                    && self.resolution != resolution.get();
                let resized =
                    allowed.then(|| apps::commands::set_resolution(self, Some(app), resolution));
                let _ = reply.send(resized.transpose());
            }
            Command::FrameStats(app, reply) => {
                let _ = reply.send(telemetry::frame_stats(self, app));
            }
            Command::QuietFor { min_pixels, reply } => {
                let _ = reply.send(Ok(telemetry::quiet_for(self, min_pixels)));
            }
        }
    }

    fn snapshot(&mut self, cursor: bool) -> Result<ScreenFrame, CommandError> {
        let clean = self
            .renderer
            .screenshot(&self.space, &self.output)
            .map_err(|err| CommandError::Render(err.to_string()))?;
        let app = self.windows.visible().and_then(window_stack::app_of);
        let tip = (cursor && self.cursor_visible).then(|| {
            let p = self.pointer.current_location().to_i32_round::<i32>();
            ScreenPoint::new(p.x.cast_unsigned(), p.y.cast_unsigned())
        });
        if let Some((old_tip, frame)) = &self.last_frame
            && *old_tip == tip
            && frame.app == app
            && std::ptr::eq(frame.clean.rgba(), clean.rgba())
        {
            return Ok(frame.clone());
        }
        let frame = ScreenFrame {
            sequence: self.last_frame.as_ref().map_or(1, |(_, f)| f.sequence + 1),
            captured_at: Instant::now(),
            app,
            image: tip.map_or_else(|| clean.clone(), |point| clean.with_cursor(point)),
            clean,
        };
        self.last_frame = Some((tip, frame.clone()));
        Ok(frame)
    }

    pub fn stop(&self) {
        tracing::info!("all compositor handles dropped, stopping");
        self.loop_signal.stop();
    }

    /// Makes the top of the window stack the only window in the space, with X11
    /// override-redirect windows (menus, tooltips) above it, and gives it the agent's
    /// keyboard focus.
    pub fn show_visible(&mut self) {
        let mapped: Vec<Window> = self.space.elements().cloned().collect();
        for window in &mapped {
            self.space.unmap_elem(window);
        }
        let visible = self.windows.visible().cloned();
        if let Some(window) = &visible {
            self.space.map_element(window.clone(), (0, 0), true);
        }
        if visible != self.shown {
            input::cancel(self, CommandError::ScreenChanged);
            self.shown.clone_from(&visible);
            self.visible_since = Instant::now();
        }
        for overlay in self.windows.visible_overlays() {
            let location = overlay.x11_surface().map(|x11| x11.geometry().loc);
            self.space
                .map_element(overlay.clone(), location.unwrap_or_default(), false);
        }

        let app = visible.as_ref().and_then(window_stack::app_of);
        if app.is_some() && app == self.arriving {
            self.arriving = None;
        }
        self.sync_output_resolution();

        let toplevel = visible.as_ref().and_then(Window::wl_surface);
        if !self.popup_grabs.belong_to(toplevel.as_deref()) {
            close_popups(&mut self.popup_grabs);
        }
        if let (Some(xwm), Some(x11)) = (
            self.xwm.as_mut(),
            visible.as_ref().and_then(Window::x11_surface),
        ) {
            let _ = x11.set_activated(true);
            if let Err(err) = xwm.raise_window(x11) {
                tracing::warn!(%err, "could not raise X11 window");
            }
        }
        self.focus_keyboard();
    }

    /// Gives the agent keyboard to the innermost grabbed popup, else the visible window.
    pub fn focus_keyboard(&mut self) {
        let popup = self
            .popup_grabs
            .innermost()
            .map(|popup| KeyboardFocus::Wayland(popup.wl_surface().clone()));
        let focus = popup.or_else(|| self.windows.visible().and_then(keyboard_focus));
        let keyboard = self.keyboard.clone();
        keyboard.set_focus(self, focus, SERIAL_COUNTER.next_serial());
    }

    /// Ends every popup grab, telling the popups to close, and gives the keyboard back to
    /// the visible window.
    pub fn dismiss_popups(&mut self) {
        close_popups(&mut self.popup_grabs);
        self.focus_keyboard();
    }

    /// The screen size for `app`'s windows: its own resolution, or the session's.
    pub fn resolution_of(&self, app: Option<AppId>) -> Resolution {
        app.and_then(|id| self.apps.get(id))
            .map_or(self.default_resolution, App::resolution)
    }

    /// Where `app`'s managed windows go: the whole output at the app's resolution.
    pub fn output_rect(&self, app: Option<AppId>) -> Rectangle<i32, Logical> {
        Rectangle::from_size(geometry::logical_size(self.resolution_of(app)))
    }

    /// The app the output is sized for: the arriving app, or else the visible one.
    pub fn screen_app(&self) -> Option<AppId> {
        self.arriving
            .or_else(|| self.windows.visible().and_then(window_stack::app_of))
    }

    /// Gives the output the arriving app's resolution, or else the visible app's.
    pub fn sync_output_resolution(&mut self) {
        self.set_output_resolution(self.resolution_of(self.screen_app()));
    }

    /// Tells every window of `app`, shown or still waiting for its first buffer, to fill
    /// the output at the app's resolution, after that resolution changed.
    pub fn fit_app_windows(&self, app: AppId) {
        let area = self.output_rect(Some(app));
        for window in self.windows.of_app(app) {
            window_stack::fill(window, area);
        }
    }

    /// Resizes the output, and with it screenshots and the valid input area.
    fn set_output_resolution(&mut self, resolution: Resolution) {
        if resolution == self.resolution {
            return;
        }
        input::cancel(self, CommandError::ScreenChanged);
        let mode = output_mode(resolution);
        self.output
            .change_current_state(Some(mode), None, None, None);
        self.output.set_preferred(mode);
        if let Err(err) = self.renderer.resize(&self.output, resolution) {
            tracing::error!(%err, %resolution, "could not resize the output");
            return;
        }
        tracing::info!(%resolution, "output resized for the visible app");
        self.resolution = resolution;
    }

    /// Timestamp for input events: milliseconds since the compositor started, wrapping like
    /// Wayland timestamps do.
    pub fn event_time(&self) -> u32 {
        let millis = self.started.elapsed().as_millis() % (1 << 32);
        u32::try_from(millis).expect("reduced modulo 2^32, so it fits in u32")
    }

    /// Sends frame callbacks to the visible window only; background apps are throttled.
    pub fn send_frames(&mut self) {
        self.space.refresh();
        self.popups.cleanup();
        let Some(window) = self.windows.visible() else {
            return;
        };
        let output = self.output.clone();
        let now = self.started.elapsed();
        for window in std::iter::once(window).chain(self.windows.visible_overlays()) {
            window.send_frame(&self.output, now, Some(Duration::ZERO), |_, _| {
                Some(output.clone())
            });
        }
    }
}

/// Lets clients hand over GPU buffers, when compositing on a GPU. The feedback names the
/// render node, so clients (and Xwayland) allocate on the GPU that composites.
fn create_dmabuf_global(
    display: &DisplayHandle,
    renderer: &mut OutputRenderer,
    dmabuf_state: &mut DmabufState,
) -> Result<Option<DmabufGlobal>, CompositorError> {
    let Some((node, formats)) = renderer.dmabuf_support() else {
        return Ok(None);
    };
    let feedback = DmabufFeedbackBuilder::new(node.dev_id(), formats)
        .build()
        .map_err(|err| CompositorError::Renderer(format!("dmabuf feedback: {err}")))?;
    Ok(Some(
        dmabuf_state.create_global_with_default_feedback::<State>(display, &feedback),
    ))
}

fn close_popups(grabs: &mut PopupGrabs) {
    for popup in grabs.take_all() {
        popup.send_popup_done();
    }
}

fn keyboard_focus(window: &Window) -> Option<KeyboardFocus> {
    if let Some(x11) = window.x11_surface() {
        return Some(KeyboardFocus::X11(x11.clone()));
    }
    let surface = window.wl_surface()?;
    Some(KeyboardFocus::Wayland(surface.into_owned()))
}

fn create_output(display: &DisplayHandle, resolution: Resolution) -> Output {
    let output = Output::new(
        "wayai-1".into(),
        PhysicalProperties {
            size: (0, 0).into(),
            subpixel: Subpixel::Unknown,
            make: "wayai".into(),
            model: "virtual".into(),
        },
    );
    let mode = output_mode(resolution);
    output.change_current_state(
        Some(mode),
        Some(Transform::Normal),
        None,
        Some((0, 0).into()),
    );
    output.set_preferred(mode);
    output.create_global::<State>(display);
    output
}

fn output_mode(resolution: Resolution) -> Mode {
    Mode {
        size: geometry::physical_size(resolution),
        refresh: REFRESH_MHZ,
    }
}
