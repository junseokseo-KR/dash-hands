# dash-hands

Hands는 스마트폰에서 Android Auto 화면을 읽고 사용자의 지시에 따라 앱을 조작하는 실험용 AI 비서입니다. 차량에는 화면과 터치 입력을 담당하는 무선 Android Auto 수신기를 사용합니다. APK는 스마트폰에 설치합니다.

## 진행 상황 · 2026-12-22

**PC의 Android Auto 에뮬레이터인 DHU(Desktop Head Unit)에서 AI가 화면을 보고 앱을 여는 데 성공했습니다.** 실제 차량에서의 동작과 Wi-Fi 이탈 후 연결 유지는 아직 확인하지 않았습니다.

| 항목 | 확인 결과 |
| --- | --- |
| 차량 화면 캡처 | 네이버지도, 음악 카드, 하단 바를 합친 800 × 480 화면을 폰에서 캡처했습니다. |
| 터치 전달 | 앱 목록을 열고 다른 앱으로 이동한 뒤 다음 프레임에서 화면 변화를 확인했습니다. |
| AI 자율 조작 | 글로 지시하자 Skydive가 대시보드 → 앱 목록 → Hands Search 순서로 이동했습니다. 검색 버튼은 누르지 않았고 세션은 수동으로 중단했습니다. |
| 음성 명령 | 첫 화면에 음성 시작·중단 버튼을 구현했습니다. 실차 마이크와 음성 명령 수행은 검증이 필요합니다. |
| 연결 상태 | 첫 화면에 차량 해상도와 권한 프로세스 번호(PID)를 표시합니다. |
| 핸들 버튼 | Android Auto로 전달되는 버튼의 한 번·두 번·길게 누르기를 지원합니다. 차량 순정 블루투스로만 들어오는 버튼은 미확인입니다. |

## 현재 필요한 권한과 연결

- Android 13 이상 ARM64 스마트폰, Android Auto 수신기, Skydive 사용이 가능한 계정과 인터넷 연결이 필요합니다.
- 현재 버전은 **개발자 옵션과 ADB 권한이 필요합니다.** DHU 시험에서는 무선 디버깅을 켜고 USB 디버깅을 끈 상태로 동작했습니다.
- 스마트폰의 권한 프로세스가 차량용 가상 화면을 합성하고 터치 입력을 전달합니다. AI 세션 중 차량 화면이 Skydive로 전송되며 음성 모드에서는 마이크 입력도 전송됩니다.
- Wi-Fi 연결이 끊기면 무선 디버깅이 꺼지면서 권한 프로세스가 종료될 수 있습니다. 앱은 USB 디버깅을 자동으로 켜지 않습니다. 재부팅 후에는 권한 프로세스를 다시 시작해야 합니다.

## 다음 실차 테스트

안전한 곳에 정차한 상태에서 진행합니다. 운전 중에는 화면을 조작하지 마세요.

1. Wi-Fi가 연결된 곳에서 Hands의 **출발 전 확인**에 표시된 권한 프로세스 번호를 기록합니다.
2. USB 케이블 없이 기존 Wi-Fi를 벗어난 뒤, 차량 수신기에 무선 Android Auto가 연결되는지 확인합니다. 블루투스 페어링만으로는 차량 화면이 표시되지 않습니다.
3. 다시 연결 버튼을 누르기 전에 권한 프로세스 번호와 차량 해상도를 확인합니다. 번호가 달라졌다면 프로세스가 재시작된 것입니다. 실제 해상도는 수신기마다 다를 수 있습니다.
4. 모바일 데이터가 연결된 상태에서 **음성 시작**을 누르고 “앱 목록을 열어 줘”로 시험합니다. 화면 반응과 중단 버튼을 확인합니다.
5. 핸들 버튼 등록을 시험하고 순정 블루투스와 Android Auto 중 어느 쪽으로 이벤트가 전달되는지 확인합니다.

## 개발자 옵션 없이 동작하기 위한 실험

| 방법 | 결과 |
| --- | --- |
| 접근성 서비스 | Android 17 시험 기기에서 실제 차량용 화면 캡처는 오류 4로 실패했고 터치는 취소됐습니다. |
| MediaProjection | 전체 화면 공유 대상이 기본 디스플레이로 제한돼 차량용 화면을 직접 선택할 수 없었습니다. |
| 앱 소유 가상 화면 | 화면 생성에는 성공했지만 비공개 화면에서 계산기, 네이버지도, YouTube Music 실행 허용 여부 검사에 실패했습니다. |
| Android Auto 공식 API | 별도 테스트 앱에서 네이버지도에 강남역 검색 요청을 보내 결과를 확인했습니다. 이 방식으로 다른 앱의 임의 화면을 제어할 수는 없습니다. |

## 구현 구성

이 저장소는 Rust 워크스페이스입니다. `app`은 Android 앱과 차량 제어, `adb`는 무선 페어링, `skydive`는 AI 세션, `hands`는 캐릭터 렌더링, `dex`와 `xtask`는 APK 빌드를 담당합니다. Android Auto 내부 화면 구조가 변경되면 화면 인식과 조작이 영향을 받을 수 있습니다.

## 권한 처리 분석 시작점

1. [app/src/setup.rs](app/src/setup.rs)에서 기존 권한 프로세스에 다시 연결하거나 [adb](adb/src/lib.rs)를 통해 새 프로세스를 시작합니다.
2. [app/src/door.rs](app/src/door.rs)에서 호출자를 확인하고 [app/src/link.rs](app/src/link.rs)에서 앱과 프로세스 간 통신을 처리합니다.
3. [app/src/layout.rs](app/src/layout.rs)에서 Android Auto 화면 구성을 읽고 [app/src/shell/car.rs](app/src/shell/car.rs)에서 화면 합성과 터치 입력을 처리합니다.
4. [app/src/shell/mod.rs](app/src/shell/mod.rs)에서 음성·문자 요청을 [AI 세션](skydive/src/session.rs)으로 전달합니다. [포인터 처리](skydive/src/pointer.rs)는 AI의 동작 명령을 기기 입력으로 변환합니다.

## 빌드와 테스트

Windows 기준으로 Rust, JDK, Android SDK 및 NDK, Android SDK Build Tools, 로컬 Android 디버그 서명 키가 필요합니다. SDK 경로는 ANDROID_HOME 또는 사용자별 기본 Android SDK 경로를 사용합니다. 빌드 스크립트는 사용자 홈의 .android/debug.keystore를 참조합니다.

```powershell
rustup target add aarch64-linux-android
cargo test --workspace --locked
cargo x apk
```

APK는 `target/apk/dashhands.apk`에 생성됩니다. 빌드 결과물, 개인 서명 키, 로그인 정보, 별도 실험용 앱 및 디자인 시안은 이 소스 배포에 포함하지 않았습니다.

Hands는 OpenAI와 제휴 관계가 없는 독립 프로젝트입니다. Skydive 통신 구현에는 [Joyride](https://github.com/fundotinc/joyride)를 참고했습니다.
