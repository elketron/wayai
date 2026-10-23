use smithay::backend::allocator::Format;
use smithay::backend::allocator::dmabuf::Dmabuf;
use smithay::backend::drm::DrmNode;
use smithay::backend::renderer::ImportDma;
use smithay::backend::renderer::gles::{GlesRenderbuffer, GlesRenderer};
use smithay::backend::renderer::pixman::PixmanRenderer;
use smithay::desktop::{Space, Window};
use smithay::output::Output;
use smithay::reexports::pixman::Image;
use smithay::utils::{Logical, Point};
use wayai_core::{Resolution, Screenshot};

use crate::canvas::Canvas;
use crate::config::RendererChoice;
use crate::error::RenderError;
use crate::{CompositorError, gpu};

/// Composites the output: with GLES on a GPU, or with Pixman on the CPU.
pub enum OutputRenderer {
    Gpu {
        canvas: Box<Canvas<GlesRenderer, GlesRenderbuffer>>,
        /// The render node clients should allocate GPU buffers on.
        node: DrmNode,
    },
    Software(Box<Canvas<PixmanRenderer, Image<'static, 'static>>>),
}

impl OutputRenderer {
    pub fn new(
        choice: &RendererChoice,
        output: &Output,
        resolution: Resolution,
    ) -> Result<Self, CompositorError> {
        let wanted = match choice {
            RendererChoice::Software => return Self::software(output, resolution),
            RendererChoice::Gpu(wanted) => wanted.as_deref(),
            RendererChoice::Auto => None,
        };
        let gpu = match gpu::open(wanted) {
            Ok(gpu) => gpu,
            Err(err) if *choice == RendererChoice::Auto => {
                tracing::warn!(%err, "no GPU for compositing, using the software renderer");
                return Self::software(output, resolution);
            }
            Err(err) => return Err(err.into()),
        };
        tracing::info!(node = %gpu.node, "compositing on the GPU");
        let canvas = Canvas::new(gpu.renderer, output, resolution)?;
        Ok(Self::Gpu {
            canvas: Box::new(canvas),
            node: gpu.node,
        })
    }

    fn software(output: &Output, resolution: Resolution) -> Result<Self, CompositorError> {
        let renderer =
            PixmanRenderer::new().map_err(|err| CompositorError::Renderer(err.to_string()))?;
        tracing::info!("compositing in software (Pixman)");
        let canvas = Canvas::new(renderer, output, resolution)?;
        Ok(Self::Software(Box::new(canvas)))
    }

    /// The render node and the dmabuf formats it can import, when compositing on a GPU.
    pub fn dmabuf_support(&mut self) -> Option<(DrmNode, Vec<Format>)> {
        match self {
            Self::Gpu { canvas, node } => Some((
                *node,
                canvas.renderer().dmabuf_formats().into_iter().collect(),
            )),
            Self::Software(_) => None,
        }
    }

    /// Checks that a client's dmabuf can be drawn, by importing it.
    pub fn import_dmabuf(&mut self, dmabuf: &Dmabuf) -> Result<(), RenderError> {
        let Self::Gpu { canvas, .. } = self else {
            return Err(RenderError::Renderer(
                "dmabufs need the GPU renderer".to_owned(),
            ));
        };
        canvas
            .renderer()
            .import_dmabuf(dmabuf, None)
            .map(drop)
            .map_err(|err| RenderError::Renderer(err.to_string()))
    }

    /// Matches a new output size.
    pub fn resize(&mut self, output: &Output, resolution: Resolution) -> Result<(), RenderError> {
        match self {
            Self::Gpu { canvas, .. } => canvas.resize(output, resolution),
            Self::Software(canvas) => canvas.resize(output, resolution),
        }
    }

    /// Redraws the whole output and returns its pixels. The agent cursor is drawn with its
    /// tip at `cursor`, if given.
    pub fn screenshot(
        &mut self,
        space: &Space<Window>,
        output: &Output,
        cursor: Option<Point<f64, Logical>>,
    ) -> Result<Screenshot, RenderError> {
        match self {
            Self::Gpu { canvas, .. } => canvas.screenshot(space, output, cursor),
            Self::Software(canvas) => canvas.screenshot(space, output, cursor),
        }
    }
}
