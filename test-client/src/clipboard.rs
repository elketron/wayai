//! The clipboard part of the test clients' command line: `--copy TEXT` puts TEXT on the
//! clipboard, `--paste` reads it. Both report on stdout ([`crate::event::ClientEvent`]).

use anyhow::{Context, Result, bail};

/// Text mime types, preferred first.
pub const TEXT_MIMES: [&str; 3] = ["text/plain;charset=utf-8", "UTF8_STRING", "text/plain"];

/// What a test client does with the clipboard.
pub enum ClipboardTask {
    None,
    /// Put this text on the clipboard.
    Copy(String),
    /// Read the clipboard once.
    Paste,
}

/// Reads the task from the process arguments.
///
/// # Errors
/// Returns an error for unknown arguments or `--copy` without text.
pub fn task_from_args() -> Result<ClipboardTask> {
    let mut args = std::env::args().skip(1);
    match args.next().as_deref() {
        None => Ok(ClipboardTask::None),
        Some("--copy") => Ok(ClipboardTask::Copy(
            args.next().context("--copy needs text")?,
        )),
        Some("--paste") => Ok(ClipboardTask::Paste),
        Some(other) => bail!("unknown argument {other:?}"),
    }
}
