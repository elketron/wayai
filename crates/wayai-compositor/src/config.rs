use std::path::PathBuf;

use wayai_core::Resolution;

#[derive(Debug, Clone, Default)]
pub struct CompositorConfig {
    /// Size of the virtual output.
    pub resolution: Resolution,
    /// Wayland socket name inside `XDG_RUNTIME_DIR`. `None` picks a unique `wayai-PID-N`.
    pub socket_name: Option<String>,
    /// Start Xwayland so X11 apps can run. If it cannot start, wayai runs Wayland-only.
    pub xwayland: bool,
    /// What composites the output.
    pub renderer: RendererChoice,
    /// Environment variables for every launched app, e.g. the accessibility bus. A launch's
    /// own variables override them.
    pub app_env: Vec<(String, String)>,
}

/// What composites the output. With a GPU, clients can also hand over GPU buffers (dmabufs)
/// instead of copying pixels through shared memory.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum RendererChoice {
    /// The first GPU that works, else software.
    #[default]
    Auto,
    /// Pixman on the CPU. Clients can only share memory buffers.
    Software,
    /// GLES on a GPU: the given DRM node, or the first GPU that works. Startup fails if
    /// none does.
    Gpu(Option<PathBuf>),
}
