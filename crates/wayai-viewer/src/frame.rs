/// One streamed frame: its sequence number and JPEG bytes. The page sends the sequence
/// number back with annotations, so they are stored with the frame they were drawn on.
#[derive(Debug, Default)]
pub struct Frame {
    pub seq: u64,
    pub jpeg: Vec<u8>,
}

/// Retain just the streamed view, without a second cursor-free pixel buffer.
#[derive(Clone)]
pub struct ViewedFrame {
    pub seq: u64,
    pub app: Option<wayai_core::AppId>,
    pub image: wayai_core::Screenshot,
}
