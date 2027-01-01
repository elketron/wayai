use serde::{Deserialize, Serialize};
use serde_json::Value;

/// `meta.json`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RecordingMeta {
    pub started_unix: u64,
    /// The screen size when recording started, `WIDTHxHEIGHT`.
    pub screen: String,
    /// Apps already running when recording started; a replay starts without them.
    pub apps_at_start: Vec<String>,
    /// Set when the recording is stopped.
    pub duration_ms: Option<u64>,
    /// Detect missing whole lines on replay. Older recordings lack this field.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub event_count: Option<usize>,
}

/// One line of `frames.jsonl`: frame `index` was captured `t_ms` after the start.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct FrameEntry {
    pub index: u32,
    pub t_ms: u64,
}

/// One line of `events.jsonl`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum TimelineEvent {
    /// The agent called an MCP tool.
    ToolCall {
        t_ms: u64,
        duration_ms: u64,
        tool: String,
        args: Value,
        ok: bool,
        /// The tool's text output, shortened.
        result: String,
        /// For screenshots: the cursor-free screenshot a replay compares against, relative
        /// to the recording's directory.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        checkpoint: Option<String>,
    },
    /// The person sent an annotation batch from the viewer.
    Annotation {
        t_ms: u64,
        batch: u32,
        marks: usize,
        comments: Vec<String>,
    },
    /// The person drove the app from the viewer, from `t_ms` on (until their Drive mode
    /// ended). Their input is not recorded, so a replay cannot repeat it.
    PersonDrove { t_ms: u64 },
}

/// A whole recording, as read back.
#[derive(Debug, Clone)]
pub struct Timeline {
    pub meta: RecordingMeta,
    pub frames: Vec<FrameEntry>,
    pub events: Vec<TimelineEvent>,
}

/// What `list` and `stop` report about a recording.
#[derive(Debug, Clone, Serialize)]
pub struct RecordingSummary {
    pub name: String,
    pub started_unix: u64,
    pub duration_ms: Option<u64>,
    pub frames: usize,
    pub events: usize,
}

/// A tool call to log, as the MCP server saw it.
#[derive(Debug, Clone)]
pub struct ToolCallRecord {
    pub tool: String,
    pub args: Value,
    pub ok: bool,
    pub result: String,
    pub called_at: std::time::Instant,
    pub duration: std::time::Duration,
    pub checkpoint: Option<String>,
}

/// Summary of a recording that stopped automatically when it reached its max duration.
#[derive(Debug, Clone)]
pub struct AutoStopped {
    pub summary: RecordingSummary,
    pub limit: std::time::Duration,
}
