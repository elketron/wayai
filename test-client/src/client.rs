use anyhow::{Context, Result};
use smithay_client_toolkit::compositor::{CompositorHandler, CompositorState};
use smithay_client_toolkit::output::{OutputHandler, OutputState};
use smithay_client_toolkit::reexports::client::globals::GlobalList;
use smithay_client_toolkit::reexports::client::protocol::{wl_output, wl_shm, wl_surface};
use smithay_client_toolkit::reexports::client::{Connection, QueueHandle};
use smithay_client_toolkit::registry::{ProvidesRegistryState, RegistryState};
use smithay_client_toolkit::shell::WaylandSurface;
use smithay_client_toolkit::shell::xdg::XdgShell;
use smithay_client_toolkit::shell::xdg::window::{
    Window, WindowConfigure, WindowDecorations, WindowHandler,
};
use smithay_client_toolkit::shm::slot::SlotPool;
use smithay_client_toolkit::shm::{Shm, ShmHandler};
use smithay_client_toolkit::{delegate_registry, registry_handlers};
use test_client::pattern;

/// Size used when the compositor leaves the choice to us.
const FALLBACK_SIDE: u32 = 256;

pub struct TestClient {
    registry_state: RegistryState,
    output_state: OutputState,
    shm: Shm,
    pool: SlotPool,
    window: Window,
    exit: bool,
}

impl TestClient {
    pub fn new(globals: &GlobalList, qh: &QueueHandle<Self>) -> Result<Self> {
        let compositor = CompositorState::bind(globals, qh).context("wl_compositor missing")?;
        let xdg_shell = XdgShell::bind(globals, qh).context("xdg_wm_base missing")?;
        let shm = Shm::bind(globals, qh).context("wl_shm missing")?;
        let pool = SlotPool::new(256 * 256 * 4, &shm).context("create shm pool")?;

        let surface = compositor.create_surface(qh);
        let window = xdg_shell.create_window(surface, WindowDecorations::ServerDefault, qh);
        window.set_title("wayai test-client");
        window.set_app_id("wayai.test-client");
        // The initial commit without a buffer asks the compositor for a configure.
        window.commit();

        Ok(Self {
            registry_state: RegistryState::new(globals),
            output_state: OutputState::new(globals, qh),
            shm,
            pool,
            window,
            exit: false,
        })
    }

    pub fn should_exit(&self) -> bool {
        self.exit
    }

    fn draw(&mut self, width: u32, height: u32) -> Result<()> {
        let w = i32::try_from(width).context("width too large")?;
        let h = i32::try_from(height).context("height too large")?;
        let stride = w.checked_mul(4).context("stride too large")?;
        let (buffer, canvas) = self
            .pool
            .create_buffer(w, h, stride, wl_shm::Format::Argb8888)
            .context("create shm buffer")?;
        pattern::fill_argb8888(canvas, width as usize, height as usize);

        let surface = self.window.wl_surface();
        surface.damage_buffer(0, 0, w, h);
        buffer.attach_to(surface).context("attach buffer")?;
        self.window.commit();
        tracing::info!(width, height, "drew test pattern");
        Ok(())
    }
}

impl WindowHandler for TestClient {
    fn request_close(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &Window) {
        self.exit = true;
    }

    fn configure(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &Window,
        configure: WindowConfigure,
        _: u32,
    ) {
        let width = configure
            .new_size
            .0
            .map_or(FALLBACK_SIDE, std::num::NonZeroU32::get);
        let height = configure
            .new_size
            .1
            .map_or(FALLBACK_SIDE, std::num::NonZeroU32::get);
        if let Err(err) = self.draw(width, height) {
            tracing::error!(?err, "failed to draw");
            self.exit = true;
        }
    }
}

impl CompositorHandler for TestClient {
    fn scale_factor_changed(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_surface::WlSurface,
        _: i32,
    ) {
    }

    fn transform_changed(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_surface::WlSurface,
        _: wl_output::Transform,
    ) {
    }

    fn frame(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: u32) {}

    fn surface_enter(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_surface::WlSurface,
        _: &wl_output::WlOutput,
    ) {
    }

    fn surface_leave(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_surface::WlSurface,
        _: &wl_output::WlOutput,
    ) {
    }
}

impl OutputHandler for TestClient {
    fn output_state(&mut self) -> &mut OutputState {
        &mut self.output_state
    }

    fn new_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}

    fn update_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}

    fn output_destroyed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
}

impl ShmHandler for TestClient {
    fn shm_state(&mut self) -> &mut Shm {
        &mut self.shm
    }
}

impl ProvidesRegistryState for TestClient {
    fn registry(&mut self) -> &mut RegistryState {
        &mut self.registry_state
    }

    registry_handlers![OutputState];
}

delegate_registry!(TestClient);
smithay_client_toolkit::delegate_dispatch2!(TestClient);
