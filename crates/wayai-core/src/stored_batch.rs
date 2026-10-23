use std::time::SystemTime;

use crate::{AnnotationBatch, AppId};

/// A batch in the store, with what the agent did about it.
#[derive(Debug, Clone)]
pub struct StoredBatch {
    pub batch: AnnotationBatch,
    pub read: bool,
    /// The agent marked it done.
    pub resolved: bool,
    /// What the agent answered, oldest first.
    pub replies: Vec<AgentReply>,
}

/// A message from the agent about a batch, shown to the person in the viewer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentReply {
    pub text: String,
    pub sent_at: SystemTime,
}

/// A batch without its frame, for listing many cheaply (the viewer polls these).
#[derive(Debug, Clone)]
pub struct BatchStatus {
    pub id: u32,
    pub sent_at: SystemTime,
    pub app: Option<AppId>,
    pub marks: usize,
    /// The text of the batch's comments, in order.
    pub comments: Vec<String>,
    pub read: bool,
    pub resolved: bool,
    pub replies: Vec<AgentReply>,
}
