use std::time::Instant;

/// Mutable bookkeeping for a [`crate::Session`].
#[derive(Debug)]
pub(crate) struct SessionMeta {
    pub client: Option<String>,
    pub clients: usize,
    pub last_activity: Instant,
    pub closed: bool,
}
