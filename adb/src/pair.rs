//! Pairing: the six digits prove both ends to each other, then they swap public keys.

use crate::{Key, Result};
use aws_lc_rs::{aead::{AES_128_GCM, Aad, LessSafeKey, Nonce, UnboundKey}, hkdf};
use std::{io::{Read, Write}, net::TcpStream, time::Duration};

/// SPAKE2 as BoringSSL has it. adb uses that exact variant.
pub(crate) struct Spake(*mut aws_lc_sys::SPAKE2_CTX);
impl Drop for Spake { fn drop(&mut self) { unsafe { aws_lc_sys::SPAKE2_CTX_free(self.0) } } }
impl Spake {
    /// Returns the message for the other end too.
    pub fn new(client: bool, password: &[u8]) -> Result<(Spake, Vec<u8>)> {
        let (mine, theirs) = if client { (b"adb pair client\0", b"adb pair server\0") } else { (b"adb pair server\0", b"adb pair client\0") };
        let role = if client { aws_lc_sys::spake2_role_t_spake2_role_alice } else { aws_lc_sys::spake2_role_t_spake2_role_bob };
        let (mut message, mut size) = (vec![0; 32], 0);
        // SAFETY: every pointer comes with its length, and the context lives as long as `Spake`.
        unsafe {
            let spake = Spake(aws_lc_sys::SPAKE2_CTX_new(role, mine.as_ptr(), mine.len(), theirs.as_ptr(), theirs.len()));
            if spake.0.is_null() || aws_lc_sys::SPAKE2_generate_msg(spake.0, message.as_mut_ptr(), &mut size, message.len(), password.as_ptr(), password.len()) != 1 {
                return Err("pairing could not start".into());
            }
            message.truncate(size);
            Ok((spake, message))
        }
    }
    pub fn finish(self, message: &[u8]) -> Result<Cipher> {
        let (mut secret, mut size) = ([0u8; 64], 0);
        if unsafe { aws_lc_sys::SPAKE2_process_msg(self.0, secret.as_mut_ptr(), &mut size, secret.len(), message.as_ptr(), message.len()) } != 1 {
            return Err("pairing was refused".into());
        }
        let mut key = [0; 16];
        hkdf::Salt::new(hkdf::HKDF_SHA256, &[]).extract(&secret[..size]).expand(&[b"adb pairing_auth aes-128-gcm key"], &AES_128_GCM)
            .and_then(|okm| okm.fill(&mut key)).map_err(|_| "no pairing key")?;
        Ok(Cipher { key: LessSafeKey::new(UnboundKey::new(&AES_128_GCM, &key).map_err(|_| "no pairing key")?), sent: 0, received: 0 })
    }
}

pub(crate) struct Cipher { key: LessSafeKey, sent: u64, received: u64 }
impl Cipher {
    fn nonce(count: &mut u64) -> Nonce {
        let mut nonce = [0; 12];
        nonce[..8].copy_from_slice(&count.to_le_bytes());
        *count += 1;
        Nonce::assume_unique_for_key(nonce)
    }
    pub fn seal(&mut self, mut data: Vec<u8>) -> Result<Vec<u8>> {
        self.key.seal_in_place_append_tag(Self::nonce(&mut self.sent), Aad::empty(), &mut data).map_err(|_| "could not encrypt")?;
        Ok(data)
    }
    pub fn open(&mut self, mut data: Vec<u8>) -> Result<Vec<u8>> {
        let size = self.key.open_in_place(Self::nonce(&mut self.received), Aad::empty(), &mut data).map_err(|_| "wrong pairing code")?.len();
        data.truncate(size);
        Ok(data)
    }
}

const MESSAGE: u8 = 0;
const INFO: u8 = 1;

fn send(to: &mut impl Write, kind: u8, data: &[u8]) -> Result<()> {
    to.write_all(&[&[1, kind][..], &(data.len() as u32).to_be_bytes(), data].concat())?;
    Ok(to.flush()?)
}

fn receive(from: &mut impl Read, kind: u8) -> Result<Vec<u8>> {
    let mut head = [0; 6];
    // adbd just hangs up when the digits are wrong.
    from.read_exact(&mut head).map_err(|e| if kind == INFO { "wrong pairing code".into() } else { crate::Error::from(e) })?;
    let size = u32::from_be_bytes(head[2..].try_into().unwrap()) as usize;
    if head[0] != 1 || head[1] != kind || size == 0 || size > 16384 { return Err("unexpected pairing message".into()) }
    let mut data = vec![0; size];
    from.read_exact(&mut data)?;
    Ok(data)
}

/// Pairs with the port that the pairing dialog shows. `name` is what the settings list afterwards.
pub fn pair(address: impl std::net::ToSocketAddrs, code: &str, key: &Key, name: &str) -> Result<()> {
    let stream = TcpStream::connect(address)?;
    stream.set_nodelay(true)?;
    // Only the pairing dialog answers this.
    stream.set_read_timeout(Some(Duration::from_secs(2)))?;
    let mut tls = key.tls(stream)?;
    tls.sock.set_read_timeout(Some(Duration::from_secs(10)))?;
    // Ties the digits to this very connection. The label includes its closing zero.
    let bound = tls.conn.export_keying_material([0u8; 64], b"adb-label\0", None)?;
    let (spake, message) = Spake::new(true, &[code.as_bytes(), &bound].concat())?;
    send(&mut tls, MESSAGE, &message)?;
    let mut cipher = spake.finish(&receive(&mut tls, MESSAGE)?)?;
    let mut info = vec![0; 8192];
    let public = format!("{} {name}", key.public());
    info[1..=public.len()].copy_from_slice(public.as_bytes());
    send(&mut tls, INFO, &cipher.seal(info)?)?;
    cipher.open(receive(&mut tls, INFO)?).map(drop)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn digits_must_match() {
        for (code, ok) in [(b"123456", true), (b"123457", false)] {
            let (a, to_b) = Spake::new(true, b"123456").unwrap();
            let (b, to_a) = Spake::new(false, code).unwrap();
            let (mut a, mut b) = (a.finish(&to_a).unwrap(), b.finish(&to_b).unwrap());
            for text in [b"one", b"two"] {
                let sealed = a.seal(text.to_vec()).unwrap();
                assert_eq!(b.open(sealed).ok(), ok.then(|| text.to_vec()));
            }
        }
    }
}
