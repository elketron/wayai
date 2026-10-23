use crate::Region;

/// How a screenshot differs from a golden one of the same size; see
/// [`crate::visual_diff::compare`].
#[derive(Debug, Clone)]
pub struct ScreenDiff {
    /// Pixels outside the differences tolerance.
    pub differing: usize,
    /// Pixels compared, i.e. not ignored.
    pub compared: usize,
    /// The smallest region holding every differing pixel.
    pub bounds: Option<Region>,
    /// Per pixel, row by row: whether it differs.
    pub mask: Vec<bool>,
}
