use std::path::PathBuf;

use smithay::backend::drm::CreateDrmNodeError;
use smithay::backend::egl;
use smithay::backend::renderer::gles::GlesError;
use smithay::reexports::wayland_server::BindError;
use thiserror::Error;
use wayai_core::ScreenshotError;

#[derive(Debug, Error)]
pub enum CompositorError {
    #[error("could not bind the Wayland socket: {0}")]
    Socket(#[from] BindError),
    #[error("could not create the Wayland display: {0}")]
    Display(String),
    #[error("event loop failed: {0}")]
    EventLoop(String),
    #[error("could not set up the agent keyboard: {0}")]
    Keyboard(String),
    #[error("could not create the renderer: {0}")]
    Renderer(String),
    #[error(transparent)]
    Gpu(#[from] GpuError),
    #[error("could not set up the output: {0}")]
    Output(#[from] RenderError),
    #[error("could not start the compositor thread: {0}")]
    Thread(#[from] std::io::Error),
    #[error("the compositor thread exited during startup")]
    StartupAborted,
    #[error("the compositor thread panicked")]
    Panicked,
}

/// Why no GPU could be opened for compositing.
#[derive(Debug, Error)]
pub enum GpuError {
    #[error("{path} is not a DRM device node: {source}")]
    NotANode {
        path: PathBuf,
        source: CreateDrmNodeError,
    },
    #[error("could not list GPUs through EGL: {0}")]
    Enumerate(#[source] egl::Error),
    #[error("could not open an EGL display: {0}")]
    Display(#[source] egl::Error),
    #[error("could not create an EGL context: {0}")]
    Context(#[source] egl::Error),
    #[error("could not create the GLES renderer: {0}")]
    Gles(#[from] GlesError),
    #[error("no usable GPU found{}", wanted.as_ref().map(|path| format!(" at {}", path.display())).unwrap_or_default())]
    NotFound { wanted: Option<PathBuf> },
}

/// Why a screenshot could not be rendered. Internal; reported to the agent as text.
#[derive(Debug, Error)]
pub enum RenderError {
    #[error("renderer failed: {0}")]
    Renderer(String),
    #[error("could not compose the output: {0}")]
    Compose(String),
    #[error(transparent)]
    Screenshot(#[from] ScreenshotError),
}

#[derive(Debug, Error)]
#[error("could not compile the {layout:?} keymap")]
pub struct KeymapError {
    pub layout: String,
}
