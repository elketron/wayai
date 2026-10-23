//! What `GET /view/annotations` returns: the batches the person sent, with the agent's
//! replies and whether it has read and resolved them.

use std::time::SystemTime;

use serde::Serialize;
use wayai_core::BatchStatus;

#[derive(Debug, Serialize)]
pub struct BatchStatusView {
    pub id: u32,
    pub seconds_ago: u64,
    pub marks: usize,
    pub comments: Vec<String>,
    pub read: bool,
    pub resolved: bool,
    pub replies: Vec<ReplyView>,
}

#[derive(Debug, Serialize)]
pub struct ReplyView {
    pub text: String,
    pub seconds_ago: u64,
}

pub fn view(status: BatchStatus) -> BatchStatusView {
    BatchStatusView {
        id: status.id,
        seconds_ago: seconds_since(status.sent_at),
        marks: status.marks,
        comments: status.comments,
        read: status.read,
        resolved: status.resolved,
        replies: status
            .replies
            .into_iter()
            .map(|reply| ReplyView {
                seconds_ago: seconds_since(reply.sent_at),
                text: reply.text,
            })
            .collect(),
    }
}

fn seconds_since(time: SystemTime) -> u64 {
    SystemTime::now()
        .duration_since(time)
        .map_or(0, |age| age.as_secs())
}
