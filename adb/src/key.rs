//! The key that wireless debugging remembers after pairing.

use crate::Result;
use aws_lc_rs::{encoding::{AsDer, Pkcs8V1Der}, rsa::{KeyPair, KeySize}, signature::KeyPair as _};
use base64::{Engine, prelude::BASE64_STANDARD};
use rustls::{ClientConfig, ClientConnection, DigitallySignedStruct, SignatureScheme, StreamOwned, client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier},
    crypto::aws_lc_rs::default_provider, pki_types::{CertificateDer, PrivatePkcs8KeyDer, ServerName, UnixTime}};
use std::{net::TcpStream, sync::Arc};

pub struct Key { pkcs8: Vec<u8>, pair: KeyPair }

const SIZE: usize = 256;

impl Key {
    pub fn new() -> Result<Key> {
        let pair = KeyPair::generate(KeySize::Rsa2048).map_err(|_| "no key")?;
        let der: Pkcs8V1Der = pair.as_der().map_err(|_| "no key")?;
        Ok(Key { pkcs8: der.as_ref().to_vec(), pair })
    }
    pub fn load(pkcs8: &[u8]) -> Option<Key> { Some(Key { pair: KeyPair::from_pkcs8(pkcs8).ok()?, pkcs8: pkcs8.to_vec() }) }
    /// The private key. Store it encrypted: it opens a shell on this phone.
    pub fn save(&self) -> &[u8] { &self.pkcs8 }

    /// The public key the way adb writes it, with precomputed values for its own arithmetic.
    pub(crate) fn public(&self) -> String {
        let public = self.pair.public_key();
        let modulus = public.modulus().big_endian_without_leading_zero();
        let exponent = public.exponent().big_endian_without_leading_zero().iter().fold(0u32, |e, b| e << 8 | *b as u32);
        BASE64_STANDARD.encode(encode(modulus.try_into().expect("a 2048 bit key"), exponent))
    }

    /// Both ends sign their own certificates. Callers must not trust the other end with anything secret
    /// unless something else proves who it is.
    pub(crate) fn tls(&self, stream: TcpStream) -> Result<StreamOwned<ClientConnection, TcpStream>> {
        let signer = rcgen::KeyPair::from_pkcs8_der_and_sign_algo(&PrivatePkcs8KeyDer::from(self.pkcs8.clone()), &rcgen::PKCS_RSA_SHA256)?;
        let cert = rcgen::CertificateParams::new(Vec::new())?.self_signed(&signer)?;
        let config = ClientConfig::builder_with_provider(Arc::new(default_provider())).with_protocol_versions(&[&rustls::version::TLS13])?
            .dangerous().with_custom_certificate_verifier(Arc::new(Anyone))
            .with_client_auth_cert(vec![cert.der().clone()], PrivatePkcs8KeyDer::from(self.pkcs8.clone()).into())?;
        let mut tls = StreamOwned::new(ClientConnection::new(Arc::new(config), ServerName::try_from("localhost")?)?, stream);
        while tls.conn.is_handshaking() { tls.conn.complete_io(&mut tls.sock)?; }
        Ok(tls)
    }
}

fn encode(modulus: &[u8; SIZE], exponent: u32) -> Vec<u8> {
    let mut n = *modulus;
    n.reverse();
    let low = u32::from_le_bytes(n[..4].try_into().unwrap());
    let mut inverse = 1u32;
    for _ in 0..5 { inverse = inverse.wrapping_mul(2u32.wrapping_sub(low.wrapping_mul(inverse))) }
    // 2^4096 mod n, by doubling.
    let mut rr = [0u8; SIZE];
    rr[0] = 1;
    for _ in 0..SIZE * 16 {
        let mut carry = 0;
        for b in &mut rr { let v = (*b as u16) << 1 | carry; *b = v as u8; carry = v >> 8 }
        if carry == 1 || rr.iter().rev().ge(n.iter().rev()) {
            let mut borrow = 0i16;
            for (a, b) in rr.iter_mut().zip(&n) { let v = *a as i16 - *b as i16 - borrow; *a = v as u8; borrow = (v < 0) as i16 }
        }
    }
    [&(SIZE as u32 / 4).to_le_bytes()[..], &inverse.wrapping_neg().to_le_bytes(), &n, &rr, &exponent.to_le_bytes()].concat()
}

#[derive(Debug)] struct Anyone;
impl ServerCertVerifier for Anyone {
    fn verify_server_cert(&self, _: &CertificateDer, _: &[CertificateDer], _: &ServerName, _: &[u8], _: UnixTime) -> std::result::Result<ServerCertVerified, rustls::Error> { Ok(ServerCertVerified::assertion()) }
    fn verify_tls12_signature(&self, _: &[u8], _: &CertificateDer, _: &DigitallySignedStruct) -> std::result::Result<HandshakeSignatureValid, rustls::Error> { Err(rustls::Error::General("TLS 1.3 only".into())) }
    fn verify_tls13_signature(&self, _: &[u8], _: &CertificateDer, _: &DigitallySignedStruct) -> std::result::Result<HandshakeSignatureValid, rustls::Error> { Ok(HandshakeSignatureValid::assertion()) }
    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> { default_provider().signature_verification_algorithms.supported_schemes() }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn keeps_its_identity() {
        let key = Key::new().unwrap();
        assert_eq!(Key::load(key.save()).unwrap().public(), key.public());
        let raw = BASE64_STANDARD.decode(key.public()).unwrap();
        assert_eq!((raw.len(), &raw[..4], &raw[520..]), (524, &[64, 0, 0, 0][..], &[1, 0, 1, 0][..]));
        let (low, inverse) = (u32::from_le_bytes(raw[8..12].try_into().unwrap()), u32::from_le_bytes(raw[4..8].try_into().unwrap()));
        assert_eq!(low.wrapping_mul(inverse), u32::MAX);
    }
    #[test] fn precomputes_the_square() {
        // For n = 2^2048 - 3, 2^4096 mod n is 9.
        let mut n = [0xff; SIZE];
        n[SIZE - 1] = 0xfd;
        let raw = encode(&n, 3);
        assert_eq!(raw[264], 9);
        assert!(raw[265..520].iter().all(|b| *b == 0));
    }
}
