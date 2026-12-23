//! Encrypted localhost RPC. Dictation can reuse a socket, never a challenge.
//! Any app can reach that port, but only these two know the secret.

use aws_lc_rs::aead::{AES_256_GCM, Aad, LessSafeKey, Nonce, UnboundKey};
use base64::{Engine, prelude::BASE64_URL_SAFE_NO_PAD as B64};
use serde_json::Value;
use std::{
    io::{Error, ErrorKind, Read, Result, Write},
    net::{Ipv4Addr, TcpStream},
    time::Duration,
};

pub type Secret = [u8; 32];
const LIMIT: usize = 256 * 1024;

/// `about` ties an answer to its question and keeps messages from being used elsewhere.
pub fn seal(secret: &Secret, about: &[u8], text: &[u8]) -> Vec<u8> {
    let (nonce, mut data) = (rand::random::<[u8; 12]>(), text.to_vec());
    let key = LessSafeKey::new(UnboundKey::new(&AES_256_GCM, secret).unwrap());
    key.seal_in_place_append_tag(
        Nonce::assume_unique_for_key(nonce),
        Aad::from(about),
        &mut data,
    )
    .unwrap();
    [&nonce[..], &data].concat()
}
pub fn open(secret: &Secret, about: &[u8], data: &[u8]) -> Option<Vec<u8>> {
    let (nonce, rest) = data.split_at_checked(12)?;
    let (key, mut data) = (
        LessSafeKey::new(UnboundKey::new(&AES_256_GCM, secret).ok()?),
        rest.to_vec(),
    );
    let size = key
        .open_in_place(
            Nonce::try_assume_unique_for_key(nonce).ok()?,
            Aad::from(about),
            &mut data,
        )
        .ok()?
        .len();
    data.truncate(size);
    Some(data)
}
pub fn text(data: &[u8]) -> String {
    B64.encode(data)
}
pub fn bytes(text: &str) -> Option<Vec<u8>> {
    B64.decode(text).ok()
}

fn send(to: &mut TcpStream, data: &[u8]) -> Result<()> {
    to.write_all(&[&(data.len() as u32).to_le_bytes()[..], data].concat())
}
fn receive(from: &mut TcpStream) -> Result<Vec<u8>> {
    let mut size = [0; 4];
    from.read_exact(&mut size)?;
    let size = u32::from_le_bytes(size) as usize;
    if size > LIMIT {
        return Err(ErrorKind::InvalidData.into());
    }
    let mut data = vec![0; size];
    from.read_exact(&mut data)?;
    Ok(data)
}
fn wrong() -> Error {
    ErrorKind::PermissionDenied.into()
}

pub fn ask(port: u16, secret: &Secret, question: &Value) -> Result<Value> {
    Connection::connect(port, *secret)?.request(question)
}

pub struct Connection {
    stream: TcpStream,
    secret: Secret,
}

impl Connection {
    pub fn connect(port: u16, secret: Secret) -> Result<Self> {
        let stream = TcpStream::connect_timeout(
            &(Ipv4Addr::LOCALHOST, port).into(),
            Duration::from_millis(500),
        )?;
        stream.set_read_timeout(Some(Duration::from_secs(5)))?;
        stream.set_write_timeout(Some(Duration::from_secs(2)))?;
        stream.set_nodelay(true)?;
        Ok(Self { stream, secret })
    }

    pub fn request(&mut self, question: &Value) -> Result<Value> {
        let stream = &mut self.stream;
        let secret = &self.secret;
        // The other end's number makes an old question useless when it is sent again.
        let fresh = receive(stream)?;
        let question = seal(
            secret,
            &[b"ask", &fresh[..]].concat(),
            question.to_string().as_bytes(),
        );
        send(stream, &question)?;
        let answer = open(secret, &question[..12], &receive(stream)?).ok_or_else(wrong)?;
        Ok(serde_json::from_slice(&answer)?)
    }
}

pub fn answer(mut stream: TcpStream, secret: &Secret, work: impl Fn(Value) -> Value) -> Result<()> {
    stream.set_read_timeout(Some(Duration::from_secs(2)))?;
    stream.set_write_timeout(Some(Duration::from_secs(2)))?;
    stream.set_nodelay(true)?;
    loop {
        let fresh = rand::random::<[u8; 16]>();
        send(&mut stream, &fresh)?;
        let data = receive(&mut stream)?;
        let question = open(secret, &[b"ask", &fresh[..]].concat(), &data).ok_or_else(wrong)?;
        let question: Value = serde_json::from_slice(&question)?;
        let reuse = question["reuse"] == true
            && matches!(question["do"].as_str(), Some("dictate" | "dictation"));
        let answer = work(question);
        send(
            &mut stream,
            &seal(secret, &data[..12], answer.to_string().as_bytes()),
        )?;
        if !reuse || !matches!(answer["phase"].as_str(), Some("preparing" | "listening")) {
            return Ok(());
        }
    }
}
