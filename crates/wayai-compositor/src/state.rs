use std::time::{Duration, Instant};

use smithay::desktop::{PopupManager, Space, Window};
use smithay::input::{Seat, SeatState};
use smithay::output::{Mode, Output, PhysicalProperties, Subpixel};
use smithay::reexports::calloop::LoopSignal;
use smithay::reexports::wayland_server::DisplayHandle;
use smithay::utils::Transform;
use smithay::wayland::compositor::CompositorState;
use smithay::wayland::output::OutputManagerState;
use smithay::wayland::shell::xdg::XdgShellState;
use smithay::wayland::shm::ShmState;
use wayai_core::{Command, CommandError, Resolution};

use crate::CompositorError;
use crate::geometry;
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
    #[expect(dead_code, reason = "input injection is not implemented yet")]
    pub seat: Seat<Self>,
    pub space: Space<Window>,
    pub popups: PopupManager,
    pub windows: WindowStack,
    pub output: Output,
    pub resolution: Resolution,
    renderer: OutputRenderer,
    loop_signal: LoopSignal,
    started: Instant,
}

impl State {
    pub fn new(
        display: &DisplayHandle,
        loop_signal: LoopSignal,
        resolution: Resolution,
    ) -> Result<Self, CompositorError> {
        let output = create_output(display, resolution);
        let mut space = Space::default();
        space.map_output(&output, (0, 0));
        let renderer = OutputRenderer::new(&output, resolution)?;
        let mut seat_state = SeatState::new();
        let seat = seat_state.new_wl_seat(display, "agent");

        Ok(Self {
            compositor_state: CompositorState::new::<Self>(display),
            xdg_shell_state: XdgShellState::new::<Self>(display),
            shm_state: ShmState::new::<Self>(display, []),
            output_manager_state: OutputManagerState::new_with_xdg_output::<Self>(display),
            seat_state,
            seat,
            space,
            popups: PopupManager::default(),
            windows: WindowStack::default(),
            output,
            resolution,
            renderer,
            loop_signal,
            started: Instant::now(),
        })
    }

    pub fn handle_command(&mut self, command: Command) {
        match command {
            Command::Screenshot(reply) => {
                let result = self
                    .renderer
                    .screenshot(&self.space, &self.output)
                    .map_err(|err| CommandError::Render(err.to_string()));
                // The requester may have given up waiting; that is not our problem.
                let _ = reply.send(result);
            }
        }
    }

    pub fn stop(&self) {
        tracing::info!("all compositor handles dropped, stopping");
        self.loop_signal.stop();
    }

    /// Makes the top of the window stack the only window in the space.
    pub fn show_visible(&mut self) {
        let mapped: Vec<Window> = self.space.elements().cloned().collect();
        for window in &mapped {
            self.space.unmap_elem(window);
        }
        if let Some(window) = self.windows.visible() {
            self.space.map_element(window.clone(), (0, 0), true);
        }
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
