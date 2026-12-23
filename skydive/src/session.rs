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
    /// One Opus frame was accepted by the local WebRTC writer.
    fn audio_sent(&mut self) {}
    /// The session is ready for instructions.
    fn live(&mut self) {}
    /// Carries out one command that was based on the picture sent at `stamp`.
    fn act(&mut self, command: &Value, stamp: Option<u64>) -> Outcome;
    /// Cancel any in-progress touch before discarding its queued continuation.
    fn interrupt(&mut self) {}
    /// A typed task's destination was independently verified on the device.
    fn confirmed(&self) -> bool { false }
    /// A user has submitted another request while this one is finishing.
    fn has_followup(&self) -> bool { false }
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
    stamps: Vec<(String, u64)>, ready: VecDeque<Ready>, pause: Option<Instant>, retrying: bool,
    after_action: Option<Instant>,
}

fn result(name: &str, outcome: Outcome) -> Value {
    let mut result = json!({"command_id": name, "status": match outcome { Outcome::Skipped => "skipped", Outcome::Invalid => "failed", _ => "succeeded" }});
    match outcome { Outcome::Skipped => result["code"] = "stale_context".into(), Outcome::Invalid => result["code"] = "invalid_command".into(), _ => {} }
    json!({"type": "computer.command.results", "results": [result], "held_modifiers": [], "event_id": id()})
}

impl Talk<'_> {
    // Silence is not proof of success. Only bound the wait after a completed
    // typed input; voice conversations and pending work have their own limits.
    fn awaiting_completion(&self, now: Instant) -> bool {
        !self.task.is_empty() && self.live && !self.over && self.checking.is_none()
            && self.ready.is_empty() && self.stamps.is_empty() && !self.retrying
            && self.pause.is_none_or(|p| now >= p)
            && self.after_action.is_some()
    }
    fn stalled(&self, now: Instant) -> bool {
        self.waited(now, Duration::from_secs(15))
    }
    fn waited(&self, now: Instant, duration: Duration) -> bool {
        self.awaiting_completion(now) && self.after_action.is_some_and(|at| now.saturating_duration_since(at) >= duration)
    }

    fn interrupt(&mut self, screen: &mut dyn Screen, replies: &mut Vec<Value>) {
        screen.interrupt();
        self.pause = None;
        self.retrying = false;
        replies.extend(self.ready.drain(..).map(|(name, ..)| result(&name, Outcome::Skipped)));
    }

    /// Returns the replies.
    fn hear(&mut self, text: &str, screen: &mut dyn Screen) -> Result<Vec<Value>> {
        // Cancellation can race session.created in the same transport poll.
        if self.over || screen.done() { return Ok(Vec::new()) }
        let event: Value = serde_json::from_str(text)?;
        if self.after_action.is_some() && matches!(event["type"].as_str(),
            Some("computer.commands" | "computer.label.updated" | "computer.safety.finished")) {
            self.after_action = Some(Instant::now());
        }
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
                self.interrupt(screen, &mut replies);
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
                        Some("cancelled") => {
                            known.map(|k| self.stamps.swap_remove(k));
                            if let Some(index) = self.ready.iter().position(|r| r.0 == name) {
                                if index == 0 && self.retrying {
                                    screen.interrupt();
                                    self.pause = None;
                                    self.retrying = false;
                                }
                                self.ready.remove(index);
                            }
                        }
                        Some("ready") => {
                            let stamp = stamp.or(known.map(|k| self.stamps.swap_remove(k).1));
                            // Stopping never waits behind other commands.
                            match update["command"]["type"].as_str() {
                                Some(kind @ ("computer.stop" | "computer.hangup")) => {
                                    self.interrupt(screen, &mut replies);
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
        self.retrying = matches!(outcome, Outcome::Later(_));
        if !self.task.is_empty() && (self.after_action.is_some() ||
            (outcome == Outcome::Done && matches!(command["type"].as_str(),
                Some("computer.click" | "computer.press" | "computer.release" | "computer.scroll" | "computer.hotkey")))) {
            self.after_action = Some(self.pause.unwrap_or_else(Instant::now));
        }
        if self.retrying { self.ready.push_front((name, command, stamp)); return None }
        Some(result(&name, outcome))
    }
}

fn audio_direction(voice: bool) -> Direction {
    if voice { Direction::SendRecv } else { Direction::SendOnly }
}

/// Negotiated media transport, before the first user command.
pub struct Connection {
    rtc: Rtc, socket: UdpSocket, id: String, channel: str0m::channel::ChannelId,
    audio: str0m::media::Mid, video: str0m::media::Mid,
}

/// Negotiate without sending instructions, audio or pictures. The screen can open in parallel.
pub fn prepare(login: &Login, effort: &str, voice: bool) -> Result<Connection> {
    // Connecting a UDP socket sends nothing. It only tells which local address leads out.
    let probe = UdpSocket::bind("0.0.0.0:0")?;
    probe.connect("1.1.1.1:443")?;
    let socket = UdpSocket::bind((probe.local_addr()?.ip(), 0))?;
    let here = socket.local_addr()?;

    let mut rtc = Rtc::builder().clear_codecs().enable_opus(true, false).enable_h264(true).build(Instant::now());
    rtc.add_local_candidate(Candidate::host(here, "udp")?);
    let mut change = rtc.sdp_api();
    let audio = change.add_media(MediaKind::Audio, audio_direction(voice), None, None, None);
    let video = change.add_media(MediaKind::Video, Direction::SendOnly, None, None, None);
    let channel = change.add_channel_with_config(ChannelConfig { negotiated: Some(0), ..Default::default() });
    let (sdp, pending) = change.apply().ok_or("no offer")?;
    let (id, answer) = signal(login, &offer(&sdp.to_sdp_string(), effort))?;
    rtc.sdp_api().accept_answer(pending, SdpAnswer::from_sdp_string(&answer)?)?;
    Ok(Connection { rtc, socket, id, channel, audio, video })
}

pub fn run(options: Options, screen: &mut dyn Screen) -> Result<()> {
    let connection = prepare(options.login, options.effort, options.task.is_empty())?;
    run_prepared(connection, options.task, options.guide, screen)
}

pub fn run_prepared(connection: Connection, task: &str, guide: &str, screen: &mut dyn Screen) -> Result<()> {
    let Connection { mut rtc, socket, id, channel, audio, video } = connection;
    let here = socket.local_addr()?;
    let mut talk = Talk { id, task, guide, ..Default::default() };
    let mut previous_wait = Duration::ZERO;
    let (start, mut clock, mut buffer) = (Instant::now(), picture::Clock::default(), vec![0; 2000]);
    let (mut over, mut spoken) = (false, 0u64);
    loop {
        let now = Instant::now();
        let confirmed = talk.awaiting_completion(now) && screen.confirmed();
        let followup = !confirmed && talk.waited(now,Duration::from_secs(5)) && screen.has_followup();
        let stalled = !confirmed && talk.stalled(now);
        if (screen.done() || confirmed || stalled || followup) && !over {
            if let Some(mut c) = rtc.channel(channel) { let _ = c.write(false, json!({"type": "session.close", "event_id": self::id()}).to_string().as_bytes()); }
            over = true;
        }
        if !talk.live && start.elapsed() > Duration::from_secs(15) { return Err("could not connect in time".into()) }
        if start.elapsed() > Duration::from_secs(600) { return Ok(()) }
        if talk.live && !over && let Some(data) = screen.picture() {
            let (ms, elapsed) = clock.next();
            if let (Some(data), Some(writer)) = (picture::stamp_owned(data, ms, elapsed), rtc.writer(video)) {
                let kind = writer.payload_params().find(|p| p.spec().codec == Codec::H264 && p.spec().format.packetization_mode == Some(1)).map(|p| p.pt());
                writer.write(kind.ok_or("H.264 was refused")?, Instant::now(), MediaTime::from_90khz(elapsed * 9 / 100), data)?;
                screen.sent(ms);
            }
        }
        if talk.live && !over && let Some(writer) = rtc.writer(audio) && let Some(sound) = screen.sound() {
            let kind = writer.payload_params().find(|p| p.spec().codec == Codec::Opus).map(|p| p.pt()).ok_or("Opus was refused")?;
            writer.write(kind, Instant::now(), MediaTime::new(spoken, Frequency::FORTY_EIGHT_KHZ), sound)?;
            spoken += 960;
            screen.audio_sent();
        }
        if !over && let Some(reply) = talk.work(screen) { rtc.channel(channel).ok_or("channel closed")?.write(false, reply.to_string().as_bytes())?; }
        let next = loop {
            match rtc.poll_output()? {
                Output::Timeout(at) => break at,
                Output::Transmit(packet) => { socket.send_to(&packet.contents, packet.destination)?; }
                Output::Event(Event::ChannelData(data)) if !over => {
                    let replies = talk.hear(std::str::from_utf8(&data.data)?, screen)?;
                    for reply in replies { rtc.channel(channel).ok_or("channel closed")?.write(false, reply.to_string().as_bytes())?; }
                    over |= talk.over;
                }
                Output::Event(Event::ChannelClose(_) | Event::Closed) => return Ok(()),
                Output::Event(Event::KeyframeRequest(_)) => screen.refresh(),
                Output::Event(_) => {}
            }
        };
        if over {
            rtc.disconnect();
            if followup { return Err("완료 응답이 없어 다음 요청으로 넘어갑니다.".into()) }
            if stalled { return Err("조작 후 15초 동안 AI의 완료 응답이 없었습니다.".into()) }
            return Ok(())
        }
        if !rtc.is_alive() { return Err(Error::from("connection lost")) }
        let deadline = talk.pause.filter(|_| !talk.ready.is_empty()).map_or(next, |at| at.min(next));
        let wait = deadline.saturating_duration_since(Instant::now()).clamp(Duration::from_millis(1), Duration::from_millis(15));
        if wait != previous_wait {
            socket.set_read_timeout(Some(wait))?;
            previous_wait = wait;
        }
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
    #[derive(Default)] struct Log(Vec<(String, Option<u64>)>, bool);
    impl Screen for Log {
        fn picture(&mut self) -> Option<Vec<u8>> { None }
        fn act(&mut self, c: &Value, stamp: Option<u64>) -> Outcome {
            self.0.push((c["type"].as_str().unwrap().into(), stamp));
            match c["type"].as_str() { Some("bad") => Outcome::Invalid, Some("sleep") => Outcome::Wait(Duration::from_secs(9)), Some("press") => Outcome::Later(Duration::from_millis(600)), _ => Outcome::Done }
        }
        fn interrupt(&mut self) { self.0.push(("cancel".into(), None)); }
        fn done(&mut self) -> bool { self.1 }
    }
    #[test] fn cancelled_before_session_created_never_submits_task() {
        let mut screen = Log(vec![], true);
        let mut talk = Talk { id: "s".into(), task: "go", ..Default::default() };
        let replies = talk.hear(r#"{"type":"session.created","session":{"id":"s"}}"#, &mut screen).unwrap();
        assert!(replies.is_empty() && talk.asked.is_none() && !talk.live);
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
    #[test] fn typed_timeout_requires_finished_input_and_no_pending_work() {
        let mut log = Log::default();
        let mut talk = live(&mut log);
        assert!(!talk.stalled(Instant::now() + Duration::from_secs(90)));
        talk.ready.push_back(("click".into(), json!({"type": "computer.click"}), Some(1)));
        talk.work(&mut log).unwrap();
        let at = talk.after_action.unwrap();
        let late = at + Duration::from_secs(15);
        assert!(talk.awaiting_completion(at));
        assert!(!talk.waited(at + Duration::from_secs(4),Duration::from_secs(5)));
        assert!(talk.waited(at + Duration::from_secs(5),Duration::from_secs(5)));
        assert!(!talk.stalled(at + Duration::from_secs(14)));
        assert!(talk.stalled(late));
        talk.pause = Some(late + Duration::from_secs(1));
        assert!(!talk.stalled(late));
        talk.pause = None;
        talk.checking = Some("check".into());
        assert!(!talk.awaiting_completion(late));
        assert!(!talk.stalled(late));
        talk.checking = None;
        talk.stamps.push(("next".into(), 2));
        assert!(!talk.stalled(late));
        talk.stamps.clear();
        talk.ready.push_back(("next".into(), json!({"type": "computer.click"}), Some(2)));
        assert!(!talk.stalled(late));
        talk.ready.clear();
        talk.task = "";
        assert!(!talk.awaiting_completion(late));
        assert!(!talk.stalled(late));
    }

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
    #[test] fn a_pending_touch_is_cancelled_before_the_queue_is_dropped() {
        for event in [
            json!({"type":"computer.safety.started","check_id":"test"}),
            json!({"type":"computer.commands","batch_seq":1,"updates":[{"op":"ready","command_id":"b","command":{"type":"computer.stop"}}]}),
            json!({"type":"computer.commands","batch_seq":1,"updates":[{"op":"cancelled","command_id":"a"}]}),
        ] {
            let mut log = Log::default();
            let mut talk = live(&mut log);
            talk.ready.push_back(("a".into(), json!({"type":"press"}), Some(7)));
            assert!(talk.work(&mut log).is_none());
            assert!(talk.pause.is_some());
            talk.hear(&event.to_string(), &mut log).unwrap();
            assert!(talk.ready.is_empty() && talk.pause.is_none());
            assert_eq!(log.0, [("press".into(), Some(7)), ("cancel".into(), None)]);
        }
    }
    #[test] fn cancelling_the_next_command_preserves_a_completed_wait() {
        let mut log = Log::default();
        let mut talk = live(&mut log);
        talk.ready.push_back(("a".into(), json!({"type":"sleep"}), None));
        talk.ready.push_back(("b".into(), json!({"type":"press"}), Some(7)));
        assert!(talk.work(&mut log).is_some());
        let pause = talk.pause;
        talk.hear(r#"{"type":"computer.commands","batch_seq":1,"updates":[{"op":"cancelled","command_id":"b"}]}"#, &mut log).unwrap();
        assert!(talk.ready.is_empty());
        assert_eq!(talk.pause, pause);
        assert_eq!(log.0, [("sleep".into(), None)]);
    }
    #[test] fn voice_uses_duplex_audio_only_for_spoken_tasks() {
        assert_eq!(audio_direction(true), Direction::SendRecv);
        assert_eq!(audio_direction(false), Direction::SendOnly);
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
