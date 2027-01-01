use std::path::PathBuf;

use thiserror::Error;
use wayai_core::RecordingName;

/// Why recording or reading a recording failed. Written for the agent.
#[derive(Debug, Error)]
pub enum RecordError {
    #[error("already recording {0:?}; stop_recording first")]
    AlreadyRecording(RecordingName),
    #[error("not recording; start_recording first")]
    NotRecording,
    #[error(
        "recording {0} is unfinished; stop it in the recording session or choose a completed recording"
    )]
    Unfinished(RecordingName),
    #[error("a recording named {name:?} already exists in {}; pick another name", dir.display())]
    Exists { name: RecordingName, dir: PathBuf },
    #[error("no recording named {name:?} in {}; list_recordings shows them", dir.display())]
    NotFound { name: RecordingName, dir: PathBuf },
    #[error("could not access {}: {source}", path.display())]
    Io {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("recording {name:?} is damaged: {reason}")]
    Corrupt { name: RecordingName, reason: String },
}
