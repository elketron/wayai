//! Annotations as the viewer page sends them, and their conversion to `wayai-core` types.

use serde::Deserialize;
use wayai_core::{Annotation, Region, Resolution, ScreenPoint};

/// The body of `POST /view/annotations`.
#[derive(Debug, Deserialize)]
pub struct BatchInput {
    /// Sequence number of the frame the annotations were drawn on.
    pub frame: u64,
    pub annotations: Vec<AnnotationInput>,
}

/// One annotation, in output pixels of that frame.
#[derive(Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum AnnotationInput {
    Pen {
        points: Vec<[u32; 2]>,
    },
    Arrow {
        from: [u32; 2],
        to: [u32; 2],
    },
    Box {
        text: Option<String>,
        x: u32,
        y: u32,
        width: u32,
        height: u32,
    },
    Highlight {
        x: u32,
        y: u32,
        width: u32,
        height: u32,
    },
    Comment {
        x: u32,
        y: u32,
        text: String,
    },
}

/// Converts and checks the page's annotations against the frame they were drawn on.
pub fn convert(inputs: Vec<AnnotationInput>, frame: Resolution) -> Result<Vec<Annotation>, String> {
    if inputs.is_empty() {
        return Err("a batch needs at least one annotation".to_owned());
    }
    inputs
        .into_iter()
        .map(|input| convert_one(input, frame))
        .collect()
}

fn convert_one(input: AnnotationInput, frame: Resolution) -> Result<Annotation, String> {
    let annotation = match input {
        AnnotationInput::Pen { points } => {
            let points: Vec<ScreenPoint> = points.into_iter().map(screen_point).collect();
            if points.is_empty() {
                return Err("a pen stroke needs at least one point".to_owned());
            }
            Annotation::Pen { points }
        }
        AnnotationInput::Arrow { from, to } => Annotation::Arrow {
            from: screen_point(from),
            to: screen_point(to),
        },
        AnnotationInput::Box {
            text,
            x,
            y,
            width,
            height,
        } => Annotation::Box {
            text: text.filter(|note| !note.trim().is_empty()),
            region: region(x, y, width, height)?,
        },
        AnnotationInput::Highlight {
            x,
            y,
            width,
            height,
        } => Annotation::Highlight {
            region: region(x, y, width, height)?,
        },
        AnnotationInput::Comment { x, y, text } => Annotation::Comment {
            at: ScreenPoint::new(x, y),
            text,
        },
    };
    if !fits(&annotation, frame) {
        return Err(format!("an annotation lies outside the {frame} frame"));
    }
    Ok(annotation)
}

fn screen_point([x, y]: [u32; 2]) -> ScreenPoint {
    ScreenPoint::new(x, y)
}

fn region(x: u32, y: u32, width: u32, height: u32) -> Result<Region, String> {
    let size = Resolution::new(width, height).map_err(|err| err.to_string())?;
    Ok(Region::new(ScreenPoint::new(x, y), size))
}

fn fits(annotation: &Annotation, frame: Resolution) -> bool {
    match annotation {
        Annotation::Pen { points } => points.iter().all(|p| p.is_within(frame)),
        Annotation::Arrow { from, to } => from.is_within(frame) && to.is_within(frame),
        Annotation::Box { region, .. } | Annotation::Highlight { region } => region.fits_in(frame),
        Annotation::Comment { at, .. } => at.is_within(frame),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame() -> Resolution {
        Resolution::new(100, 50).unwrap()
    }

    #[test]
    fn parses_every_kind() {
        let body = r#"{"frame": 3, "annotations": [
            {"kind": "pen", "points": [[1, 2], [3, 4]]},
            {"kind": "arrow", "from": [0, 0], "to": [10, 10]},
            {"kind": "box", "x": 1, "y": 1, "width": 5, "height": 5},
            {"kind": "highlight", "x": 0, "y": 0, "width": 100, "height": 50},
            {"kind": "comment", "x": 9, "y": 9, "text": "this button"}
        ]}"#;
        let batch: BatchInput = serde_json::from_str(body).unwrap();
        assert_eq!(batch.frame, 3);
        assert_eq!(convert(batch.annotations, frame()).unwrap().len(), 5);
    }

    #[test]
    fn rejects_marks_off_the_frame_and_empty_batches() {
        let off = vec![AnnotationInput::Comment {
            x: 100,
            y: 0,
            text: String::new(),
        }];
        assert!(convert(off, frame()).is_err());
        assert!(convert(Vec::new(), frame()).is_err());
    }
}
