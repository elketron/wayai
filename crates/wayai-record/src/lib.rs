//! Session recording for wayai.
//!
//! A recording is a directory `<root>/<name>/` holding `meta.json`, the screen as JPEG
//! frames (`frames/NNNNNN.jpg`, indexed with times in `frames.jsonl`), a timeline of what
//! happened (`events.jsonl`: agent tool calls and the person's annotations), and
//! cursor-free screenshots taken whenever the agent took one (`checkpoints/`), which a
//! replay compares against. The viewer plays recordings back; the MCP server writes them
//! and replays them.

mod encode;
mod error;
mod pending_call;
mod reader;
mod recorder;
mod session;
#[cfg(test)]
mod still_screen;
mod timeline;

pub use encode::jpeg;
pub use error::RecordError;
pub use pending_call::PendingCall;
pub use reader::{checkpoint, frame, list, load, load_for_replay, metadata};
pub use recorder::Recorder;
pub use timeline::{
    AutoStopped, FrameEntry, RecordingMeta, RecordingSummary, Timeline, TimelineEvent,
    ToolCallRecord,
};
