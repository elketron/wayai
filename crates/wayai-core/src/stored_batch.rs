use crate::AnnotationBatch;

/// A batch in the store, and whether the agent has read it.
#[derive(Debug, Clone)]
pub struct StoredBatch {
    pub batch: AnnotationBatch,
    pub read: bool,
}
