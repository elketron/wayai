use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

use wayai_core::SessionId;
use wayai_sessions::{Session, SessionRegistry};

use crate::frame_feed::FrameFeed;
use crate::session_media::SessionMedia;
use crate::viewer_state::ViewerState;

/// Shared state for the multi-session viewer routes.
#[derive(Clone)]
pub(crate) struct SessionsViewerState {
    registry: Arc<SessionRegistry>,
    ocr_lang: String,
    media: Arc<Mutex<HashMap<SessionId, SessionMedia>>>,
}

impl SessionsViewerState {
    pub(crate) fn new(registry: Arc<SessionRegistry>, ocr_lang: &str) -> Self {
        Self {
            registry,
            ocr_lang: ocr_lang.to_owned(),
            media: Arc::default(),
        }
    }

    pub(crate) fn registry(&self) -> &Arc<SessionRegistry> {
        &self.registry
    }

    /// Resolves `raw_id` to an active session's [`ViewerState`], lazily starting its
    /// [`FrameFeed`] once and reusing it across all viewers watching that session.
    pub(crate) fn viewer_state(&self, raw_id: &str) -> Option<ViewerState> {
        let id = SessionId::new(raw_id).ok()?;
        let session = self.registry.get(&id)?;
        let media = self.media_for(&id, &session);
        Some(ViewerState {
            feed: media.feed,
            store: session.annotations(),
            sink: session.sink(),
            drive: session.drive(),
            recorder: session.recorder().clone(),
            ocr_lang: self.ocr_lang.clone(),
            text_boxes: media.text_boxes,
        })
    }

    fn media_for(&self, id: &SessionId, session: &Arc<Session>) -> SessionMedia {
        let mut cache = self.media.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(existing) = cache.get(id)
            && Arc::ptr_eq(&existing.session, session)
        {
            return existing.clone();
        }
        let lifetime = Arc::clone(session);
        // Bare viewers never poll the switcher. Evict on stream shutdown, even
        // if no other HTTP request arrives, leaving any replacement session alone.
        let media_cache = Arc::downgrade(&self.media);
        let owner = Arc::clone(session);
        let evict = move || {
            let Some(media) = media_cache.upgrade() else {
                return;
            };
            let mut cache = media.lock().unwrap_or_else(PoisonError::into_inner);
            if cache
                .get(owner.id())
                .is_some_and(|entry| Arc::ptr_eq(&entry.session, &owner))
            {
                cache.remove(owner.id());
            }
        };
        let media = SessionMedia {
            session: Arc::clone(session),
            feed: FrameFeed::start_until(
                session.sink(),
                session.drive(),
                async move { lifetime.closed().await },
                evict,
            ),
            text_boxes: Arc::default(),
        };
        cache.insert(id.clone(), media.clone());
        media
    }
}
