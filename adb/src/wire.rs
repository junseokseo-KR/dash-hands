//! The adb connection itself, as far as running a command needs it.

use crate::{Key, Result};
use rustls::{ClientConnection, StreamOwned};
use std::{io::{Read, Write}, net::{Ipv4Addr, SocketAddr, TcpStream}, sync::Mutex, thread, time::Duration};

const VERSION: u32 = 0x0100_0001;
const LIMIT: usize = 256 * 1024;

fn head(name: &[u8; 4], a: u32, b: u32, data: &[u8]) -> Vec<u8> {
    let name = u32::from_le_bytes(*name);
    let sum = data.iter().fold(0u32, |s, b| s.wrapping_add(*b as u32));
    let mut out: Vec<u8> = [name, a, b, data.len() as u32, sum, !name].iter().flat_map(|v| v.to_le_bytes()).collect();
    out.extend(data);
    out
}

fn read(from: &mut impl Read) -> Result<([u8; 4], u32, u32, Vec<u8>)> {
    let mut raw = [0; 24];
    from.read_exact(&mut raw)?;
    let word = |i: usize| u32::from_le_bytes(raw[i * 4..i * 4 + 4].try_into().unwrap());
    if word(0) != !word(5) || word(3) as usize > LIMIT { return Err("not adb".into()) }
    let mut data = vec![0; word(3) as usize];
    from.read_exact(&mut data)?;
    Ok((raw[..4].try_into().unwrap(), word(1), word(2), data))
}

/// Asks for a connection. Wireless debugging answers with a wish for TLS, anything else is not it.
fn greet(address: SocketAddr, wait: Duration) -> Result<TcpStream> {
    let mut stream = TcpStream::connect_timeout(&address, Duration::from_millis(300))?;
    stream.set_nodelay(true)?;
    stream.set_read_timeout(Some(wait))?;
    stream.write_all(&head(b"CNXN", VERSION, LIMIT as u32, b"host::features=cmd"))?;
    if &read(&mut stream)?.0 != b"STLS" { return Err("not wireless debugging".into()) }
    Ok(stream)
}

/// Finds the port of wireless debugging on this phone. It changes every time it is switched on.
pub fn find() -> Option<SocketAddr> {
    let found = Mutex::new(None);
    const WORKERS: u16 = 16;
    thread::scope(|scope| for worker in 0..WORKERS {
        let found = &found;
        scope.spawn(move || for port in (30000 + worker..=61000).step_by(WORKERS as usize) {
            if found.lock().unwrap().is_some() { return }
            let address = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
            if greet(address, Duration::from_millis(400)).is_ok() { *found.lock().unwrap() = Some(address) }
        });
    });
    found.into_inner().unwrap()
}

/// Every port on this phone that something listens on, for finding the pairing dialog.
pub fn open() -> Vec<SocketAddr> {
    let found = Mutex::new(Vec::new());
    thread::scope(|scope| for worker in 0..16u16 {
        let found = &found;
        scope.spawn(move || for port in (30000 + worker..=61000).step_by(16) {
            let address = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
            if TcpStream::connect_timeout(&address, Duration::from_millis(300)).is_ok() { found.lock().unwrap().push(address) }
        });
    });
    found.into_inner().unwrap()
}

pub struct Adb(StreamOwned<ClientConnection, TcpStream>);

impl Adb {
    /// Fails when the key has not been paired, or was removed from the settings.
    pub fn connect(address: SocketAddr, key: &Key) -> Result<Adb> {
        let mut stream = greet(address, Duration::from_secs(5))?;
        stream.write_all(&head(b"STLS", 0x0100_0000, 0, b""))?;
        let mut tls = key.tls(stream)?;
        if &read(&mut tls)?.0 != b"CNXN" { return Err("the key is not paired".into()) }
        Ok(Adb(tls))
    }

    /// Runs one command in the shell and returns what it wrote until `enough` says so or it ends.
    pub fn run(&mut self, command: &str, enough: impl Fn(&str) -> bool) -> Result<String> {
        let (mine, mut out) = (1, Vec::new());
        self.0.write_all(&head(b"OPEN", mine, 0, format!("exec:{command}\0").as_bytes()))?;
        self.0.flush()?;
        loop {
            let (name, theirs, _, data) = read(&mut self.0)?;
            match &name {
                b"WRTE" => {
                    out.extend(data);
                    self.0.write_all(&head(b"OKAY", mine, theirs, b""))?;
                    self.0.flush()?;
                    let text = String::from_utf8_lossy(&out);
                    if enough(&text) { return Ok(text.into()) }
                }
                b"CLSE" => return Ok(String::from_utf8_lossy(&out).into()),
                _ => {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn messages_survive() {
        let raw = head(b"WRTE", 1, 2, b"hello");
        let (name, a, b, data) = read(&mut &raw[..]).unwrap();
        assert_eq!((&name, a, b, &data[..]), (b"WRTE", 1, 2, &b"hello"[..]));
        assert!(read(&mut &b"HTTP/1.1 400 Bad Request\r\n\r\n"[..]).is_err());
    }
}
