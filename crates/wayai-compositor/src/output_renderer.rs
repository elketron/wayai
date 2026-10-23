use smithay::backend::allocator::Fourcc;
use smithay::backend::renderer::damage::OutputDamageTracker;
use smithay::backend::renderer::element::solid::SolidColorRenderElement;
use smithay::backend::renderer::pixman::{PixmanError, PixmanRenderer};
use smithay::backend::renderer::{Bind, ExportMem, Offscreen};
use smithay::desktop::space::render_output;
use smithay::desktop::{Space, Window};
use smithay::output::Output;
use smithay::reexports::pixman::Image;
use smithay::utils::Rectangle;
use wayai_core::{Resolution, Screenshot};

use crate::error::RenderError;
use crate::{CompositorError, geometry};

/// Shown where no app covers the output.
const CLEAR_COLOR: [f32; 4] = [0.0, 0.0, 0.0, 1.0];
/// Byte order R, G, B, A in memory, which is what [`Screenshot`] stores.
const FORMAT: Fourcc = Fourcc::Abgr8888;

/// Renders the space into an offscreen Pixman image the size of the output.
pub struct OutputRenderer {
    renderer: PixmanRenderer,
    buffer: Image<'static, 'static>,
    damage: OutputDamageTracker,
    resolution: Resolution,
}

impl OutputRenderer {
    pub fn new(output: &Output, resolution: Resolution) -> Result<Self, CompositorError> {
        let to_error = |err: PixmanError| CompositorError::Renderer(err.to_string());
        let mut renderer = PixmanRenderer::new().map_err(to_error)?;
        let buffer = renderer
            .create_buffer(FORMAT, geometry::buffer_size(resolution))
            .map_err(to_error)?;
        Ok(Self {
            renderer,
            buffer,
            damage: OutputDamageTracker::from_output(output),
            resolution,
        })
    }

    /// Redraws the whole output and returns its pixels.
    pub fn screenshot(
        &mut self,
        space: &Space<Window>,
        output: &Output,
    ) -> Result<Screenshot, RenderError> {
        let mut target = self.renderer.bind(&mut self.buffer)?;
        // Age 0 forces a full redraw, so the result never depends on earlier frames.
        render_output::<_, SolidColorRenderElement, _, _>(
            output,
            &mut self.renderer,
            &mut target,
            1.0,
            0,
            [space],
            &[],
            &mut self.damage,
            CLEAR_COLOR,
        )
        .map_err(|err| RenderError::Compose(format!("{err:?}")))?;

        let region = Rectangle::from_size(geometry::buffer_size(self.resolution));
        let mapping = self.renderer.copy_framebuffer(&target, region, FORMAT)?;
        let bytes = self.renderer.map_texture(&mapping)?;
        let rgba = pack_rows(bytes, self.resolution);
        Ok(Screenshot::new(self.resolution, rgba)?)
    }
}

/// Drops any row padding so the pixels are tightly packed.
fn pack_rows(bytes: &[u8], resolution: Resolution) -> Vec<u8> {
    let height = resolution.height() as usize;
    let row_len = resolution.width() as usize * 4;
    let stride = bytes.len() / height.max(1);
    if stride == row_len {
        return bytes.to_vec();
    }
    bytes
        .chunks_exact(stride)
        .flat_map(|row| &row[..row_len])
        .copied()
        .collect()
}
