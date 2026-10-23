use std::fs::File;
use std::os::fd::AsFd;

use anyhow::{Context, Result, bail};
use gbm::{BufferObject, BufferObjectFlags, Device, Format};
use smithay_client_toolkit::compositor::{CompositorHandler, CompositorState};
use smithay_client_toolkit::dmabuf::{DmabufFeedback, DmabufHandler, DmabufState};
use smithay_client_toolkit::output::{OutputHandler, OutputState};
use smithay_client_toolkit::reexports::client::globals::GlobalList;
use smithay_client_toolkit::reexports::client::protocol::{wl_buffer, wl_output, wl_surface};
use smithay_client_toolkit::reexports::client::{Connection, QueueHandle};
use smithay_client_toolkit::reexports::protocols::wp::linux_dmabuf::zv1::client::{
    zwp_linux_buffer_params_v1, zwp_linux_dmabuf_feedback_v1,
};
use smithay_client_toolkit::registry::{ProvidesRegistryState, RegistryState};
use smithay_client_toolkit::shell::WaylandSurface;
use smithay_client_toolkit::shell::xdg::XdgShell;
use smithay_client_toolkit::shell::xdg::window::{
    Window, WindowConfigure, WindowDecorations, WindowHandler,
};
use smithay_client_toolkit::{delegate_registry, registry_handlers};
use test_client::event::{ClientEvent, emit};
use test_client::pattern;

use crate::render_node;

/// Size used when the compositor leaves the choice to us.
const FALLBACK_SIDE: u32 = 256;

pub struct DmabufClient {
    registry_state: RegistryState,
    output_state: OutputState,
    dmabuf: DmabufState,
    window: Window,
    /// The GPU the compositor's feedback names, once it arrived.
    gpu: Option<Device<File>>,
    /// The configured size, waiting for the GPU if it is not known yet.
    pending_size: Option<(u32, u32)>,
    /// The buffer on screen; kept alive while the compositor may read it.
    shown: Option<(wl_buffer::WlBuffer, BufferObject<()>)>,
    exit: bool,
}

impl DmabufClient {
    pub fn new(globals: &GlobalList, qh: &QueueHandle<Self>) -> Result<Self> {
        let compositor = CompositorState::bind(globals, qh).context("wl_compositor missing")?;
        let xdg_shell = XdgShell::bind(globals, qh).context("xdg_wm_base missing")?;
        let dmabuf = DmabufState::new(globals, qh);
        if dmabuf.version().is_none_or(|version| version < 4) {
            bail!("zwp_linux_dmabuf_v1 version 4 (with feedback) missing");
        }
        dmabuf
            .get_default_feedback(qh)
            .context("request dmabuf feedback")?;

        let surface = compositor.create_surface(qh);
        let window = xdg_shell.create_window(surface, WindowDecorations::ServerDefault, qh);
        window.set_title("wayai test-client-dmabuf");
        window.set_app_id("wayai.test-client-dmabuf");
        window.commit();

        Ok(Self {
            registry_state: RegistryState::new(globals),
            output_state: OutputState::new(globals, qh),
            dmabuf,
            window,
            gpu: None,
            pending_size: None,
            shown: None,
            exit: false,
        })
    }

    pub fn should_exit(&self) -> bool {
        self.exit
    }

    fn fail(&mut self, err: &anyhow::Error) {
        emit(&ClientEvent::Error {
            message: format!("{err:#}"),
        });
        self.exit = true;
    }

    /// Draws once both the size and the GPU are known.
    fn draw_if_ready(&mut self, qh: &QueueHandle<Self>) {
        let (Some(gpu), Some((width, height))) = (&self.gpu, self.pending_size) else {
            return;
        };
        match draw(gpu, &self.dmabuf, &self.window, qh, width, height) {
            Ok(shown) => {
                self.shown = Some(shown);
                self.pending_size = None;
                emit(&ClientEvent::Drew { width, height });
            }
            Err(err) => self.fail(&err),
        }
    }
}

/// Allocates a linear GPU buffer, fills it with the pattern through a CPU mapping, and
/// shows it.
fn draw(
    gpu: &Device<File>,
    dmabuf: &DmabufState,
    window: &Window,
    qh: &QueueHandle<DmabufClient>,
    width: u32,
    height: u32,
) -> Result<(wl_buffer::WlBuffer, BufferObject<()>)> {
    let mut bo = gpu
        .create_buffer_object::<()>(
            width,
            height,
            Format::Argb8888,
            BufferObjectFlags::LINEAR | BufferObjectFlags::RENDERING,
        )
        .context("allocate a GBM buffer")?;
    bo.map_mut(0, 0, width, height, |mapped| {
        let stride = mapped.stride() as usize;
        fill_rows(mapped.buffer_mut(), stride, width, height);
    })
    .context("map the GBM buffer")?;

    let fd = bo.fd().context("export the buffer as a dmabuf")?;
    let params = dmabuf.create_params(qh).context("create dmabuf params")?;
    params.add(
        fd.as_fd(),
        0,
        bo.offset(0),
        bo.stride(),
        bo.modifier().into(),
    );
    let (buffer, _) = params.create_immed(
        i32::try_from(width)?,
        i32::try_from(height)?,
        Format::Argb8888 as u32,
        zwp_linux_buffer_params_v1::Flags::empty(),
        qh,
    );
    let surface = window.wl_surface();
    surface.damage_buffer(0, 0, i32::try_from(width)?, i32::try_from(height)?);
    surface.attach(Some(&buffer), 0, 0);
    window.commit();
    Ok((buffer, bo))
}

/// Writes the pattern row by row, since a mapping's stride may exceed `width * 4`.
fn fill_rows(mapped: &mut [u8], stride: usize, width: u32, height: u32) {
    let (width, height) = (width as usize, height as usize);
    let mut row = vec![0; width * 4];
    for (y, line) in mapped.chunks_mut(stride).take(height).enumerate() {
        for (x, pixel) in row.chunks_exact_mut(4).enumerate() {
            let [r, g, b, a] = pattern::color_at(x, y, width, height);
            pixel.copy_from_slice(&[b, g, r, a]);
        }
        line[..width * 4].copy_from_slice(&row);
    }
}

impl DmabufHandler for DmabufClient {
    fn dmabuf_state(&mut self) -> &mut DmabufState {
        &mut self.dmabuf
    }

    fn dmabuf_feedback(
        &mut self,
        _: &Connection,
        qh: &QueueHandle<Self>,
        _: &zwp_linux_dmabuf_feedback_v1::ZwpLinuxDmabufFeedbackV1,
        feedback: DmabufFeedback,
    ) {
        let opened = render_node::open(feedback.main_device())
            .and_then(|file| Device::new(file).context("open GBM on the render node"));
        match opened {
            Ok(gpu) => self.gpu = Some(gpu),
            Err(err) => return self.fail(&err),
        }
        self.draw_if_ready(qh);
    }

    fn created(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &zwp_linux_buffer_params_v1::ZwpLinuxBufferParamsV1,
        _: wl_buffer::WlBuffer,
    ) {
    }

    fn failed(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &zwp_linux_buffer_params_v1::ZwpLinuxBufferParamsV1,
    ) {
        self.fail(&anyhow::anyhow!("the compositor rejected the dmabuf"));
    }

    fn released(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_buffer::WlBuffer) {}
}

impl WindowHandler for DmabufClient {
    fn request_close(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &Window) {
        self.exit = true;
    }

    fn configure(
        &mut self,
        _: &Connection,
        qh: &QueueHandle<Self>,
        _: &Window,
        configure: WindowConfigure,
        _: u32,
    ) {
        let side =
            |size: Option<std::num::NonZeroU32>| size.map_or(FALLBACK_SIDE, std::num::NonZero::get);
        self.pending_size = Some((side(configure.new_size.0), side(configure.new_size.1)));
        self.draw_if_ready(qh);
    }
}

impl CompositorHandler for DmabufClient {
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

impl OutputHandler for DmabufClient {
    fn output_state(&mut self) -> &mut OutputState {
        &mut self.output_state
    }

    fn new_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}

    fn update_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}

    fn output_destroyed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
}

impl ProvidesRegistryState for DmabufClient {
    fn registry(&mut self) -> &mut RegistryState {
        &mut self.registry_state
    }

    registry_handlers![OutputState];
}

delegate_registry!(DmabufClient);
smithay_client_toolkit::delegate_dispatch2!(DmabufClient);
