/// Splits a byte stream into lines, whatever the read boundaries.
#[derive(Debug)]
pub struct LineFramer {
    buffer: Vec<u8>,
    limit: usize,
    /// Discarding the rest of an over-long line.
    skipping: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Frame {
    Line(String),
    /// A line this framer could not deliver, and why.
    Bad(String),
}

impl LineFramer {
    /// `limit` bounds the memory one line can use.
    pub fn new(limit: usize) -> Self {
        Self {
            buffer: Vec::new(),
            limit,
            skipping: false,
        }
    }

    pub fn push(&mut self, mut bytes: &[u8]) -> Vec<Frame> {
        let mut frames = Vec::new();
        while !bytes.is_empty() {
            let newline = bytes.iter().position(|byte| *byte == b'\n');
            let part = &bytes[..newline.unwrap_or(bytes.len())];
            bytes = &bytes[newline.map_or(bytes.len(), |at| at + 1)..];
            if !self.skipping {
                if self.buffer.len() + part.len() > self.limit {
                    self.skipping = true;
                    self.buffer = Vec::new();
                    frames.push(Frame::Bad(format!("line longer than {} bytes", self.limit)));
                } else {
                    self.buffer.extend_from_slice(part);
                }
            }
            if newline.is_some() {
                if self.skipping {
                    self.skipping = false;
                } else {
                    frames.extend(decode(std::mem::take(&mut self.buffer)));
                }
            }
        }
        frames
    }

    /// Call at end of stream. A final line without a newline is truncated, even
    /// if it happens to parse.
    pub fn finish(&mut self) -> Option<Frame> {
        let rest = std::mem::take(&mut self.buffer);
        (!rest.is_empty())
            .then(|| Frame::Bad(format!("stream ended inside a line ({} bytes)", rest.len())))
    }
}

fn decode(mut line: Vec<u8>) -> Option<Frame> {
    if line.last() == Some(&b'\r') {
        line.pop();
    }
    if line.iter().all(u8::is_ascii_whitespace) {
        return None;
    }
    Some(
        String::from_utf8(line)
            .map_or_else(|_| Frame::Bad("line is not UTF-8".into()), Frame::Line),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_split_gives_the_same_lines() {
        let input = "{\"a\":\"é\"}\r\n\n{\"b\":2}\n".as_bytes();
        let whole = LineFramer::new(100).push(input);
        assert_eq!(
            whole,
            [
                Frame::Line("{\"a\":\"é\"}".into()),
                Frame::Line("{\"b\":2}".into())
            ]
        );
        for first in 0..=input.len() {
            for second in first..=input.len() {
                let mut framer = LineFramer::new(100);
                let mut frames = framer.push(&input[..first]);
                frames.extend(framer.push(&input[first..second]));
                frames.extend(framer.push(&input[second..]));
                assert_eq!(frames, whole, "split at {first} and {second}");
                assert_eq!(framer.finish(), None);
            }
        }
    }

    #[test]
    fn a_long_line_is_reported_once_and_the_next_survives() {
        for chunk in 1..12 {
            let mut framer = LineFramer::new(4);
            let frames: Vec<_> = b"123456789\nok\n"
                .chunks(chunk)
                .flat_map(|part| framer.push(part))
                .collect();
            assert_eq!(
                frames,
                [
                    Frame::Bad("line longer than 4 bytes".into()),
                    Frame::Line("ok".into())
                ]
            );
        }
    }

    #[test]
    fn bad_text_and_truncation_are_reported() {
        let mut framer = LineFramer::new(100);
        assert_eq!(
            framer.push(b"\xff\n{\"cut\""),
            [Frame::Bad("line is not UTF-8".into())]
        );
        assert_eq!(
            framer.finish(),
            Some(Frame::Bad("stream ended inside a line (6 bytes)".into()))
        );
    }
}
