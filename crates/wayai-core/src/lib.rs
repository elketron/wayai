//! Shared contract between the wayai compositor and MCP server.
//!
//! Depends on neither smithay nor tokio, so both sides can use it freely.

mod annotation;
mod annotation_store;
mod app;
mod app_id;
mod command;
mod command_sink;
mod cursor;
mod drive_control;
mod drive_session;
mod error;
mod file_name;
mod finger_path;
mod frame_stats;
mod golden_name;
mod input;
mod key_combo;
mod person_input;
mod physical_key;
mod raster;
mod recording_name;
mod region;
mod request;
mod resolution;
mod runtime_resolution;
mod scale;
mod screen_diff;
mod screen_point;
mod screenshot;
mod session_backend;
mod session_id;
mod stored_batch;
mod touch_gesture;
pub mod visual_diff;

pub use annotation::{Annotation, AnnotationBatch};
pub use annotation_store::AnnotationStore;
pub use app::{AppInfo, AppLogs, AppStatus, LaunchSpec};
pub use app_id::AppId;
pub use command::{Command, Reply, ScreenFrame};
pub use command_sink::CommandSink;
pub use drive_control::DriveControl;
pub use drive_session::DriveSession;
pub use error::{
    AnnotationError, CommandError, KeyComboError, NameError, PhysicalKeyError, ResolutionError,
    ScaleError, ScreenshotError, SessionError, TouchError,
};
pub use finger_path::FingerPath;
pub use frame_stats::FrameStats;
pub use golden_name::GoldenName;
pub use input::{InputAction, Modifier, MouseButton};
pub use key_combo::KeyCombo;
pub use person_input::PersonInput;
pub use physical_key::PhysicalKey;
pub use recording_name::RecordingName;
pub use region::Region;
pub use request::{request, request_blocking};
pub use resolution::Resolution;
pub use runtime_resolution::RuntimeResolution;
pub use scale::Scale;
pub use screen_diff::ScreenDiff;
pub use screen_point::ScreenPoint;
pub use screenshot::Screenshot;
pub use session_backend::{CompositorFactory, ManagedCompositor};
pub use session_id::SessionId;
pub use stored_batch::{AgentReply, BatchStatus, StoredBatch};
pub use touch_gesture::TouchGesture;
