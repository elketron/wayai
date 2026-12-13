//! X11 twin of `test-client`, for testing wayai's Xwayland support: draws the same quadrant
//! pattern and reports the same events on stdout, including `--copy TEXT` and `--paste`.

mod keymap;
mod x11_client;
mod x11_clipboard;

use anyhow::Result;
use test_client::options;

use crate::x11_client::X11Client;

fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .init();
    let opts = options::from_args()?;
    X11Client::connect(opts.clipboard, opts.x11_secondary)?.run()
}
