use std::collections::VecDeque;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::SystemTime;

use crate::stored_batch::StoredBatch;
use crate::{Annotation, AnnotationBatch, AppId, Screenshot};

/// Annotation batches sent from the viewer, shared by the viewer (which adds them) and the
/// MCP server (which hands them to the agent). Keeps a bounded history; each batch is unread
/// until the agent reads it.
#[derive(Debug, Default)]
pub struct AnnotationStore {
    batches: Mutex<VecDeque<StoredBatch>>,
}

impl AnnotationStore {
    /// Batches kept; the oldest are dropped first.
    pub const HISTORY: usize = 50;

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
        batches.push_back(StoredBatch { batch, read: false });
        if batches.len() > Self::HISTORY {
            batches.pop_front();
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
    pub fn take_unread(&self) -> Vec<AnnotationBatch> {
        self.lock()
            .iter_mut()
            .filter(|stored| !stored.read)
            .map(|stored| {
                stored.read = true;
                stored.batch.clone()
            })
            .collect()
    }

    /// The last `count` batches, read or not, oldest first. Does not mark them read.
    pub fn recent(&self, count: usize) -> Vec<AnnotationBatch> {
        let batches = self.lock();
        let skip = batches.len().saturating_sub(count);
        batches
            .iter()
            .skip(skip)
            .map(|stored| stored.batch.clone())
            .collect()
    }

    /// Every annotation in the unread batches, to draw over live screenshots.
    pub fn unread_markup(&self) -> Vec<Annotation> {
        self.lock()
            .iter()
            .filter(|stored| !stored.read)
            .flat_map(|stored| stored.batch.annotations.iter().cloned())
            .collect()
    }

    fn lock(&self) -> MutexGuard<'_, VecDeque<StoredBatch>> {
        // A panic while holding the lock leaves the history intact; keep using it.
        self.batches.lock().unwrap_or_else(PoisonError::into_inner)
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
        assert_eq!(store.unread_markup().len(), 2);
        let taken: Vec<u32> = store.take_unread().iter().map(|b| b.id).collect();
        assert_eq!(taken, [first, second]);
        assert!(store.unread_ids().is_empty());
        assert!(store.unread_markup().is_empty());
        assert_eq!(store.recent(1)[0].id, second);
    }

    #[test]
    fn history_is_bounded() {
        let store = AnnotationStore::default();
        for _ in 0..=AnnotationStore::HISTORY {
            store.submit(None, comment("x"), frame());
        }
        let ids: Vec<u32> = store.recent(usize::MAX).iter().map(|b| b.id).collect();
        assert_eq!(ids.len(), AnnotationStore::HISTORY);
        assert_eq!(ids[0], 2, "the oldest batch is dropped");
    }
}
