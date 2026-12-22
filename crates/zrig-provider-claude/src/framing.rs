//! Turns arbitrary pipe reads into whole lines, each delivered once.

/// Longest line accepted by [`LineFramer::default`].
pub const MAX_LINE_BYTES: usize = 32 * 1024 * 1024;

#[derive(Debug, PartialEq, Eq)]
pub enum Frame {
    /// One complete line, without its terminator.
    Line(Vec<u8>),
    /// A line longer than the limit. Its content is discarded.
    Oversized { limit: usize },
}

/// Splits on `\n` at the byte level, so a read may end anywhere, including
/// inside a UTF-8 sequence.
#[derive(Debug)]
pub struct LineFramer {
    buf: Vec<u8>,
    limit: usize,
    /// Set while skipping the rest of an oversized line.
    discarding: bool,
}

impl Default for LineFramer {
    fn default() -> Self {
        Self::with_limit(MAX_LINE_BYTES)
    }
}

impl LineFramer {
    pub fn with_limit(limit: usize) -> Self {
        Self {
            buf: Vec::new(),
            limit,
            discarding: false,
        }
    }

    pub fn push(&mut self, chunk: &[u8]) -> Vec<Frame> {
        let mut frames = Vec::new();
        let mut rest = chunk;
        while let Some(end) = rest.iter().position(|&b| b == b'\n') {
            self.take(&rest[..end], &mut frames);
            rest = &rest[end + 1..];
            if std::mem::take(&mut self.discarding) {
                continue;
            }
            let mut line = std::mem::take(&mut self.buf);
            if line.last() == Some(&b'\r') {
                line.pop();
            }
            if !line.is_empty() {
                frames.push(Frame::Line(line));
            }
        }
        self.take(rest, &mut frames);
        frames
    }

    /// Call at end of stream. Returns how many bytes of an unterminated line
    /// were left over. They are never delivered as an event.
    pub fn finish(&mut self) -> Option<usize> {
        self.discarding = false;
        let left = std::mem::take(&mut self.buf).len();
        (left > 0).then_some(left)
    }

    fn take(&mut self, bytes: &[u8], frames: &mut Vec<Frame>) {
        if self.discarding {
            return;
        }
        if self.buf.len() + bytes.len() > self.limit {
            self.buf = Vec::new();
            self.discarding = true;
            frames.push(Frame::Oversized { limit: self.limit });
        } else {
            self.buf.extend_from_slice(bytes);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(frames: Vec<Frame>) -> Vec<String> {
        frames
            .into_iter()
            .map(|f| match f {
                Frame::Line(l) => String::from_utf8(l).unwrap(),
                Frame::Oversized { .. } => "<oversized>".into(),
            })
            .collect()
    }

    #[test]
    fn rig_prv_003_every_split_point_delivers_each_line_once() {
        let input = "{\"a\":\"h\u{e9}\u{1F600}\"}\r\n\n{\"b\":\"x\\ny\"}\n".as_bytes();
        let expected = vec![
            "{\"a\":\"h\u{e9}\u{1F600}\"}".to_string(),
            "{\"b\":\"x\\ny\"}".to_string(),
        ];
        for first in 0..=input.len() {
            for second in first..=input.len() {
                let mut framer = LineFramer::default();
                let mut got = lines(framer.push(&input[..first]));
                got.extend(lines(framer.push(&input[first..second])));
                got.extend(lines(framer.push(&input[second..])));
                assert_eq!(got, expected, "split at {first},{second}");
                assert_eq!(framer.finish(), None);
            }
        }
    }

    #[test]
    fn rig_prv_003_unterminated_tail_is_reported_not_delivered() {
        let mut framer = LineFramer::default();
        assert_eq!(lines(framer.push(b"{}\n{\"cut")), vec!["{}"]);
        assert_eq!(framer.finish(), Some(5));
    }

    #[test]
    fn rig_prv_003_oversized_line_is_reported_once_and_the_next_survives() {
        let mut framer = LineFramer::with_limit(4);
        let mut got = lines(framer.push(b"abc"));
        got.extend(lines(framer.push(b"defgh")));
        got.extend(lines(framer.push(b"ijk\nok\n")));
        assert_eq!(got, vec!["<oversized>", "ok"]);
    }
}
