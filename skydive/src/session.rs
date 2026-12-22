//! One session: offer, connection, and the messages on its data channel.

use crate::{Error, Result, login::Login, picture};
use serde_json::{Value, json};
use std::{collections::VecDeque, io::ErrorKind, net::UdpSocket, time::{Duration, Instant}};
use str0m::{Candidate, Event, Input, Output, Rtc, change::SdpAnswer, channel::ChannelConfig,
    format::Codec, media::{Direction, Frequency, MediaKind, MediaTime}, net::{Protocol, Receive}};

pub struct Options<'a> {
    pub login: &'a Login,
    /// "low", "medium" or "high".
    pub effort: &'a str,
    /// What the session is told to do. Empty when a person speaks to it.
    pub task: &'a str,
    /// What it should know about the screen beforehand.
    pub guide: &'a str,
}

/// What a session needs from its surroundings.
pub trait Screen {
    /// The next H.264 picture (Annex B), if one is ready. Not called before the session is live.
    fn picture(&mut self) -> Option<Vec<u8>>;
    /// The last picture went out with this time.
    fn sent(&mut self, _stamp: u64) {}
    /// The other end needs a complete picture.
    fn refresh(&mut self) {}
    /// The next 20 ms of speech (Opus, 48 kHz), if there are any.
    fn sound(&mut self) -> Option<Vec<u8>> { None }
    /// The session is ready for instructions.
    fn live(&mut self) {}
    /// Carries out one command that was based on the picture sent at `stamp`.
    fn act(&mut self, command: &Value, stamp: Option<u64>) -> Outcome;
    fn say(&mut self, _text: &str) {}
    /// True ends the session.
    fn done(&mut self) -> bool;
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Outcome {
    Done, Skipped, Invalid,
    /// Done, but the next command has to wait.
    Wait(Duration),
    /// Not done. Ask again after this time.
    Later(Duration),
}

fn id() -> String {
    let mut b = rand::random::<[u8; 16]>();
    b[6] = b[6] & 0x0f | 0x40;
    b[8] = b[8] & 0x3f | 0x80;
    let hex: String = b.iter().map(|b| format!("{b:02x}")).collect();
    format!("{}-{}-{}-{}-{}", &hex[..8], &hex[8..12], &hex[12..16], &hex[16..20], &hex[20..])
}

fn offer(sdp: &str, effort: &str) -> Value {
    json!({
        "session": {"type": "skydive", "input": [], "computer": {
            // Offers for "android" are not accepted yet, so commands arrive in the desktop format.
            "platform": "macos", "reasoning_effort": effort, "command_extensions": ["hangup"],
            "timing": {"sleep_mode": "relative", "client_monotonic": true, "client_action_freshness": true},
            "keyboard": {"keys": [], "symbolic_hotkeys": []}, "drawing": {"supported": []}, "previews": []}},
        "transport": {"type": "webrtc", "dcid": 0, "sdp": sdp},
    })
}

fn signal(login: &Login, body: &Value) -> Result<(String, String)> {
    let mut request = crate::agent().post("https://chatgpt.com/realtime/sd").header("Authorization", format!("Bearer {}", login.token));
    if let Some(account) = &login.account { request = request.header("ChatGPT-Account-Id", account) }
    let mut answer = request.send_json(body)?;
    let status = answer.status().as_u16();
    if !(200..300).contains(&status) {
        let detail: Value = answer.body_mut().read_json().unwrap_or_default();
        let code = ["code", "type"].iter().find_map(|k| detail["error"][k].as_str()).unwrap_or("");
        let code: String = code.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '_').take(64).collect();
        return Err(format!("Skydive answered HTTP {status} {code}").trim().into());
    }
    let answer: Value = answer.body_mut().read_json()?;
    match (answer["session"]["id"].as_str(), answer["transport"]["sdp"].as_str()) {
        (Some(id), Some(sdp)) if sdp.starts_with("v=0") => Ok((id.into(), sdp.into())),
        _ => Err("unexpected answer".into()),
    }
}

type Ready = (String, Value, Option<u64>);

/// Follows the messages of one session. Kept apart from the network so that it can be tested.
#[derive(Default)]
struct Talk<'a> {
    id: String, task: &'a str, guide: &'a str, live: bool, over: bool, asked: Option<String>, batch: Option<u64>, checking: Option<String>,
    stamps: Vec<(String, u64)>, ready: VecDeque<Ready>, pause: Option<Instant>,
}

fn result(name: &str, outcome: Outcome) -> Value {
    let mut result = json!({"command_id": name, "status": match outcome { Outcome::Skipped => "skipped", Outcome::Invalid => "failed", _ => "succeeded" }});
    match outcome { Outcome::Skipped => result["code"] = "stale_context".into(), Outcome::Invalid => result["code"] = "invalid_command".into(), _ => {} }
    json!({"type": "computer.command.results", "results": [result], "held_modifiers": [], "event_id": id()})
}

impl Talk<'_> {
    /// Returns the replies.
    fn hear(&mut self, text: &str, screen: &mut dyn Screen) -> Result<Vec<Value>> {
        let event: Value = serde_json::from_str(text)?;
        let mut replies = Vec::new();
        let say = |text: &str, event: String| json!({"type": "input.text.append", "source": "typed", "text": text, "event_id": event, "submission_id": id()});
        match event["type"].as_str().unwrap_or("") {
            "session.created" => {
                if self.live || self.asked.is_some() || event["session"]["id"] != *self.id { return Err("session mismatch".into()) }
                if self.task.is_empty() {
                    self.live = true;
                    if !self.guide.is_empty() { replies.push(say(self.guide, id())) }
                    screen.live();
                } else {
                    let ask = id();
                    replies.push(say(&format!("{}\n{}", self.guide, self.task), ask.clone()));
                    self.asked = Some(ask);
                }
            }
            "input.accepted" => if !self.live && self.asked.is_some() && event["client_event_id"].as_str() == self.asked.as_deref() { self.live = true; screen.live() },
            "computer.safety.started" => {
                self.checking = Some(event["check_id"].as_str().unwrap_or("").into());
                replies.extend(self.ready.drain(..).map(|(name, ..)| result(&name, Outcome::Skipped)));
            }
            "computer.safety.finished" => {
                if event["outcome"] != "allowed" || self.checking.take().as_deref() != event["check_id"].as_str() {
                    return Err("stopped by a safety check".into());
                }
            }
            "computer.commands" => {
                if self.checking.is_some() || !self.live { return Err("command at the wrong time".into()) }
                let batch = event["batch_seq"].as_u64().ok_or("no batch number")?;
                if self.batch.is_some_and(|b| batch != b + 1) { return Err("a batch is missing".into()) }
                self.batch = Some(batch);
                for update in event["updates"].as_array().ok_or("no updates")? {
                    let name = update["command_id"].as_str().ok_or("no command id")?;
                    let stamp = update["input_video_capture_ntp_ms"].as_u64();
                    let known = self.stamps.iter().position(|(n, _)| n == name);
                    // Everything before "ready" is a preview and must not touch the screen.
                    match update["op"].as_str() {
                        Some("begin") => if let (Some(s), None) = (stamp, known) { self.stamps.push((name.into(), s)) },
                        Some("cancelled") => { known.map(|k| self.stamps.swap_remove(k)); }
                        Some("ready") => {
                            let stamp = stamp.or(known.map(|k| self.stamps.swap_remove(k).1));
                            // Stopping never waits behind other commands.
                            match update["command"]["type"].as_str() {
                                Some(kind @ ("computer.stop" | "computer.hangup")) => {
                                    replies.extend(self.ready.drain(..).map(|(name, ..)| result(&name, Outcome::Skipped)));
                                    replies.push(result(name, Outcome::Done));
                                    // Someone who speaks may go on after an answer.
                                    if kind == "computer.hangup" || !self.task.is_empty() { self.over = true; return Ok(replies) }
                                }
                                _ => self.ready.push_back((name.into(), update["command"].clone(), stamp)),
                            }
                        }
                        _ => {}
                    }
                }
            }
            "computer.label.updated" => {
                let label = &event["label"];
                if let Some(text) = label["text"].as_str().or(label.as_str()).or(event["text"].as_str()) { screen.say(text) }
            }
            "tool.call" => replies.push(json!({"type": "tool.result.submit", "call_id": event["call_id"], "status": "failed", "output": "No tools here.", "event_id": id()})),
            "closed" => self.over = true,
            "error" => {
                let code: String = event["error"]["code"].as_str().unwrap_or("unknown").chars().take(64).collect();
                return Err(format!("Skydive error: {code}").into());
            }
            _ => {}
        }
        Ok(replies)
    }

    /// Carries out the next command, if it is time for it.
    fn work(&mut self, screen: &mut dyn Screen) -> Option<Value> {
        if self.checking.is_some() || self.pause.is_some_and(|p| Instant::now() < p) { return None }
        let (name, command, stamp) = self.ready.pop_front()?;
        let outcome = if command["type"] == "computer.label" { command["text"].as_str().map(|t| screen.say(t)); Outcome::Done } else { screen.act(&command, stamp) };
        self.pause = match outcome { Outcome::Wait(time) | Outcome::Later(time) => Some(Instant::now() + time), _ => None };
        if let Outcome::Later(_) = outcome { self.ready.push_front((name, command, stamp)); return None }
        Some(result(&name, outcome))
    }
}

/// Runs a session until it ends, which is ten minutes at most.
pub fn run(options: Options, screen: &mut dyn Screen) -> Result<()> {
    // Connecting a UDP socket sends nothing. It only tells which local address leads out.
    let probe = UdpSocket::bind("0.0.0.0:0")?;
    probe.connect("1.1.1.1:443")?;
    let socket = UdpSocket::bind((probe.local_addr()?.ip(), 0))?;
    let here = socket.local_addr()?;

    let mut rtc = Rtc::builder().clear_codecs().enable_opus(true, false).enable_h264(true).build(Instant::now());
    rtc.add_local_candidate(Candidate::host(here, "udp")?);
    let mut change = rtc.sdp_api();
    let audio = change.add_media(MediaKind::Audio, Direction::SendOnly, None, None, None);
    let video = change.add_media(MediaKind::Video, Direction::SendOnly, None, None, None);
    let channel = change.add_channel_with_config(ChannelConfig { negotiated: Some(0), ..Default::default() });
    let (sdp, pending) = change.apply().ok_or("no offer")?;
    let (id, answer) = signal(options.login, &offer(&sdp.to_sdp_string(), options.effort))?;
    rtc.sdp_api().accept_answer(pending, SdpAnswer::from_sdp_string(&answer)?)?;

    let mut talk = Talk { id, task: options.task, guide: options.guide, ..Default::default() };
    let (start, mut clock, mut buffer) = (Instant::now(), picture::Clock::default(), vec![0; 2000]);
    let (mut over, mut spoken) = (false, 0u64);
    loop {
        if screen.done() && !over {
            if let Some(mut c) = rtc.channel(channel) { let _ = c.write(false, json!({"type": "session.close", "event_id": self::id()}).to_string().as_bytes()); }
            over = true;
        }
        if !talk.live && start.elapsed() > Duration::from_secs(15) { return Err("could not connect in time".into()) }
        if start.elapsed() > Duration::from_secs(600) { return Ok(()) }
        if talk.live && !over && let Some(data) = screen.picture() {
            let (ms, elapsed) = clock.next();
            if let (Some(data), Some(writer)) = (picture::stamp(&data, ms, elapsed), rtc.writer(video)) {
                let kind = writer.payload_params().find(|p| p.spec().codec == Codec::H264 && p.spec().format.packetization_mode == Some(1)).map(|p| p.pt());
                writer.write(kind.ok_or("H.264 was refused")?, Instant::now(), MediaTime::from_90khz(elapsed * 9 / 100), data)?;
                screen.sent(ms);
            }
        }
        while let Some(sound) = screen.sound() {
            spoken += 960;
            if let Some(writer) = rtc.writer(audio).filter(|_| talk.live) {
                let kind = writer.payload_params().find(|p| p.spec().codec == Codec::Opus).map(|p| p.pt()).ok_or("Opus was refused")?;
                writer.write(kind, Instant::now(), MediaTime::new(spoken, Frequency::FORTY_EIGHT_KHZ), sound)?;
            }
        }
        if let Some(reply) = talk.work(screen) { rtc.channel(channel).ok_or("channel closed")?.write(false, reply.to_string().as_bytes())?; }
        let next = loop {
            match rtc.poll_output()? {
                Output::Timeout(at) => break at,
                Output::Transmit(packet) => { socket.send_to(&packet.contents, packet.destination)?; }
                Output::Event(Event::ChannelData(data)) => {
                    let replies = talk.hear(std::str::from_utf8(&data.data)?, screen)?;
                    for reply in replies { rtc.channel(channel).ok_or("channel closed")?.write(false, reply.to_string().as_bytes())?; }
                    over |= talk.over;
                }
                Output::Event(Event::ChannelClose(_) | Event::Closed) => return Ok(()),
                Output::Event(Event::KeyframeRequest(_)) => screen.refresh(),
                Output::Event(_) => {}
            }
        };
        if over { rtc.disconnect(); return Ok(()) }
        if !rtc.is_alive() { return Err(Error::from("connection lost")) }
        let wait = next.saturating_duration_since(Instant::now()).clamp(Duration::from_millis(1), Duration::from_millis(15));
        socket.set_read_timeout(Some(wait))?;
        match socket.recv_from(&mut buffer) {
            Ok((n, source)) => {
                if let Ok(contents) = buffer[..n].try_into() {
                    rtc.handle_input(Input::Receive(Instant::now(), Receive { proto: Protocol::Udp, source, destination: here, contents }))?;
                }
            }
            // Windows reports an unreachable peer on the next read.
            Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut | ErrorKind::ConnectionReset) => {}
            Err(e) => return Err(e.into()),
        }
        rtc.handle_input(Input::Timeout(Instant::now()))?;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[derive(Default)] struct Log(Vec<(String, Option<u64>)>);
    impl Screen for Log {
        fn picture(&mut self) -> Option<Vec<u8>> { None }
        fn act(&mut self, c: &Value, stamp: Option<u64>) -> Outcome {
            self.0.push((c["type"].as_str().unwrap().into(), stamp));
            match c["type"].as_str() { Some("bad") => Outcome::Invalid, Some("sleep") => Outcome::Wait(Duration::from_secs(9)), _ => Outcome::Done }
        }
        fn done(&mut self) -> bool { false }
    }
    fn live(log: &mut Log) -> Talk<'static> {
        let mut talk = Talk { id: "s".into(), task: "go", ..Default::default() };
        let replies = talk.hear(r#"{"type":"session.created","session":{"id":"s"}}"#, log).unwrap();
        assert_eq!(replies[0]["text"], "\ngo");
        assert!(!talk.live);
        talk.hear(&json!({"type": "input.accepted", "client_event_id": replies[0]["event_id"]}).to_string(), log).unwrap();
        assert!(talk.live);
        talk
    }
    fn statuses(replies: &[Value]) -> Vec<&str> { replies.iter().map(|r| r["results"][0]["status"].as_str().unwrap()).collect() }
    #[test] fn only_ready_commands_act() {
        let mut log = Log::default();
        let mut talk = live(&mut log);
        assert!(talk.hear(&json!({"type": "computer.commands", "batch_seq": 0, "updates": [
            {"op": "begin", "command_id": "a", "command_type": "computer.click", "input_video_capture_ntp_ms": 7},
            {"op": "begin", "command_id": "b", "input_video_capture_ntp_ms": 8}, {"op": "cancelled", "command_id": "b"},
            {"op": "ready", "command_id": "a", "command": {"type": "computer.click", "button": "left"}},
            {"op": "ready", "command_id": "c", "command": {"type": "bad"}},
            {"op": "ready", "command_id": "d", "command": {"type": "sleep"}},
            {"op": "ready", "command_id": "e", "command": {"type": "computer.click"}}]}).to_string(), &mut log).unwrap().is_empty());
        let mut replies = Vec::new();
        for _ in 0..5 { replies.extend(talk.work(&mut log)) }
        assert_eq!(log.0, [("computer.click".into(), Some(7)), ("bad".into(), None), ("sleep".into(), None)]);
        assert_eq!(statuses(&replies), ["succeeded", "failed", "succeeded"]);
        let replies = talk.hear(&json!({"type": "computer.commands", "batch_seq": 1, "updates": [
            {"op": "ready", "command_id": "f", "command": {"type": "computer.stop"}}]}).to_string(), &mut log).unwrap();
        assert_eq!(statuses(&replies), ["skipped", "succeeded"]);
        assert!(talk.over);
    }
    #[test] fn speech_goes_on_after_an_answer() {
        let mut log = Log::default();
        let mut talk = Talk { id: "s".into(), guide: "about", ..Default::default() };
        assert_eq!(talk.hear(r#"{"type":"session.created","session":{"id":"s"}}"#, &mut log).unwrap()[0]["text"], "about");
        assert!(talk.live);
        for (n, kind, over) in [(0, "computer.stop", false), (1, "computer.hangup", true)] {
            talk.hear(&json!({"type": "computer.commands", "batch_seq": n, "updates": [{"op": "ready", "command_id": "x", "command": {"type": kind}}]}).to_string(), &mut log).unwrap();
            assert_eq!(talk.over, over);
        }
    }
    #[test] fn refuses_gaps_and_checks() {
        let mut log = Log::default();
        let batch = |n: u64| json!({"type": "computer.commands", "batch_seq": n, "updates": []}).to_string();
        let mut talk = live(&mut log);
        talk.hear(&batch(4), &mut log).unwrap();
        assert!(talk.hear(&batch(6), &mut log).is_err());
        let mut talk = live(&mut log);
        talk.hear(r#"{"type":"computer.safety.started","check_id":"k"}"#, &mut log).unwrap();
        assert!(talk.hear(&batch(0), &mut log).is_err());
        assert!(talk.hear(r#"{"type":"computer.safety.finished","check_id":"k","outcome":"blocked"}"#, &mut log).is_err());
    }
}
