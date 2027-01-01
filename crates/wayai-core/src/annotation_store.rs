use std::collections::VecDeque;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::SystemTime;

use crate::{
    AgentReply, Annotation, AnnotationBatch, AnnotationError, AppId, BatchStatus, Screenshot,
    StoredBatch,
};

/// Annotation batches sent from the viewer, shared by the viewer (which adds them) and the
/// MCP server (which hands them to the agent). Keeps a bounded history; each batch is unread
/// until the agent reads it, and the agent can reply to it and resolve it, which the person
/// sees in the viewer.
#[derive(Debug, Default)]
pub struct AnnotationStore {
    batches: Mutex<VecDeque<StoredBatch>>,
}

impl AnnotationStore {
    /// Batches kept; the oldest are dropped first.
    pub const HISTORY: usize = 50;
    const MAX_FRAME_BYTES: usize = 160 * 1024 * 1024;

    /// Adds a batch and returns its id. Ids start at 1 and are never reused.
    pub fn submit(
        &self,
        app: Option<AppId>,
        annotations: Vec<Annotation>,
        frame: Screenshot,
    ) -> u32 {
        let mut batches = self.lock();
        let id = batches.back().map_or(1, |last| last.batch.id + 1);
        let batch = AnnotationBatch {
            id,
            sent_at: SystemTime::now(),
            app,
            annotations,
            frame,
        };
        batches.push_back(StoredBatch {
            batch,
            read: false,
            resolved: false,
            replies: Vec::new(),
        });
        let mut bytes = batches
            .iter()
            .map(|b| b.batch.frame.rgba().len())
            .sum::<usize>();
        while batches.len() > 1 && (batches.len() > Self::HISTORY || bytes > Self::MAX_FRAME_BYTES)
        {
            if let Some(old) = batches.pop_front() {
                bytes -= old.batch.frame.rgba().len();
            }
        }
        id
    }

    /// Ids of the batches the agent has not read yet, oldest first.
    pub fn unread_ids(&self) -> Vec<u32> {
        self.lock()
            .iter()
            .filter(|stored| !stored.read)
            .map(|stored| stored.batch.id)
            .collect()
    }

    /// The unread batches, oldest first, marking them read.
    pub fn take_unread(&self) -> Vec<StoredBatch> {
        self.lock()
            .iter_mut()
            .filter(|stored| !stored.read)
            .map(|stored| {
                stored.read = true;
                stored.clone()
            })
            .collect()
    }

    /// The last `count` batches, read or not, oldest first. Does not mark them read.
    pub fn recent(&self, count: usize) -> Vec<StoredBatch> {
        let batches = self.lock();
        let skip = batches.len().saturating_sub(count);
        batches.iter().skip(skip).cloned().collect()
    }

    /// Every batch in the history without its frame, oldest first.
    pub fn statuses(&self) -> Vec<BatchStatus> {
        self.lock().iter().map(status).collect()
    }

    /// Records the agent's answer to batch `id`: a message for the person, marking it
    /// resolved, or both. Replying also marks it read.
    ///
    /// # Errors
    /// The batch is not in the history, or there is nothing to record (no message and no
    /// resolve, or a blank message).
    pub fn reply(
        &self,
        id: u32,
        message: Option<String>,
        resolve: bool,
    ) -> Result<(), AnnotationError> {
        let message = message.map(|text| text.trim().to_owned());
        if message.as_ref().is_some_and(String::is_empty) {
            return Err(AnnotationError::EmptyMessage);
        }
        if message.is_none() && !resolve {
            return Err(AnnotationError::NothingToDo);
        }
        let mut batches = self.lock();
        let stored = batches
            .iter_mut()
            .find(|stored| stored.batch.id == id)
            .ok_or(AnnotationError::UnknownBatch(id))?;
        stored.read = true;
        stored.resolved |= resolve;
        if let Some(text) = message {
            stored.replies.push(AgentReply {
                text,
                sent_at: SystemTime::now(),
            });
        }
        Ok(())
    }

    /// Only overlay marks made in this app and coordinate system.
    pub fn unread_markup(&self, app: Option<AppId>, size: crate::Resolution) -> Vec<Annotation> {
        self.lock()
            .iter()
            .filter(|stored| {
                !stored.read && stored.batch.app == app && stored.batch.frame.resolution() == size
            })
            .flat_map(|stored| stored.batch.annotations.iter().cloned())
            .collect()
    }

    fn lock(&self) -> MutexGuard<'_, VecDeque<StoredBatch>> {
        // A panic while holding the lock leaves the history intact; keep using it.
        self.batches.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

fn status(stored: &StoredBatch) -> BatchStatus {
    let comments = stored
        .batch
        .annotations
        .iter()
        .filter_map(|annotation| match annotation {
            Annotation::Comment { text, .. }
            | Annotation::Box {
                text: Some(text), ..
            } => Some(text.clone()),
            _ => None,
        })
        .collect();
    BatchStatus {
        id: stored.batch.id,
        sent_at: stored.batch.sent_at,
        app: stored.batch.app,
        marks: stored.batch.annotations.len(),
        comments,
        read: stored.read,
        resolved: stored.resolved,
        replies: stored.replies.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Resolution, ScreenPoint};

    fn frame() -> Screenshot {
        Screenshot::new(Resolution::new(1, 1).unwrap(), vec![0; 4]).unwrap()
    }

    fn comment(text: &str) -> Vec<Annotation> {
        vec![Annotation::Comment {
            at: ScreenPoint::new(0, 0),
            text: text.to_owned(),
        }]
    }

    #[test]
    fn batches_are_unread_until_taken() {
        let store = AnnotationStore::default();
        let first = store.submit(None, comment("a"), frame());
        let second = store.submit(None, comment("b"), frame());

        assert_eq!(store.unread_ids(), [first, second]);
        assert_eq!(store.unread_markup(None, frame().resolution()).len(), 2);
        assert!(
            store
                .unread_markup(None, Resolution::new(1, 2).unwrap())
                .is_empty()
        );
        assert!(
            store
                .unread_markup(Some(AppId::new(1)), frame().resolution())
                .is_empty()
        );
        let taken: Vec<u32> = store.take_unread().iter().map(|b| b.batch.id).collect();
        assert_eq!(taken, [first, second]);
        assert!(store.unread_ids().is_empty());
        assert!(store.unread_markup(None, frame().resolution()).is_empty());
        assert_eq!(store.recent(1)[0].batch.id, second);
    }

    #[test]
    fn history_is_bounded() {
        let store = AnnotationStore::default();
        for _ in 0..=AnnotationStore::HISTORY {
            store.submit(None, comment("x"), frame());
        }
        let ids: Vec<u32> = store
            .recent(usize::MAX)
            .iter()
            .map(|b| b.batch.id)
            .collect();
        assert_eq!(ids.len(), AnnotationStore::HISTORY);
        assert_eq!(ids[0], 2, "the oldest batch is dropped");
    }

    #[test]
    fn replies_and_resolving_show_in_the_status() {
        let store = AnnotationStore::default();
        let id = store.submit(None, comment("fix this"), frame());

        store.reply(id, Some(" On it. ".to_owned()), false).unwrap();
        store.reply(id, None, true).unwrap();

        let status = &store.statuses()[0];
        assert_eq!(status.comments, ["fix this"]);
        assert!(status.read && status.resolved);
        let replies: Vec<&str> = status.replies.iter().map(|r| r.text.as_str()).collect();
        assert_eq!(replies, ["On it."]);
        assert!(store.unread_ids().is_empty(), "replying marks it read");
    }

    #[test]
    fn replies_need_a_known_batch_and_something_to_say() {
        let store = AnnotationStore::default();
        let id = store.submit(None, comment("x"), frame());

        assert_eq!(
            store.reply(id + 1, None, true),
            Err(AnnotationError::UnknownBatch(id + 1))
        );
        assert_eq!(
            store.reply(id, None, false),
            Err(AnnotationError::NothingToDo)
        );
        assert_eq!(
            store.reply(id, Some("  ".to_owned()), false),
            Err(AnnotationError::EmptyMessage)
        );
    }
}
