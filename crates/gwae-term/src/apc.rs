#[derive(Default)]
pub struct KittyApcExtractor {
    state: ApcState,
    seq: Vec<u8>,
}

#[derive(Default, Clone, Copy, PartialEq, Eq, Debug)]
enum ApcState {
    #[default]
    Ground,
    Esc,
    ApcOpen,
    Graphics,
    GraphicsEsc,
    Skip,
    SkipEsc,
}

impl KittyApcExtractor {
    pub const MAX_SEQ: usize = 64 * 1024;

    pub fn new() -> Self {
        Self::default()
    }

    pub fn extract(&mut self, bytes: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        for &b in bytes {
            match self.state {
                ApcState::Ground => {
                    if b == 0x1b {
                        self.state = ApcState::Esc;
                    }
                }
                ApcState::Esc => {
                    self.state = match b {
                        b'_' => ApcState::ApcOpen,
                        0x1b => ApcState::Esc,
                        _ => ApcState::Ground,
                    };
                }
                ApcState::ApcOpen => match b {
                    b'G' => {
                        self.seq.clear();
                        self.seq.extend_from_slice(b"\x1b_G");
                        self.state = ApcState::Graphics;
                    }
                    0x1b => self.state = ApcState::Esc,
                    _ => self.state = ApcState::Skip,
                },
                ApcState::Graphics => {
                    if b == 0x1b {
                        self.state = ApcState::GraphicsEsc;
                    } else if self.seq.len() >= Self::MAX_SEQ {
                        self.seq.clear();
                        self.state = ApcState::Skip;
                    } else {
                        self.seq.push(b);
                    }
                }
                ApcState::GraphicsEsc => {
                    if b == b'\\' {
                        self.seq.extend_from_slice(b"\x1b\\");
                        if is_graphics_query(&self.seq) {
                            self.seq.clear();
                        } else {
                            out.append(&mut self.seq);
                        }
                        self.state = ApcState::Ground;
                    } else {
                        self.seq.clear();
                        self.state = if b == 0x1b {
                            ApcState::Esc
                        } else if b == b'_' {
                            ApcState::ApcOpen
                        } else {
                            ApcState::Ground
                        };
                    }
                }
                ApcState::Skip => {
                    if b == 0x1b {
                        self.state = ApcState::SkipEsc;
                    }
                }
                ApcState::SkipEsc => {
                    self.state = match b {
                        b'\\' => ApcState::Ground,
                        0x1b => ApcState::SkipEsc,
                        _ => ApcState::Skip,
                    };
                }
            }
        }
        out
    }
}

fn is_graphics_query(seq: &[u8]) -> bool {
    let body = seq.strip_prefix(b"\x1b_G").unwrap_or(seq);
    let controls = match body.iter().position(|&b| b == b';') {
        Some(i) => &body[..i],
        None => body,
    };
    controls
        .split(|&b| b == b',')
        .any(|kv| kv == b"a=q" || kv == b"a=+q")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn apc_extractor_passes_graphics_and_survives_chunking() {
        let mut e = KittyApcExtractor::new();
        let seq = b"\x1b_Gi=42,a=T,U=1,f=32,s=2,v=1;AAAA\x1b\\";
        let out = e.extract(b"hello\x1b_Gi=42,a=T,U=1,f=32,s=2,v=1;AAAA\x1b\\world");
        assert_eq!(out, seq.to_vec());
        for cut in 1..seq.len() {
            let mut e = KittyApcExtractor::new();
            let mut out = e.extract(&seq[..cut]);
            out.extend(e.extract(&seq[cut..]));
            assert_eq!(out, seq.to_vec(), "split at {cut}");
        }
    }

    #[test]
    fn apc_extractor_swallows_non_graphics_and_queries() {
        let mut e = KittyApcExtractor::new();
        assert!(e.extract(b"\x1b_Xsomething\x1b\\").is_empty());
        assert!(e
            .extract(b"\x1b_Ga=q,i=1,f=24,s=1,v=1;AAAA\x1b\\")
            .is_empty());
        let seq = b"\x1b_Gi=7,a=T;AAAA\x1b\\";
        assert_eq!(e.extract(seq), seq.to_vec());
    }

    #[test]
    fn apc_extractor_bounds_runaway_sequences() {
        let mut e = KittyApcExtractor::new();
        let big = vec![b'A'; KittyApcExtractor::MAX_SEQ + 1024];
        assert!(e.extract(b"\x1b_G").is_empty());
        assert!(e.extract(&big).is_empty());
        assert!(e.extract(b"\x1b\\").is_empty());
        let seq = b"\x1b_Gi=7,a=T;AAAA\x1b\\";
        assert_eq!(e.extract(seq), seq.to_vec());
    }
}
