//! The test clients' command line:
//!
//! - `--copy TEXT` puts TEXT on the clipboard; `--paste` reads it once.
//! - `--a11y` publishes a small accessibility tree on `AT_SPI_BUS_ADDRESS`.
//! - `--animate N` redraws N more frames after the first, one per frame callback, moving a
//!   square of `--damage-side S` pixels (default 40) and damaging only where it was and is.

use anyhow::{Context, Result, bail};

use crate::clipboard::ClipboardTask;

pub struct Options {
    pub clipboard: ClipboardTask,
    pub animation: Option<Animation>,
    pub a11y: bool,
    /// X11 only: open a secondary window after the first draw ("utility", "menu" or "dialog").
    pub x11_secondary: Option<String>,
}

#[derive(Debug, Clone, Copy)]
pub struct Animation {
    pub frames: u32,
    pub side: u32,
}

/// Reads the options from the process arguments.
///
/// # Errors
/// Returns an error for unknown arguments or missing or invalid values.
pub fn from_args() -> Result<Options> {
    let mut options = Options {
        clipboard: ClipboardTask::None,
        animation: None,
        a11y: false,
        x11_secondary: None,
    };
    let mut side = 40;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        let mut value = || args.next().with_context(|| format!("{arg} needs a value"));
        match arg.as_str() {
            "--copy" => options.clipboard = ClipboardTask::Copy(value()?),
            "--paste" => options.clipboard = ClipboardTask::Paste,
            "--a11y" => options.a11y = true,
            "--animate" => {
                let frames = value()?.parse().context("--animate takes a frame count")?;
                options.animation = Some(Animation { frames, side: 0 });
            }
            "--damage-side" => side = value()?.parse().context("--damage-side takes pixels")?,
            "--x11-secondary" => options.x11_secondary = Some(value()?),
            other => bail!("unknown argument {other:?}"),
        }
    }
    if let Some(animation) = &mut options.animation {
        animation.side = side;
    }
    Ok(options)
}
