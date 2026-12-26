//! What two servers say to each other during a move is signed and sealed with keys made from the
//! pairing code, so it stays private and whole even when the old server has no HTTPS.

use chacha20poly1305::aead::{Aead, KeyInit as _};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use data_encoding::BASE32_NOPAD;
use hmac::{Hmac, KeyInit as _, Mac};
use sha2::Sha256;

const PREFIX: &str = "uppymove-";
const CODE_BYTES: usize = 32;
/// How much of a stream is sealed at a time. Each piece is authenticated on its own, so a reader
/// never acts on bytes it has not verified.
pub const CHUNK: usize = 64 * 1024;
const NONCE_PREFIX: usize = 19;
const FRAME_HEADER: usize = 5;
const TAG: usize = 16;

#[derive(Debug, thiserror::Error, PartialEq)]
pub enum ChannelError {
    #[error("The data was changed on the way, or it was sealed with another pairing code.")]
    Tampered,
    #[error("The data ends before its last part arrived.")]
    Truncated,
}

/// A fresh pairing code: 256 random bits, written so it survives being copied from a page to a terminal.
pub fn new_code() -> String {
    let mut bytes = [0_u8; CODE_BYTES];
    getrandom::fill(&mut bytes).expect("the operating system couldn't provide random bytes");

    format!("{PREFIX}{}", BASE32_NOPAD.encode(&bytes).to_lowercase())
}

/// The two keys a pairing code stands for. The code itself is never sent.
#[derive(Clone)]
pub struct Keys {
    signing: [u8; 32],
    sealing: [u8; 32],
}

impl Keys {
    /// `None` when `code` is not a pairing code at all, such as one that lost a character in copying.
    pub fn from_code(code: &str) -> Option<Self> {
        let encoded = code.trim().strip_prefix(PREFIX)?.to_uppercase();
        let secret = BASE32_NOPAD.decode(encoded.as_bytes()).ok()?;

        if secret.len() != CODE_BYTES {
            return None;
        }

        Some(Self {
            signing: derive(&secret, b"uppybase move v1: sign requests"),
            sealing: derive(&secret, b"uppybase move v1: seal answers"),
        })
    }

    /// The signature that proves a request comes from a server that knows the code. `moment` and
    /// `nonce` make every request different, so a recorded one can't be sent again.
    pub fn sign(&self, method: &str, path: &str, moment: i64, nonce: &str, body: &[u8]) -> String {
        hex::encode(self.mac(method, path, moment, nonce, body).finalize().into_bytes())
    }

    pub fn verifies(&self, method: &str, path: &str, moment: i64, nonce: &str, body: &[u8], signature: &str) -> bool {
        let Ok(signature) = hex::decode(signature) else {
            return false;
        };

        self.mac(method, path, moment, nonce, body)
            .verify_slice(&signature)
            .is_ok()
    }

    /// Seals a whole message that is already in memory.
    pub fn seal(&self, message: &[u8]) -> Vec<u8> {
        let mut sealer = self.sealer();
        let mut sealed = sealer.header().to_vec();
        let mut pieces = message.chunks(CHUNK).peekable();

        if pieces.peek().is_none() {
            sealed.extend(sealer.seal(&[], true));
        }
        while let Some(piece) = pieces.next() {
            sealed.extend(sealer.seal(piece, pieces.peek().is_none()));
        }

        sealed
    }

    pub fn open(&self, sealed: &[u8]) -> Result<Vec<u8>, ChannelError> {
        let mut opener = self.opener();
        let mut message = Vec::new();

        for part in opener.push(sealed)? {
            message.extend(part);
        }
        opener.finish()?;

        Ok(message)
    }

    /// Seals a stream piece by piece. Send `header()` first, then every `seal(..)`.
    pub fn sealer(&self) -> Sealer {
        let mut prefix = [0_u8; NONCE_PREFIX];
        getrandom::fill(&mut prefix).expect("the operating system couldn't provide random bytes");

        Sealer {
            cipher: XChaCha20Poly1305::new(&self.sealing.into()),
            prefix,
            counter: 0,
        }
    }

    pub fn opener(&self) -> Opener {
        Opener {
            cipher: XChaCha20Poly1305::new(&self.sealing.into()),
            prefix: None,
            counter: 0,
            buffer: Vec::new(),
            finished: false,
        }
    }

    fn mac(&self, method: &str, path: &str, moment: i64, nonce: &str, body: &[u8]) -> Hmac<Sha256> {
        let mut mac = Hmac::<Sha256>::new_from_slice(&self.signing).expect("HMAC accepts keys of any length");

        // Each part is preceded by its length, so two requests never sign the same bytes by accident.
        for part in [
            method.as_bytes(),
            path.as_bytes(),
            moment.to_string().as_bytes(),
            nonce.as_bytes(),
            body,
        ] {
            mac.update(&(part.len() as u64).to_be_bytes());
            mac.update(part);
        }

        mac
    }
}

pub struct Sealer {
    cipher: XChaCha20Poly1305,
    prefix: [u8; NONCE_PREFIX],
    counter: u32,
}

impl Sealer {
    pub fn header(&self) -> [u8; NONCE_PREFIX] {
        self.prefix
    }

    /// One sealed piece. `last` must be true for the final piece and only for that one: the reader
    /// refuses a stream that stops without it.
    pub fn seal(&mut self, piece: &[u8], last: bool) -> Vec<u8> {
        let sealed = self
            .cipher
            .encrypt(&nonce(&self.prefix, self.counter, last), piece)
            .expect("a piece of a stream is far below the cipher's limit");
        self.counter += 1;

        let mut frame = Vec::with_capacity(FRAME_HEADER + sealed.len());
        frame.push(u8::from(last));
        frame.extend((sealed.len() as u32).to_be_bytes());
        frame.extend(sealed);

        frame
    }
}

pub struct Opener {
    cipher: XChaCha20Poly1305,
    prefix: Option<[u8; NONCE_PREFIX]>,
    counter: u32,
    buffer: Vec<u8>,
    finished: bool,
}

impl Opener {
    /// Takes bytes as they arrive, in pieces of any size, and returns what could be opened so far.
    pub fn push(&mut self, bytes: &[u8]) -> Result<Vec<Vec<u8>>, ChannelError> {
        self.buffer.extend(bytes);
        let mut opened = Vec::new();

        if self.prefix.is_none() {
            if self.buffer.len() < NONCE_PREFIX {
                return Ok(opened);
            }

            let rest = self.buffer.split_off(NONCE_PREFIX);
            self.prefix = Some(self.buffer[..].try_into().expect("the header was just measured"));
            self.buffer = rest;
        }
        let prefix = self.prefix.expect("the header was just read");

        while self.buffer.len() >= FRAME_HEADER {
            let last = match self.buffer[0] {
                0 => false,
                1 => true,
                _ => return Err(ChannelError::Tampered),
            };
            let length = u32::from_be_bytes(self.buffer[1..FRAME_HEADER].try_into().expect("four bytes")) as usize;

            // Nothing after the last piece, and no piece larger than the sender ever makes.
            if self.finished || length > CHUNK + TAG {
                return Err(ChannelError::Tampered);
            }
            if self.buffer.len() < FRAME_HEADER + length {
                break;
            }

            let piece = self
                .cipher
                .decrypt(
                    &nonce(&prefix, self.counter, last),
                    &self.buffer[FRAME_HEADER..FRAME_HEADER + length],
                )
                .map_err(|_| ChannelError::Tampered)?;
            self.buffer.drain(..FRAME_HEADER + length);
            self.counter += 1;
            self.finished = last;
            opened.push(piece);
        }

        Ok(opened)
    }

    /// Call when no more bytes will come. Fails when the stream was cut short.
    pub fn finish(&self) -> Result<(), ChannelError> {
        match self.finished && self.buffer.is_empty() {
            true => Ok(()),
            false => Err(ChannelError::Truncated),
        }
    }
}

fn derive(secret: &[u8], purpose: &[u8]) -> [u8; 32] {
    let mut mac = Hmac::<Sha256>::new_from_slice(secret).expect("HMAC accepts keys of any length");
    mac.update(purpose);

    mac.finalize().into_bytes().into()
}

// The position and the last-piece mark are part of the nonce, so pieces can't be reordered, dropped or cut off...
fn nonce(prefix: &[u8; NONCE_PREFIX], counter: u32, last: bool) -> XNonce {
    let mut nonce = [0_u8; 24];
    nonce[..NONCE_PREFIX].copy_from_slice(prefix);
    nonce[NONCE_PREFIX..NONCE_PREFIX + 4].copy_from_slice(&counter.to_be_bytes());
    nonce[23] = u8::from(last);

    nonce.into()
}
