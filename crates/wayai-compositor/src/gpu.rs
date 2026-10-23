//! Opens a GPU for compositing: an EGL display on a DRM render node through EGL's device
//! platform, so no window system and no GBM are needed. The only module with `unsafe`.

use std::path::Path;

use smithay::backend::drm::{DrmNode, NodeType};
use smithay::backend::egl::{EGLContext, EGLDevice, EGLDisplay};
use smithay::backend::renderer::gles::GlesRenderer;

use crate::error::GpuError;

/// A GLES renderer and the render node it runs on.
pub struct OpenedGpu {
    pub renderer: GlesRenderer,
    pub node: DrmNode,
}

/// Opens the GPU at `wanted` (any of its DRM nodes), or else the first hardware GPU that
/// works. Software EGL devices (llvmpipe) are skipped: Pixman does that job better.
pub fn open(wanted: Option<&Path>) -> Result<OpenedGpu, GpuError> {
    let wanted_node = wanted.map(render_node_at).transpose()?;
    let devices = EGLDevice::enumerate().map_err(GpuError::Enumerate)?;
    for device in devices.filter(|device| !device.is_software()) {
        let Some(node) = device.try_get_render_node().ok().flatten() else {
            continue;
        };
        if wanted_node.is_some_and(|wanted| wanted != node) {
            continue;
        }
        match renderer_on(device) {
            Ok(renderer) => return Ok(OpenedGpu { renderer, node }),
            Err(err) => tracing::warn!(%err, %node, "GPU unusable for compositing"),
        }
    }
    Err(GpuError::NotFound {
        wanted: wanted.map(Path::to_path_buf),
    })
}

/// The render node of the GPU that `path` (a render or primary node) belongs to.
fn render_node_at(path: &Path) -> Result<DrmNode, GpuError> {
    let not_a_node = |source| GpuError::NotANode {
        path: path.to_path_buf(),
        source,
    };
    let node = DrmNode::from_path(path).map_err(not_a_node)?;
    match node.node_with_type(NodeType::Render) {
        Some(render) => render.map_err(not_a_node),
        None => Ok(node),
    }
}

#[expect(
    unsafe_code,
    reason = "smithay marks EGL display and GLES renderer creation unsafe"
)]
fn renderer_on(device: EGLDevice) -> Result<GlesRenderer, GpuError> {
    // SAFETY: wayai creates EGL displays only through smithay, so no other code holds or
    // terminates this display behind smithay's back.
    let display = unsafe { EGLDisplay::new(device) }.map_err(GpuError::Display)?;
    let context = EGLContext::new(&display).map_err(GpuError::Context)?;
    // SAFETY: the context was just created on this thread and is not current anywhere else.
    // The renderer is created and used on the compositor thread only (it is not `Send`).
    Ok(unsafe { GlesRenderer::new(context) }?)
}
