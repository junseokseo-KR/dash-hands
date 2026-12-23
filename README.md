# dash-hands

Hands is an experimental AI assistant that runs on your phone. It reads the Android Auto screen and controls apps in response to your instructions. The wireless Android Auto receiver in the car displays the interface and handles touch input. Install the APK on your phone.

## Wake word “핸즈” (Hands) · Experimental

No voice enrollment is required. On your phone, open **“핸즈” 음성 호출** (Wake Hands by voice). Your steering wheel and media button settings stay in effect.

| Mode | Behavior |
| --- | --- |
| **끄기** (Off, default) | Hands keeps the microphone closed for wake word detection. |
| **시험** (Test) | While Android Auto is connected, the phone shows a detection count. Saying the wake word does not start an AI session. |
| **켜기** (On) | Hands checks the Android Auto connection and your ChatGPT sign-in before listening. Say “핸즈” (Hands), wait for **말씀하세요** (Speak now) on the car display, then give your command. |

Try Test mode first while parked. Continuous microphone processing can increase battery use. The short wake word can also trigger on music or other people’s speech. Hands neither stores standby audio nor sends it to the AI.

In On mode, the phone transcribes one spoken Korean sentence after the wake word. Hands sends the transcript and car screen to the AI. Audio from wake word sessions stays on the phone. Sessions started with the voice button or steering wheel button still stream audio over WebRTC. Accidental triggers follow the same rules, so turn off wake word detection when you don’t need it.

Detection pauses during AI sessions. Hands skips the command if you stay silent for about 12 seconds after activation or don’t finish your sentence within 25 seconds. It checks Android Auto status about every 2 seconds while connected and every 8 seconds while disconnected. If it detects a disconnect or the Android Auto phone call screen, it stops listening and ends any session started by the wake word. The privileged helper process must be running.

The APK bundles the Korean [ko-kws-zipformer-tiny](https://huggingface.co/kairess/ko-kws-zipformer-tiny) model and [sherpa-onnx](https://github.com/k2-fsa/sherpa-onnx/releases/tag/v2.0.4). See [app/kws](app/kws/NOTICE.txt) for sources and licenses. No separate model download is needed.

### Wake word tests · 2026-12-23

On an SM-S916N, Hands detected 4 of 5 synthetic Korean “핸즈” samples when tested as separate files. The APK detected all 5 when the samples were combined into one continuous stream. Neither test triggered on the other 15 words and sentences. The sample was small and used a single synthetic voice, so it cannot establish real-world accuracy.

We tested the earlier WebRTC approach on an 800 × 480 Android Auto Desktop Head Unit (DHU) using a build that replaced microphone input with synthetic speech. Test mode kept AI sessions closed after detection. On mode started a voice session in all three trials. The first packet reached WebRTC 1.31–1.40 seconds after activation. The AI made no clicks in two attempts to return to the dashboard and one attempt to open NAVER Map. We then switched wake word commands to on-device transcription. Human speech and driving noise remain untested.

After adding local Korean transcription, we tested two commands on the same DHU, each following a synthetic “핸즈”. One opened the app list and the other returned to the dashboard. In both cases the AI clicked and the target window appeared. The recognizer misheard some words, and neither run received an AI completion response within 15 seconds of the action.

In a follow-up test, the app list appeared 9.8 seconds after activation and the session ended at 16.5 seconds. The recognizer misheard “앱 목록 열어 줘” (Open the app list) as “대목이 열어 줘” (roughly, “Open the passage”). The app list still opened. This confirms that screen control worked in that trial. Transcription can still be inaccurate. The test build used synthetic speech in place of microphone input and submitted text requests internally.

## Queued commands

**글로 시키기** (Send text command) sends the entire input as a single request. During a task, the button changes to **다음 명령 추가** (Add next command). **줄별 실행** (Run line by line) runs each nonempty line in order. Up to eight commands can wait in the queue. If a new batch won’t fit, Hands rejects the whole batch and keeps the input for editing.

The phone app shows the current command and queue order. **대기 비우기** (Clear queue) leaves the current task running. **중단** (Stop) cancels both the active task and the queue. Each task reads the car screen again when it starts. If another request is queued, Hands advances after 5 seconds without an AI response following an action, provided no action or safety check is pending. Tasks have separate AI conversation histories. Include both the target and the action on every line.

**연속 음성 명령** (Follow-up voice commands) defaults to **한 번만** (Once). With wake word detection enabled, select **연속으로** (Continuous) to listen for another command for about 8 seconds after a successful wake word action. When the follow-up prompt appears, you can skip the wake word. Nearby speech may be interpreted as a command and sent to the AI. Say “그만” (Stop) or tap **중단** (Stop) on the phone to end the sequence. Queued text commands take priority. This setting does not apply to button-activated sessions.

On an 800 × 480 DHU, we submitted three lines of text through the app’s internal request path and added another command 0.3 seconds later. The screen changed four times in about 11.9 seconds, moving from the app list → dashboard → app list → dashboard → app list.

In a follow-up voice test, a single synthetic “핸즈” triggered a return to the dashboard followed by opening the app list. The first request took about 14 seconds from AI connection to the first usable frame. For the second request, the recognizer heard “앱 목록” (app list) as “내 목록” (my list). The AI performed an extra drag after the list opened. The session timed out after 15 seconds without a completion response. Real voices and cabin noise remain untested.

## Performance and diagnostics · 2026-12-23

- Once Hands knows the car screen dimensions, it negotiates the AI connection and initializes the screen in parallel. During a session, it checks the screen layout every 300 ms during interaction and every 1.2 seconds when the layout is stable and input is infrequent. It rechecks stale layouts just before sending input.
- Hands processes clicks and scrolls in steps so audio and video can continue streaming between touch events. The audio queue holds up to 12 packets (240 ms) and drops the oldest packets first if it falls behind.
- **AI 화면 전송** (Screen streaming to AI) lets you cap the stream at 10, 15, or 20 FPS. The default remains 20 FPS. Changes take effect on the next activation. Static screens may produce fewer frames.
- **최근 호출 기록** (Last activation details) shows elapsed time from activation to screen readiness, AI connection, the first audio transmission, and the first action. These times are cumulative. Do not add them together. The first action marks completion of the first input other than cursor movement. The audio drop count covers packets discarded from the local queue.
- **미디어 버튼 추가 호출** (Additional media button shortcut) is off by default. Select Previous track or Next track to add a shortcut alongside the existing Android Auto button. Press the same button briefly twice, releasing it both times within 600 ms of each other. The music app also receives the input. Hands can detect buttons on other devices such as earphones. The app shows the most recent button and the interval between events from that button when they occur within 3 seconds.

We verified video encoding at all three frame rate settings on a 1280 × 720 DHU. We have yet to measure double-press signals in a real car, speech recognition accuracy while driving, or battery consumption.

### Repeated DHU tests · 2026-12-23

Each run started on the dashboard at the default 20 FPS. We submitted the text command “안드로이드 오토 앱 목록을 열어 줘. 목록이 보이면 다른 앱은 열지 말고 바로 종료해.” (Open the Android Auto app list. As soon as the list appears, end the session without opening another app.)

All times start when the app receives the request. Hands detects the app list when the corresponding window appears in the Android Auto layout. This can lag behind what appears on the display.

| Version | Runs | Mean time to first click | Mean time to detect app list | Session duration range |
| --- | ---: | ---: | ---: | ---: |
| First optimization pass | 3 | 2.43 s | 3.30 s | 6.60–65.22 s |
| Improved first frame and session shutdown | 3 | 1.76 s | 2.51 s | 4.34–5.43 s |
| Parallel screen setup and shorter cursor travel | 3 | 1.56 s | 2.07 s | 3.79–9.19 s |
| Reuse of initial window data (current) | 3 | 1.76 s | 2.19 s | 4.42–5.38 s |

The video stream starts at the most recent H.264 keyframe. Last activation details now includes the first usable frame sent, skipped input count, and session end time. Network and AI response times varied, so code changes explain only part of the variation. The current version wakes the phone and prepares the screen in parallel. It refreshes initial window data if it is at least 300 ms old. The mean time to first click still exceeds the 1.5-second target.

Immediately after the first-frame and shutdown changes, one of three attempts to return to the dashboard received no completion response after the screen changed. With the current version, we retested both opening the app list and returning to the dashboard three times each using the same long-form instructions. All six transitions succeeded without timeouts. After a text-driven action, the session times out if the AI stays silent for 15 seconds and no action or safety check is pending.

Hands can confirm completion locally after an AI click for some single-destination Korean text commands, such as “안드로이드 오토 앱 목록을 열어 줘” (Open the Android Auto app list) and “대시보드로 돌아가 줘” (Return to the dashboard). The session must start on the opposite screen. Hands waits for two consecutive observations of the target layout with no pending actions or safety checks. Overlapping windows during a transition do not count. We tested each short command twice. All four runs completed locally in 3.20–3.79 seconds. Compound requests still wait for the AI response. Voice conversations use neither this completion check nor the 15-second timeout.

### Microphone and audio transmission tests · 2026-12-23

We tested an SM-S916N connected to an 800 × 480 DHU without using the phone speaker.

| Test | Observations |
| --- | --- |
| 10-second local phone microphone test | Signal every second, 506 Opus packets generated |
| Live voice session | AI connected at 1.495 s, first microphone signal at 1.802 s, first handoff to WebRTC at 1.844 s |
| At session end | Peak input −36 dBFS, 485 packets handed to WebRTC (9.7 s), 0 local drops, 0 retries |

Last activation details shows the first microphone signal and first WebRTC handoff separately. The input level updates every 200 ms. On a microphone retry, Hands clears old packets and displays a reconnecting status until a new packet reaches WebRTC. The handoff count measures packets accepted by the WebRTC sender on the phone. Server receipt and successful speech recognition require separate checks.

A separate test build replaced the microphone with synthetic Korean speech saying “안드로이드 오토 앱 목록을 열어 줘. 다른 앱은 열지 마.” (Open the Android Auto app list. Don’t open any other app.) In one trial the AI clicked once at 5.58 seconds after activation. At 6.90 seconds we confirmed the dashboard had switched to the app list. No other app opened before the test ended. This test did not measure recognition accuracy with human voices or in-car noise.

## Earlier DHU tests · 2026-12-22

**The AI read the screen and opened an app on the Desktop Head Unit (DHU), the Android Auto emulator for PCs.** Operation in a real vehicle and connection persistence after leaving Wi-Fi remain unverified.

| Area | Result |
| --- | --- |
| Car screen capture | The phone captured a composite 800 × 480 frame containing NAVER Map, the music card, and the bottom bar. |
| Touch input | We opened the app list, switched to another app, and confirmed the screen change in the next frame. |
| Autonomous AI control | Given a text instruction, Skydive navigated from the dashboard → app list → Hands Search. It did not press Search. We stopped the session manually. |
| Voice commands | The home screen has buttons to start and stop voice input. The in-car microphone and voice command execution still need testing in a vehicle. |
| Connection status | The home screen displays the car screen resolution and the privileged helper’s process ID (PID). |
| Steering wheel buttons | Hands supports single, double, and long presses for events routed through Android Auto. Buttons routed only through the car’s factory Bluetooth connection remain unverified. |

## Requirements and permissions

- An ARM64 phone running Android 13 or later, an Android Auto receiver, an account with Skydive access, and an internet connection.
- The current version **requires Developer options and ADB privileges**. DHU tests worked with wireless debugging on and USB debugging off.
- A privileged helper on the phone combines Android Auto’s virtual displays and forwards touch input. During AI sessions, Hands sends the car screen to Skydive. Button-activated voice sessions send microphone audio. Wake word sessions send the command transcribed on the phone.
- Disconnecting from Wi-Fi can turn off wireless debugging and terminate the helper. Hands does not enable USB debugging automatically. Restart the helper after rebooting the phone.

## Next in-car test

Perform these checks while safely parked. Do not operate the screen while driving.

1. While connected to Wi-Fi, record the helper PID shown in **출발 전 확인** (Pre-drive check) in Hands.
2. With no USB cable attached, leave the original Wi-Fi network and check whether wireless Android Auto connects to the car receiver. Bluetooth pairing alone does not bring up the car screen.
3. Before tapping Reconnect, check the helper PID and car screen resolution. A changed PID means the helper restarted. Resolution varies by receiver.
4. With mobile data connected, tap **음성 시작** (Start voice input) and say “앱 목록을 열어 줘” (Open the app list). Check the screen response and the Stop button.
5. Test steering wheel button registration and determine whether events arrive through the factory Bluetooth connection or Android Auto.

## Experiments without Developer options

| Approach | Result |
| --- | --- |
| Accessibility service | On the Android 17 test device, capturing the Android Auto display failed with error 4 and Android canceled the touch gesture. |
| MediaProjection | Full-screen sharing was limited to the default display. The car display could not be selected directly. |
| App-owned virtual display | Display creation succeeded. Launch eligibility checks for Calculator, NAVER Map, and YouTube Music failed on the private display. |
| Official Android Auto API | A separate test app sent a search request for “강남역” (Gangnam Station) to NAVER Map and confirmed the results. This approach cannot control arbitrary screens in other apps. |

## Architecture

This repository is a Rust workspace. Changes to Android Auto’s internal display layout can affect screen recognition and control.

| Crate | Responsibility |
| --- | --- |
| `app` | Android app and car screen control |
| `adb` | Wireless pairing |
| `skydive` | AI sessions |
| `hands` | Character rendering |
| `dex` and `xtask` | APK build |

## Where to start reviewing privileges

1. [app/src/setup.rs](app/src/setup.rs) reconnects to an existing privileged helper or starts one through [adb](adb/src/lib.rs).
2. [app/src/door.rs](app/src/door.rs) verifies the caller. [app/src/link.rs](app/src/link.rs) handles communication between the app and the helper.
3. [app/src/layout.rs](app/src/layout.rs) reads the Android Auto layout. [app/src/shell/car.rs](app/src/shell/car.rs) combines the displays and delivers touch input.
4. [app/src/shell/mod.rs](app/src/shell/mod.rs) forwards voice and text requests to the [AI session](skydive/src/session.rs). The [pointer handler](skydive/src/pointer.rs) translates AI actions into device input.

## Build and test

On Windows, install Rust, a JDK, the Android SDK and NDK, and Android SDK Build Tools. You also need a local Android debug signing key. The build uses `ANDROID_HOME` or the default Android SDK location for your user account. It reads the debug keystore from `.android/debug.keystore` under your home directory.

```powershell
rustup target add aarch64-linux-android
cargo test --workspace --locked
cargo x apk
```

The build writes the APK to `target/apk/dashhands.apk`. This source distribution excludes build artifacts, private signing keys, login credentials, separate experimental apps, and design mockups.

### Choose a screen

The **조작 대상** selector in Hands saves a default for new commands.

| Setting | Behavior |
| --- | --- |
| **자동** (Auto, default) | Use the Android Auto display when detected. Otherwise use the unlocked phone. Bluetooth pairing alone does not select the car. |
| **폰** (Phone) | Always use the unlocked phone, including while Android Auto is connected. |
| **차량** (Car) | Require a usable Android Auto display. If it is unavailable, the command stops instead of switching to the phone. |

The main screen shows the selected destination. In the widget editor, tap the **⇄** label below the input to cycle through the three modes for this request. If the detected destination changes before submission, confirm the updated target and submit again. Switching modes does not transfer a running action or move the car queue to the phone. Line-by-line execution and the DHU demo are car-only.

Wake-word detection still requires the corresponding screen's opt-in setting. The phone's follow-up panel starts on Phone. Steering wheel and media shortcuts require a car in Auto mode. Select Phone explicitly to use these shortcuts on the phone while unlocked.

### Hands Pocket on the phone

Use **홈 화면에 핸즈 위젯 추가** to pin the 2 × 1 widget. The launcher may preserve the dimensions of an older widget. Unlock the phone, connect the Hands helper and sign in before issuing a command.

Tap the widget for local Korean dictation. Wait for **마이크 준비 중…** (Preparing microphone) to change to **듣고 있어요** (Listening). Hands opens the microphone while loading the recognizer and buffers up to four seconds of initial audio in memory. The bars respond to microphone input and live captions update as you speak. Hands automatically submits the final transcript without asking you to review it. Partial captions and typed drafts are excluded from voice commands. Tap the keyboard before recognition finishes to stop listening and type instead. Tap Hands to dismiss the panel.

Pocket keeps the Korean recognition model in memory for 45 seconds of inactivity. Each request gets a fresh recognition stream. During dictation, the widget reuses a local connection for status updates. Each exchange still uses a fresh challenge. Four helper threads serve requests across connections.

For typed commands, tap **실행** to submit. Both input methods send the command and frames of the selected screen to the signed-in AI service. Close sensitive content before starting dictation or submitting text. Reopen the widget to stop an active session.

Drag Hands to move the input panel. After a successful widget action, Hands peeks in near the lower-right corner for about six seconds with the microphone off. Tap the microphone or **더 할까요?** to speak, tap the keyboard to type, or tap Hands to dismiss. The input panel keeps the character visible until the phone overlay posts its first frame at the same position and size. A follow-up can reference the previous successful widget command. The helper keeps at most one command of up to 240 characters in memory for up to 60 seconds. It sends that context once, only when you submit the follow-up. Closing the panel discards it. This feature retains no screenshots or recordings.

### Test mode and the phone demo

The **테스트 모드** (Test mode) toggle next to Hands is off by default. The app remembers the setting. Turn it on to reveal the phone demo and the DHU app window controls. Normal voice and text controls remain available in both modes.

Start with an empty Samsung Calculator field on an unlocked phone in portrait orientation. Tap **폰에서 핸즈 보기** (Show Hands on this phone) to see Hands enter `7+5` on the phone. The demo uses a fixed sequence of key events, with the animation positioned for the tested S23+ layout. It requires the Hands shell process but no Android Auto session or AI call. It does not clear an existing expression.

### Samsung app preview on the Desktop Head Unit

Unlock the phone, enable test mode, connect the PC's Desktop Head Unit (DHU), and open **폰 앱 창 · DHU 전용** (Phone app window · DHU only) below **명령 보내기** (Send a command). Choose **계산기** (Calculator), **시계** (Clock), or **창 닫기** (Close window). The calculator and clock run on a separate virtual display on the right side of the DHU. The window closes after one minute, when the phone locks, or when the Android Auto window layout changes.

You can also type `계산기 띄워줘` (show the calculator), `시계 열어줘` (open the clock), or `창 닫아줘` (close the window). Short matching commands are handled locally. The local wake-word recognizer routes recognized commands through the same handler. The separate live voice session uses its existing AI path.

The optional PowerShell diagnostic runs for up to 15 seconds. Use one ADB device and close the in-app window before running it.

```powershell
adb install -r target/apk/dashhands.apk
$apk = (adb shell pm path dev.dashhands).Trim().Substring(8)
$demo = 'dhu-calculator' # or 'dhu-clock'
adb shell "CLASSPATH='$apk' app_process -Djava.library.path='$apk!/lib/arm64-v8a' /system/bin dev.dashhands.Shell $demo"
```

On an SM-S916N running Android 17 with an 800 × 480 DHU, the app buttons opened Calculator, replaced it with Clock, and removed the window. A separate ADB test sent input directly to the virtual display. Calculator displayed `2+3` and `5`, and Clock showed a running stopwatch. Live speech recognition for these commands remains unverified. Receiver touch forwarding and physical head units are unsupported.

Hands is an independent project with no affiliation with OpenAI. The Skydive communication implementation draws on [Joyride](https://github.com/fundotinc/joyride).
