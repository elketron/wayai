use thiserror::Error;

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum ResolutionError {
    #[error("resolution must look like WIDTHxHEIGHT, e.g. 1280x800; got {0:?}")]
    Malformed(String),
    #[error("resolution {width}x{height} is out of range; each side must be 1..={max}")]
    OutOfRange { width: u32, height: u32, max: u32 },
}

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum ScreenshotError {
    #[error("screenshot of {width}x{height} needs {expected} RGBA bytes, got {actual}")]
    WrongLength {
        width: u32,
        height: u32,
        expected: usize,
        actual: usize,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum CommandError {
    #[error("the compositor has stopped; restart wayai")]
    CompositorStopped,
    #[error("rendering failed: {0}")]
    Render(String),
}
