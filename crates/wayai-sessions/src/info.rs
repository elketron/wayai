use serde::Serialize;

/// Snapshot of an active session's state, for the viewer and diagnostics.
#[derive(Debug, Clone, Serialize)]
pub struct SessionInfo {
    pub id: String,
    pub named: bool,
    pub client: Option<String>,
    pub clients: usize,
    pub unread_annotations: usize,
    pub recording: Option<String>,
    pub created_secs_ago: u64,
    pub idle_secs: u64,
}
