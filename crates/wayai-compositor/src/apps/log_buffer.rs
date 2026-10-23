/// The most recent output of one stream, capped in size.
#[derive(Debug, Default)]
pub struct LogBuffer {
    bytes: Vec<u8>,
    truncated: bool,
}

impl LogBuffer {
    /// Bytes kept per stream; older output is dropped first.
    const CAPACITY: usize = 1 << 20;

    pub fn push(&mut self, chunk: &[u8]) {
        self.bytes.extend_from_slice(chunk);
        let excess = self.bytes.len().saturating_sub(Self::CAPACITY);
        if excess > 0 {
            self.bytes.drain(..excess);
            self.truncated = true;
        }
    }

    pub fn truncated(&self) -> bool {
        self.truncated
    }

    /// The last `lines` lines as text (everything kept if `None`). Invalid UTF-8 is replaced.
    pub fn tail(&self, lines: Option<usize>) -> String {
        let text = String::from_utf8_lossy(&self.bytes);
        let Some(lines) = lines else {
            return text.into_owned();
        };
        if lines == 0 {
            return String::new();
        }
        let body = text.strip_suffix('\n').unwrap_or(&text);
        let start = body
            .rmatch_indices('\n')
            .nth(lines - 1)
            .map_or(0, |(index, _)| index + 1);
        text[start..].to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn buffer(text: &str) -> LogBuffer {
        let mut buffer = LogBuffer::default();
        buffer.push(text.as_bytes());
        buffer
    }

    #[test]
    fn tail_keeps_the_last_lines() {
        let buffer = buffer("a\nb\nc\n");
        assert_eq!(buffer.tail(Some(2)), "b\nc\n");
        assert_eq!(buffer.tail(Some(5)), "a\nb\nc\n");
        assert_eq!(buffer.tail(None), "a\nb\nc\n");
        assert_eq!(buffer.tail(Some(0)), "");
    }

    #[test]
    fn tail_counts_an_unfinished_last_line() {
        assert_eq!(buffer("a\nb\nc").tail(Some(1)), "c");
    }

    #[test]
    fn drops_oldest_output_beyond_capacity() {
        let mut buffer = LogBuffer::default();
        buffer.push(&vec![b'x'; LogBuffer::CAPACITY]);
        assert!(!buffer.truncated());
        buffer.push(b"end");
        assert!(buffer.truncated());
        assert!(buffer.tail(None).ends_with("xend"));
        assert_eq!(buffer.tail(None).len(), LogBuffer::CAPACITY);
    }
}
