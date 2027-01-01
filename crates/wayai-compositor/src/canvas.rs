use smithay::backend::allocator::Fourcc;
use smithay::backend::renderer::damage::OutputDamageTracker;
use smithay::backend::renderer::element::memory::MemoryRenderBufferRenderElement;
use smithay::backend::renderer::{Bind, ExportMem, ImportAll, ImportMem, Offscreen, Texture};
use smithay::desktop::space::render_output;
use smithay::desktop::{Space, Window};
use smithay::output::Output;
use smithay::utils::Rectangle;
use wayai_core::{Resolution, Screenshot};

use crate::error::RenderError;
use crate::geometry;

/// Shown where no app covers the output.
const CLEAR_COLOR: [f32; 4] = [0.0, 0.0, 0.0, 1.0];
/// Byte order R, G, B, A in memory, which is what [`Screenshot`] stores.
const FORMAT: Fourcc = Fourcc::Abgr8888;

/// Renders the space into an offscreen buffer `B` the size of the output, with any renderer
/// `R` that can draw into `B` and read it back.
pub struct Canvas<R, B> {
    renderer: R,
    buffer: B,
    damage: OutputDamageTracker,
    resolution: Resolution,
    last: Option<Screenshot>,
}

impl<R, B> Canvas<R, B>
where
    R: ImportAll + ImportMem + Offscreen<B> + Bind<B> + ExportMem,
    R::TextureId: Clone + Texture + Send + 'static,
{
    pub fn new(
        mut renderer: R,
        output: &Output,
        resolution: Resolution,
    ) -> Result<Self, RenderError> {
        let buffer = renderer
            .create_buffer(FORMAT, geometry::buffer_size(resolution))
            .map_err(renderer_error)?;
        Ok(Self {
            renderer,
            buffer,
            damage: OutputDamageTracker::from_output(output),
            resolution,
            last: None,
        })
    }

    pub fn renderer(&mut self) -> &mut R {
        &mut self.renderer
    }

    /// Matches a new output size.
    pub fn resize(&mut self, output: &Output, resolution: Resolution) -> Result<(), RenderError> {
        self.buffer = self
            .renderer
            .create_buffer(FORMAT, geometry::buffer_size(resolution))
            .map_err(renderer_error)?;
        self.damage = OutputDamageTracker::from_output(output);
        self.last = None;
        self.resolution = resolution;
        Ok(())
    }

    /// Return the cursor-free pixels shared by all consumers.
    pub fn screenshot(
        &mut self,
        space: &Space<Window>,
        output: &Output,
    ) -> Result<Screenshot, RenderError> {
        let mut target = self
            .renderer
            .bind(&mut self.buffer)
            .map_err(renderer_error)?;
        // The same offscreen buffer is reused. Force a full draw on the first
        // capture, after a resize, or if the last readback failed.
        let last = self.last.take();
        let rendered = render_output(
            output,
            &mut self.renderer,
            &mut target,
            1.0,
            usize::from(last.is_some()),
            [space],
            &[] as &[MemoryRenderBufferRenderElement<R>],
            &mut self.damage,
            CLEAR_COLOR,
        )
        .map_err(|err| RenderError::Compose(format!("{err:?}")))?;
        if rendered.damage.is_none()
            && let Some(last) = last
        {
            self.last = Some(last.clone());
            return Ok(last);
        }

        let region = Rectangle::from_size(geometry::buffer_size(self.resolution));
        let mapping = self
            .renderer
            .copy_framebuffer(&target, region, FORMAT)
            .map_err(renderer_error)?;
        let bytes = self
            .renderer
            .map_texture(&mapping)
            .map_err(renderer_error)?;
        let rgba = pack_rows(bytes, self.resolution);
        let shot = Screenshot::new(self.resolution, rgba)?;
        self.last = Some(shot.clone());
        Ok(shot)
    }
}

fn renderer_error(err: impl std::error::Error) -> RenderError {
    RenderError::Renderer(err.to_string())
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
