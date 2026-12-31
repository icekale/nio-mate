//! Files that only the owner's password opens. They are written and read piece by piece, so their
//! size does not matter, and a piece that is missing, changed or moved is noticed.
//!
//! `NIOMATE1` | rounds (4) | salt (16) | file (16) | check (16) | pieces of 64 KiB, each with a tag

use crate::crypto::{random_bytes, KEY_LEN, TAG_LEN};
use aes_gcm::aead::stream::{DecryptorBE32, EncryptorBE32};
use aes_gcm::aead::KeyInit;
use aes_gcm::Aes256Gcm;
use hmac::{Hmac, Mac};
use serde::{Deserialize, Serialize};
use sha2::Sha256;
use std::io::{Error, ErrorKind, Read, Result, Write};

const MAGIC: &[u8; 8] = b"NIOMATE1";
const PIECE: usize = 64 * 1024;
const ROUNDS: u32 = 600_000;
/// More would only keep the reader busy.
const MOST_ROUNDS: u32 = 10_000_000;

/// What a password was turned into. Kept instead of the password, so that backups can be made
/// without asking for it.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SealKey {
    rounds: u32,
    salt: [u8; 16],
    key: [u8; KEY_LEN],
}

impl std::fmt::Debug for SealKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SealKey")
    }
}

/// The start of a sealed file, which says how its key is made.
#[derive(Debug, Clone)]
pub struct SealHead {
    rounds: u32,
    salt: [u8; 16],
    file: [u8; 16],
    check: [u8; 16],
}

fn damaged() -> Error {
    Error::new(ErrorKind::InvalidData, "备份文件不完整或已损坏")
}

impl SealKey {
    /// Takes about a second on a small server, so call it off the async threads.
    pub fn new(password: &str) -> Self {
        Self::derive(password, random_bytes(), ROUNDS)
    }

    fn derive(password: &str, salt: [u8; 16], rounds: u32) -> Self {
        let mut key = [0u8; KEY_LEN];
        pbkdf2::pbkdf2::<Hmac<Sha256>>(password.as_bytes(), &salt, rounds, &mut key)
            .expect("hmac accepts any key");
        Self { rounds, salt, key }
    }

    /// The key of this file, or `None` when the password is another one.
    pub fn of(head: &SealHead, password: &str) -> Option<Self> {
        let key = Self::derive(password, head.salt, head.rounds);
        key.opens(head).then_some(key)
    }

    pub fn opens(&self, head: &SealHead) -> bool {
        self.salt == head.salt && self.part("check", &head.file)[..16] == head.check
    }

    fn part(&self, purpose: &str, file: &[u8; 16]) -> [u8; KEY_LEN] {
        let mut mac =
            <Hmac<Sha256> as Mac>::new_from_slice(&self.key).expect("hmac accepts any key");
        mac.update(purpose.as_bytes());
        mac.update(file);
        mac.finalize().into_bytes().into()
    }

    /// Every file has a key of its own, so counting its pieces is enough of a nonce.
    fn cipher(&self, file: &[u8; 16]) -> Aes256Gcm {
        Aes256Gcm::new(&self.part("pieces", file).into())
    }
}

impl SealHead {
    pub fn read(input: &mut impl Read) -> Result<Self> {
        let mut head = [0u8; 60];
        input.read_exact(&mut head).map_err(|_| damaged())?;
        let rounds = u32::from_be_bytes(head[8..12].try_into().expect("4 bytes"));
        if &head[..8] != MAGIC || !(1..=MOST_ROUNDS).contains(&rounds) {
            return Err(Error::new(
                ErrorKind::InvalidData,
                "这不是 NIO Mate 的备份文件",
            ));
        }
        let part = |from: usize| head[from..from + 16].try_into().expect("16 bytes");
        Ok(Self {
            rounds,
            salt: part(12),
            file: part(28),
            check: part(44),
        })
    }
}

pub struct SealWriter<W: Write> {
    out: W,
    cipher: EncryptorBE32<Aes256Gcm>,
    piece: Vec<u8>,
}

impl<W: Write> SealWriter<W> {
    pub fn new(mut out: W, key: &SealKey) -> Result<Self> {
        let file = random_bytes::<16>();
        out.write_all(MAGIC)?;
        out.write_all(&key.rounds.to_be_bytes())?;
        out.write_all(&key.salt)?;
        out.write_all(&file)?;
        out.write_all(&key.part("check", &file)[..16])?;
        Ok(Self {
            out,
            cipher: EncryptorBE32::from_aead(key.cipher(&file), &Default::default()),
            piece: Vec::with_capacity(PIECE),
        })
    }

    /// Without this the file counts as damaged.
    pub fn finish(mut self) -> Result<W> {
        let last = self.cipher.encrypt_last(self.piece.as_slice());
        self.out.write_all(&last.map_err(|_| damaged())?)?;
        self.out.flush()?;
        Ok(self.out)
    }
}

impl<W: Write> Write for SealWriter<W> {
    fn write(&mut self, bytes: &[u8]) -> Result<usize> {
        // Only once more follows, because the last piece is sealed in its own way.
        if self.piece.len() == PIECE && !bytes.is_empty() {
            let sealed = self.cipher.encrypt_next(self.piece.as_slice());
            self.out.write_all(&sealed.map_err(|_| damaged())?)?;
            self.piece.clear();
        }
        let taken = bytes.len().min(PIECE - self.piece.len());
        self.piece.extend_from_slice(&bytes[..taken]);
        Ok(taken)
    }

    fn flush(&mut self) -> Result<()> {
        self.out.flush()
    }
}

pub struct SealReader<R: Read> {
    input: R,
    /// `None` after the last piece.
    cipher: Option<DecryptorBE32<Aes256Gcm>>,
    /// Read already, to know whether the one before it is the last.
    ahead: Vec<u8>,
    piece: Vec<u8>,
    given: usize,
}

impl<R: Read> SealReader<R> {
    /// `input` stands behind the head.
    pub fn new(input: R, head: &SealHead, key: &SealKey) -> Result<Self> {
        let cipher = DecryptorBE32::from_aead(key.cipher(&head.file), &Default::default());
        let mut reader = Self {
            input,
            cipher: Some(cipher),
            ahead: Vec::new(),
            piece: Vec::new(),
            given: 0,
        };
        reader.ahead = reader.sealed_piece()?;
        Ok(reader)
    }

    fn sealed_piece(&mut self) -> Result<Vec<u8>> {
        let mut piece = Vec::new();
        let most = (PIECE + TAG_LEN) as u64;
        self.input.by_ref().take(most).read_to_end(&mut piece)?;
        Ok(piece)
    }
}

impl<R: Read> Read for SealReader<R> {
    fn read(&mut self, out: &mut [u8]) -> Result<usize> {
        while self.given == self.piece.len() {
            let Some(mut cipher) = self.cipher.take() else {
                return Ok(0);
            };
            let next = self.sealed_piece()?;
            let sealed = std::mem::replace(&mut self.ahead, next);
            self.given = 0;
            self.piece = if self.ahead.is_empty() {
                cipher.decrypt_last(sealed.as_slice())
            } else {
                let piece = cipher.decrypt_next(sealed.as_slice());
                self.cipher = Some(cipher);
                piece
            }
            .map_err(|_| damaged())?;
        }
        let taken = out.len().min(self.piece.len() - self.given);
        out[..taken].copy_from_slice(&self.piece[self.given..self.given + taken]);
        self.given += taken;
        Ok(taken)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sealed(key: &SealKey, plain: &[u8]) -> Vec<u8> {
        let mut writer = SealWriter::new(Vec::new(), key).unwrap();
        writer.write_all(plain).unwrap();
        writer.finish().unwrap()
    }

    fn opened(mut file: &[u8], password: &str) -> Result<Vec<u8>> {
        let head = SealHead::read(&mut file)?;
        let key = SealKey::of(&head, password).ok_or(ErrorKind::PermissionDenied)?;
        let mut plain = Vec::new();
        SealReader::new(file, &head, &key)?.read_to_end(&mut plain)?;
        Ok(plain)
    }

    #[test]
    fn only_the_password_opens_a_file_and_every_change_is_noticed() {
        let key = SealKey::derive("一个备份密码", random_bytes(), 1000);
        for size in [0, 1, PIECE - 1, PIECE, PIECE + 1, 3 * PIECE] {
            let plain: Vec<u8> = (0..size).map(|i| (i % 251) as u8).collect();
            let file = sealed(&key, &plain);
            assert_eq!(opened(&file, "一个备份密码").unwrap(), plain, "{size}");
        }
        let file = sealed(&key, &vec![7; 3 * PIECE]);
        let wrong = opened(&file, "另一个密码").unwrap_err();
        assert_eq!(wrong.kind(), ErrorKind::PermissionDenied);
        // Cut off exactly between two pieces, which leaves only whole ones.
        let cut = &file[..60 + 2 * (PIECE + TAG_LEN)];
        assert!(opened(cut, "一个备份密码").is_err());
        let mut changed = file.clone();
        changed[60 + PIECE + 100] ^= 1;
        assert!(opened(&changed, "一个备份密码").is_err());
    }
}
