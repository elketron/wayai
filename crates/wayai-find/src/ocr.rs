//! Text recognition with the `tesseract` command, for apps without an accessibility tree.
//! Words are grouped into runs: words on one line with no wide gap between them, which is
//! how labels and buttons look.

use std::process::Stdio;

use tokio::io::AsyncWriteExt;
use tokio::process::Command;
use wayai_core::{Region, Resolution, ScreenPoint, Screenshot};

use crate::FindError;

/// Words recognized with less confidence than this (0 to 100) are dropped.
const MIN_CONFIDENCE: f64 = 40.0;
/// A gap wider than this many line heights starts a new run.
const MAX_GAP: f64 = 1.2;

/// A recognized word and where it is in the image.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Word {
    pub text: String,
    pub region: Region,
}

/// Recognizes the text on a screenshot; see [`read`].
///
/// # Errors
/// As [`read`], or the screenshot cannot be encoded.
pub async fn read_screenshot(shot: &Screenshot, lang: &str) -> Result<Vec<Vec<Word>>, FindError> {
    let png = png_of(shot).map_err(|err| FindError::Ocr(err.to_string()))?;
    read(&png, lang).await
}

/// The screenshot as an RGB PNG, which is what tesseract reads best.
fn png_of(shot: &Screenshot) -> Result<Vec<u8>, png::EncodingError> {
    let rgb: Vec<u8> = shot
        .rgba()
        .chunks_exact(4)
        .flat_map(|pixel| &pixel[..3])
        .copied()
        .collect();
    let size = shot.resolution();
    let mut bytes = Vec::new();
    let mut encoder = png::Encoder::new(&mut bytes, size.width(), size.height());
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header()?;
    writer.write_image_data(&rgb)?;
    writer.finish()?;
    Ok(bytes)
}

/// Recognizes the text in a PNG and returns it as runs of words, each left to right.
///
/// # Errors
/// `tesseract` or its `lang` data is missing, or recognition fails.
pub async fn read(png: &[u8], lang: &str) -> Result<Vec<Vec<Word>>, FindError> {
    // Sparse text (page segmentation mode 11): UI text is scattered, not paragraphs.
    let mut child = Command::new("tesseract")
        .args(["stdin", "stdout", "-l", lang, "--psm", "11", "tsv"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|err| match err.kind() {
            std::io::ErrorKind::NotFound => FindError::OcrMissing,
            _ => FindError::Ocr(err.to_string()),
        })?;
    let mut stdin = child
        .stdin
        .take()
        .ok_or_else(|| FindError::Ocr("tesseract has no stdin".to_owned()))?;
    stdin
        .write_all(png)
        .await
        .map_err(|err| FindError::Ocr(err.to_string()))?;
    drop(stdin);
    let output = child
        .wait_with_output()
        .await
        .map_err(|err| FindError::Ocr(err.to_string()))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        if stderr.contains("Failed loading language") || stderr.contains("Error opening data") {
            return Err(FindError::OcrLanguageMissing {
                lang: lang.to_owned(),
            });
        }
        return Err(FindError::Ocr(stderr.trim().to_owned()));
    }
    Ok(runs(parse_tsv(&String::from_utf8_lossy(&output.stdout))))
}

/// The words in tesseract's TSV output (level 5 rows), confident ones only.
fn parse_tsv(tsv: &str) -> Vec<Word> {
    tsv.lines().skip(1).filter_map(parse_word).collect()
}

fn parse_word(line: &str) -> Option<Word> {
    let fields: Vec<&str> = line.split('\t').collect();
    if fields.len() < 12 || fields[0] != "5" {
        return None;
    }
    let confidence: f64 = fields[10].parse().ok()?;
    let text = fields[11].trim();
    if confidence < MIN_CONFIDENCE || text.is_empty() {
        return None;
    }
    let number = |index: usize| fields[index].parse::<u32>().ok();
    let size = Resolution::new(number(8)?, number(9)?).ok()?;
    Some(Word {
        text: text.to_owned(),
        region: Region::new(ScreenPoint::new(number(6)?, number(7)?), size),
    })
}

/// Groups words into runs: same line (vertical centers close) and no wide gap.
fn runs(mut words: Vec<Word>) -> Vec<Vec<Word>> {
    words.sort_by_key(|word| (center_y(word), word.region.origin().x()));
    let mut lines: Vec<Vec<Word>> = Vec::new();
    for word in words {
        match lines.last_mut() {
            Some(line) if same_line(&line[0], &word) => line.push(word),
            _ => lines.push(vec![word]),
        }
    }
    lines.into_iter().flat_map(split_at_gaps).collect()
}

fn split_at_gaps(mut line: Vec<Word>) -> Vec<Vec<Word>> {
    line.sort_by_key(|word| word.region.origin().x());
    let mut runs: Vec<Vec<Word>> = Vec::new();
    for word in line {
        match runs.last_mut() {
            Some(run) if !wide_gap(run.last().expect("runs are never empty"), &word) => {
                run.push(word);
            }
            _ => runs.push(vec![word]),
        }
    }
    runs
}

fn center_y(word: &Word) -> u32 {
    word.region.origin().y() + word.region.size().height() / 2
}

fn same_line(first: &Word, word: &Word) -> bool {
    let tolerance = first
        .region
        .size()
        .height()
        .min(word.region.size().height())
        / 2;
    center_y(first).abs_diff(center_y(word)) <= tolerance
}

fn wide_gap(left: &Word, right: &Word) -> bool {
    let end = left.region.origin().x() + left.region.size().width();
    let gap = f64::from(right.region.origin().x().saturating_sub(end));
    gap > f64::from(
        left.region
            .size()
            .height()
            .max(right.region.size().height()),
    ) * MAX_GAP
}

#[cfg(test)]
mod tests {
    use super::*;

    const TSV: &str = "level\tpage_num\tblock_num\tpar_num\tline_num\tword_num\tleft\ttop\twidth\theight\tconf\ttext
5\t1\t1\t1\t1\t1\t10\t10\t40\t12\t95.1\tOpen
5\t1\t1\t1\t1\t2\t54\t11\t30\t12\t92.0\tFile
5\t1\t2\t1\t1\t1\t300\t10\t40\t12\t90.0\tHelp
5\t1\t3\t1\t1\t1\t10\t60\t40\t12\t12.0\tnoise
4\t1\t1\t1\t1\t0\t10\t10\t74\t13\t-1\t
";

    #[test]
    fn words_group_into_runs_per_label() {
        let runs = runs(parse_tsv(TSV));

        let texts: Vec<Vec<&str>> = runs
            .iter()
            .map(|run| run.iter().map(|word| word.text.as_str()).collect())
            .collect();
        assert_eq!(
            texts,
            [vec!["Open", "File"], vec!["Help"]],
            "unsure words are dropped"
        );
    }
}
