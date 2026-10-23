use std::ffi::OsString;
use std::time::{Duration, Instant};

use smithay::desktop::{PopupManager, Space, Window};
use smithay::input::keyboard::KeyboardHandle;
use smithay::input::pointer::PointerHandle;
use smithay::input::{Seat, SeatState};
use smithay::output::{Mode, Output, PhysicalProperties, Subpixel};
use smithay::reexports::calloop::channel::Sender;
use smithay::reexports::calloop::{LoopHandle, LoopSignal};
use smithay::reexports::wayland_server::DisplayHandle;
use smithay::utils::{SERIAL_COUNTER, Transform};
use smithay::wayland::compositor::CompositorState;
use smithay::wayland::output::OutputManagerState;
use smithay::wayland::seat::WaylandFocus;
use smithay::wayland::shell::xdg::XdgShellState;
use smithay::wayland::shm::ShmState;
use wayai_core::{Command, CommandError, Resolution};

use crate::CompositorError;
use crate::apps::{self, AppRegistry, ProcessEvent};
use crate::geometry;
use crate::input::{self, KeyLookup};
use crate::loop_data::LoopData;
use crate::loop_wiring::LoopWiring;
use crate::output_renderer::OutputRenderer;
use crate::window_stack::WindowStack;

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
    #[expect(
        dead_code,
        reason = "kept alive so the xdg-output global stays registered"
    )]
    output_manager_state: OutputManagerState,
    pub seat_state: SeatState<Self>,
    /// The agent's seat. Its input is injected by the compositor, never read from hardware.
    #[expect(
        dead_code,
        reason = "kept alive so the wl_seat global stays registered"
    )]
    seat: Seat<Self>,
    pub pointer: PointerHandle<Self>,
    pub keyboard: KeyboardHandle<Self>,
    pub keys: KeyLookup,
    /// Hidden until the agent first uses the pointer, so untouched screenshots show only apps.
    pub cursor_visible: bool,
    pub space: Space<Window>,
    pub popups: PopupManager,
    pub windows: WindowStack,
    pub apps: AppRegistry,
    pub loop_handle: LoopHandle<'static, LoopData>,
    pub process_events: Sender<ProcessEvent>,
    pub socket_name: OsString,
    pub output: Output,
    pub resolution: Resolution,
    renderer: OutputRenderer,
    loop_signal: LoopSignal,
    started: Instant,
}

impl State {
    pub fn new(
        display: &DisplayHandle,
        wiring: LoopWiring,
        resolution: Resolution,
    ) -> Result<Self, CompositorError> {
        let output = create_output(display, resolution);
        let mut space = Space::default();
        space.map_output(&output, (0, 0));
        let renderer = OutputRenderer::new(&output, resolution)?;
        let mut seat_state = SeatState::new();
        let mut seat = seat_state.new_wl_seat(display, "agent");
        let pointer = seat.add_pointer();
        let keyboard = seat
            .add_keyboard(input::xkb_config(), 200, 25)
            .map_err(|err| CompositorError::Keyboard(err.to_string()))?;
        let keys = KeyLookup::new(&input::xkb_config())
            .map_err(|err| CompositorError::Keyboard(err.to_string()))?;

        Ok(Self {
            compositor_state: CompositorState::new::<Self>(display),
            xdg_shell_state: XdgShellState::new::<Self>(display),
            shm_state: ShmState::new::<Self>(display, []),
            output_manager_state: OutputManagerState::new_with_xdg_output::<Self>(display),
            seat_state,
            seat,
            pointer,
            keyboard,
            keys,
            cursor_visible: false,
            space,
            popups: PopupManager::default(),
            windows: WindowStack::default(),
            apps: AppRegistry::default(),
            loop_handle: wiring.handle,
            process_events: wiring.process_events,
            socket_name: wiring.socket_name,
            output,
            resolution,
            renderer,
            loop_signal: wiring.signal,
            started: Instant::now(),
        })
    }

    pub fn handle_command(&mut self, command: Command) {
        match command {
            Command::Screenshot(reply) => {
                let cursor = self.cursor_visible.then(|| self.pointer.current_location());
                let result = self
                    .renderer
                    .screenshot(&self.space, &self.output, cursor)
                    .map_err(|err| CommandError::Render(err.to_string()));
                // The requester may have given up waiting; that is not our problem.
                let _ = reply.send(result);
            }
            Command::Input(action, reply) => {
                let _ = reply.send(input::apply(self, action));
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
            Command::Kill(id, reply) => apps::commands::kill(self, id, reply),
            Command::Restart(id, reply) => apps::commands::restart(self, id, reply),
        }
    }

    pub fn stop(&self) {
        tracing::info!("all compositor handles dropped, stopping");
        apps::commands::terminate_all(self);
        self.loop_signal.stop();
    }

    /// Makes the top of the window stack the only window in the space, and gives it the
    /// agent's keyboard focus.
    pub fn show_visible(&mut self) {
        let mapped: Vec<Window> = self.space.elements().cloned().collect();
        for window in &mapped {
            self.space.unmap_elem(window);
        }
        let visible = self.windows.visible().cloned();
        if let Some(window) = &visible {
            self.space.map_element(window.clone(), (0, 0), true);
        }
        let focus =
            visible.and_then(|window| window.wl_surface().map(std::borrow::Cow::into_owned));
        let keyboard = self.keyboard.clone();
        keyboard.set_focus(self, focus, SERIAL_COUNTER.next_serial());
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
        window.send_frame(
            &self.output,
            self.started.elapsed(),
            Some(Duration::ZERO),
            |_, _| Some(output.clone()),
        );
    }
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
    let mode = Mode {
        size: geometry::physical_size(resolution),
        refresh: REFRESH_MHZ,
    };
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
