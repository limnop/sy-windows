use anyhow::{Result, ensure};
use sha2::{Digest, Sha256};
use sy_proto::{CHUNK_SIZE, ClipMeta, Frame, Representation, StreamDecryptor, StreamEncryptor};

pub const LIMIT: usize = 1024 * 1024;
pub const DEFAULT_USERNAME: &str = "Windows";
type Id = [u8; 16];

pub fn encode(key: &[u8; 32], from: Id, username: &str, text: &str) -> Result<Vec<Frame>> {
    ensure!(!text.is_empty() && text.len() <= LIMIT && !text.contains('\0'));
    let id = sy_proto::random_bytes()?;
    let (mut enc, prefix) = StreamEncryptor::new(key, &id)?;
    let meta = ClipMeta {
        created_unix_ms: std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_millis() as u64,
        source: username.into(),
        digest: hex::encode(Sha256::digest(text.as_bytes())),
        primary_digest: String::new(),
        reps: vec![Representation {
            mime: "text/plain;charset=utf-8".into(),
            len: text.len() as u64,
            file_name: None,
        }],
    };
    let mut frames = vec![
        Frame::ClipStart { id, from, prefix },
        Frame::ClipChunk {
            id,
            last: false,
            data: enc.seal(&meta.encode()?, false)?,
        },
    ];
    let mut chunks = text.as_bytes().chunks(CHUNK_SIZE);
    while let Some(part) = chunks.next() {
        let last = chunks.len() == 0;
        frames.push(Frame::ClipChunk {
            id,
            last,
            data: enc.seal(part, last)?,
        });
    }
    Ok(frames)
}

struct Incoming {
    id: Id,
    dec: StreamDecryptor,
    len: usize,
    bytes: Vec<u8>,
}
#[derive(Default)]
pub struct Receiver(Option<Incoming>);
pub enum Event {
    Reply(Frame),
    Text(String),
    None,
}
impl Receiver {
    pub fn feed(&mut self, key: &[u8; 32], frame: Frame) -> Result<Event> {
        match frame {
            Frame::ClipStart { id, prefix, .. } => {
                // Keep a single in-flight item. A newer copy supersedes an unfinished one.
                self.0 = Some(Incoming {
                    id,
                    dec: StreamDecryptor::new(key, &id, prefix)?,
                    len: 0,
                    bytes: vec![],
                });
            }
            Frame::ClipAbort { id } if self.0.as_ref().is_some_and(|r| r.id == id) => self.0 = None,
            Frame::ClipChunk { id, data, last } => {
                let Some(r) = self.0.as_mut().filter(|r| r.id == id) else {
                    if !last {
                        return Ok(Event::Reply(Frame::ClipDecision { id, receive: false }));
                    }
                    return Ok(Event::None);
                };
                let part = r.dec.open(&data, last)?;
                if r.len == 0 {
                    if last {
                        self.0 = None;
                        return Ok(Event::None);
                    }
                    let meta = ClipMeta::decode(&part)?;
                    let receive = matches!(meta.reps.as_slice(),[rep] if matches!(rep.mime.as_str(),"text/plain;charset=utf-8"|"text/plain") && rep.file_name.is_none() && (1..=LIMIT as u64).contains(&rep.len));
                    if receive {
                        r.len = meta.reps[0].len as usize
                    } else {
                        self.0 = None
                    }
                    return Ok(Event::Reply(Frame::ClipDecision { id, receive }));
                }
                ensure!(!part.is_empty() && r.bytes.len() + part.len() <= r.len);
                r.bytes.extend(part);
                if last {
                    ensure!(r.bytes.len() == r.len && !r.bytes.contains(&0));
                    return Ok(Event::Text(String::from_utf8(
                        self.0.take().unwrap().bytes,
                    )?));
                }
            }
            Frame::Ping => return Ok(Event::Reply(Frame::Pong)),
            _ => {}
        }
        Ok(Event::None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn round_trip() -> Result<()> {
        let text = "中文🙂\n".repeat(20000);
        let mut rx = Receiver::default();
        let mut got = None;
        let frames = encode(&[1; 32], [2; 16], "桌面电脑", &text)?;
        let [Frame::ClipStart { id, prefix, .. }, Frame::ClipChunk { data, .. }, ..] = frames.as_slice() else {
            panic!("missing clip metadata");
        };
        let mut decryptor = StreamDecryptor::new(&[1; 32], id, *prefix)?;
        assert_eq!(ClipMeta::decode(&decryptor.open(data, false)?)?.source, "桌面电脑");
        for f in frames {
            match rx.feed(&[1; 32], Frame::decode(&f.encode()?)?)? {
                Event::Reply(Frame::ClipDecision { receive: true, .. }) | Event::None => (),
                Event::Text(s) => got = Some(s),
                _ => panic!(),
            }
        }
        assert_eq!(got.as_ref(), Some(&text));
        Ok(())
    }
    #[test]
    fn corrupt() -> Result<()> {
        let mut frames = encode(&[1; 32], [2; 16], DEFAULT_USERNAME, "secret")?;
        if let Frame::ClipChunk { data, .. } = &mut frames[2] {
            data[0] ^= 1
        }
        let mut rx = Receiver::default();
        assert!(
            frames
                .into_iter()
                .try_for_each(|f| rx.feed(&[1; 32], f).map(drop))
                .is_err()
        );
        Ok(())
    }
    #[test]
    fn invalid() {
        for s in ["", "a\0b", &"a".repeat(LIMIT + 1)] {
            assert!(encode(&[1; 32], [2; 16], DEFAULT_USERNAME, s).is_err())
        }
    }
}
