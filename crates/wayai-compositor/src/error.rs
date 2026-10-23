use smithay::backend::renderer::pixman::PixmanError;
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
    #[error("could not start the compositor thread: {0}")]
    Thread(#[from] std::io::Error),
    #[error("the compositor thread exited during startup")]
    StartupAborted,
    #[error("the compositor thread panicked")]
    Panicked,
}

/// Why a screenshot could not be rendered. Internal; reported to the agent as text.
#[derive(Debug, Error)]
pub enum RenderError {
    #[error(transparent)]
    Pixman(#[from] PixmanError),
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
