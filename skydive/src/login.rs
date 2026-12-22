//! Sign-in in the system browser (OAuth with PKCE). The password never passes through here.

use crate::Result;
use base64::{Engine, prelude::BASE64_URL_SAFE_NO_PAD as B64};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{io::{BufRead, BufReader, Read, Write}, net::TcpListener, time::{Duration, Instant, SystemTime, UNIX_EPOCH}};

const ISSUER: &str = "https://auth.openai.com";
/// The public client OpenAI's own command line tool uses. There is none for other apps.
const CLIENT: &str = "app_EMoamEEZ73f0CkXaXp7hrann";
const CALLBACK: &str = "http://localhost:1455/auth/callback";

#[derive(Clone)]
pub struct Login {
    pub token: String,
    pub account: Option<String>,
    refresh: String,
    expires: u64,
}

fn now() -> u64 { SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs() }

fn escape(text: &str) -> String {
    text.bytes().map(|b| match b {
        b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => (b as char).to_string(),
        _ => format!("%{b:02X}"),
    }).collect()
}

fn unescape(text: &str) -> String {
    let (bytes, mut out, mut i) = (text.as_bytes(), Vec::new(), 0);
    while i < bytes.len() {
        let hex = (bytes[i] == b'%').then(|| text.get(i + 1..i + 3).and_then(|h| u8::from_str_radix(h, 16).ok())).flatten();
        out.push(hex.unwrap_or(if bytes[i] == b'+' { b' ' } else { bytes[i] }));
        i += if hex.is_some() { 3 } else { 1 };
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn field(query: &str, name: &str) -> Option<String> {
    query.split('&').find_map(|pair| pair.split_once('=').filter(|(k, _)| *k == name).map(|(_, v)| unescape(v)))
}

/// Which workspace to use. Only a routing hint: OpenAI checks the token itself.
fn account(jwt: &str) -> Option<String> {
    let body: Value = serde_json::from_slice(&B64.decode(jwt.split('.').nth(1)?).ok()?).ok()?;
    let id = body["https://api.openai.com/auth"]["chatgpt_account_id"].as_str()?;
    (!id.is_empty() && id.len() <= 128 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b))).then(|| id.into())
}

impl Login {
    /// Opens the sign-in page through `browser` and waits up to three minutes for it to come back.
    /// `home` is where the browser goes afterwards, instead of showing a line of text.
    /// `returned` runs before the last request, for systems that keep apps offline behind the browser.
    pub fn browser(browser: impl FnOnce(&str) -> Result<()>, home: Option<&str>, returned: impl FnOnce()) -> Result<Login> {
        let random = || B64.encode(rand::random::<[u8; 32]>());
        let (state, verifier) = (random(), random());
        let challenge = B64.encode(Sha256::digest(verifier.as_bytes()));
        let query: Vec<String> = [("response_type", "code"), ("client_id", CLIENT), ("redirect_uri", CALLBACK),
            ("scope", "openid profile email offline_access"), ("state", &state), ("code_challenge", &challenge),
            ("code_challenge_method", "S256"), ("id_token_add_organizations", "true"),
            ("codex_cli_simplified_flow", "true"), ("originator", "dashhands")]
            .iter().map(|(k, v)| format!("{k}={}", escape(v))).collect();
        let server = TcpListener::bind("127.0.0.1:1455")?;
        server.set_nonblocking(true)?;
        browser(&format!("{ISSUER}/oauth/authorize?{}", query.join("&")))?;
        let end = Instant::now() + Duration::from_secs(180);
        let code = loop {
            if Instant::now() > end { return Err("sign-in timed out".into()) }
            let Ok((mut socket, _)) = server.accept() else { std::thread::sleep(Duration::from_millis(100)); continue };
            socket.set_nonblocking(false)?;
            socket.set_read_timeout(Some(Duration::from_secs(3)))?;
            let mut line = String::new();
            if BufReader::new((&socket).take(16384)).read_line(&mut line).is_err() { continue }
            let query = line.strip_prefix("GET /auth/callback?").and_then(|l| l.split(' ').next());
            let Some(query) = query.filter(|q| field(q, "state").as_deref() == Some(&state)) else { continue };
            let code = field(query, "code").filter(|c| !c.is_empty());
            let text = if code.is_some() { "로그인했습니다. 이 창을 닫아도 됩니다." } else { "로그인을 취소했습니다." };
            let status = home.map_or("200 OK".into(), |home| format!("302 Found\r\nLocation: {home}"));
            let _ = write!(socket, "HTTP/1.1 {status}\r\nContent-Type: text/plain; charset=utf-8\r\nCache-Control: no-store\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{text}", text.len());
            break code.ok_or("sign-in was cancelled")?;
        };
        returned();
        Login::exchange(&[("grant_type", "authorization_code"), ("code", &code), ("redirect_uri", CALLBACK),
            ("code_verifier", &verifier)], None)
    }

    pub fn refreshed(&self) -> Result<Login> {
        Login::exchange(&[("grant_type", "refresh_token"), ("refresh_token", &self.refresh)], Some(self))
    }

    pub fn fresh(&self) -> bool { self.expires > now() + 60 }

    fn exchange(fields: &[(&str, &str)], old: Option<&Login>) -> Result<Login> {
        let mut answer = crate::agent().post(format!("{ISSUER}/oauth/token"))
            .send_form(fields.iter().copied().chain([("client_id", CLIENT)]))?;
        // The body can hold secrets, so an error carries only the status.
        if answer.status() != 200 { return Err(format!("sign-in failed with HTTP {}", answer.status().as_u16()).into()) }
        let body: Value = answer.body_mut().read_json()?;
        let token = body["access_token"].as_str().ok_or("no access token")?.to_string();
        Ok(Login {
            account: body["id_token"].as_str().and_then(account).or_else(|| account(&token)).or_else(|| old?.account.clone()),
            refresh: body["refresh_token"].as_str().map(Into::into).or(old.map(|o| o.refresh.clone())).ok_or("no refresh token")?,
            expires: now() + body["expires_in"].as_u64().unwrap_or(3600),
            token,
        })
    }

    /// Holds secrets. Encrypt before storing.
    pub fn save(&self) -> Vec<u8> {
        json!({"token": self.token, "account": self.account, "refresh": self.refresh, "expires": self.expires}).to_string().into_bytes()
    }

    pub fn load(bytes: &[u8]) -> Option<Login> {
        let v: Value = serde_json::from_slice(bytes).ok()?;
        Some(Login { token: v["token"].as_str()?.into(), account: v["account"].as_str().map(Into::into),
            refresh: v["refresh"].as_str()?.into(), expires: v["expires"].as_u64()? })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn query() {
        assert_eq!(escape("a b/ä"), "a%20b%2F%C3%A4");
        assert_eq!(field("x=1&code=a%2Fb+c&state=s", "code").unwrap(), "a/b c");
        assert_eq!(unescape("%zz%"), "%zz%");
    }
    #[test] fn workspace() {
        let jwt = |id: &str| format!("h.{}.s", B64.encode(json!({"https://api.openai.com/auth": {"chatgpt_account_id": id}}).to_string()));
        assert_eq!(account(&jwt("ab-1_2")).unwrap(), "ab-1_2");
        assert_eq!(account(&jwt("a\r\nb")), None);
        assert_eq!(account("nonsense"), None);
    }
}
