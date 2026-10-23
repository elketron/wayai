use std::path::PathBuf;

use thiserror::Error;
use wayai_core::GoldenName;

/// Why a golden could not be saved or loaded. Written for the agent.
#[derive(Debug, Error)]
pub enum GoldenError {
    #[error("no golden named {name:?} in {}; save one with save_golden, or call list_goldens", dir.display())]
    NotFound { name: GoldenName, dir: PathBuf },
    #[error("golden {name:?} is unreadable: {reason}")]
    Corrupt { name: GoldenName, reason: String },
    #[error("could not access the goldens directory {}: {source}", dir.display())]
    Io {
        dir: PathBuf,
        source: std::io::Error,
    },
}
