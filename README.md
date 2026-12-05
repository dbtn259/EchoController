<div align="center">

<img src="docs/icon.png" width="96" alt="에코 컨트롤러 아이콘">

# 에코 컨트롤러

**마이크에 에코와 리버브를 걸어 바로 스피커로.**<br>
집에서 노래방처럼 노래하고 싶을 때, 설치 없이 exe 하나만 실행하세요.

![Windows 10/11](https://img.shields.io/badge/Windows-10%20%7C%2011-0078D4?logo=windows&logoColor=white)
![Rust](https://img.shields.io/badge/Rust-stable-000000?logo=rust)
![설치 불필요](https://img.shields.io/badge/설치-불필요-2ED3C2)
![License: MIT](https://img.shields.io/badge/License-MIT-yellow.svg)

<img src="docs/screenshot-dark.png" width="340" alt="어두운 테마 화면">
&nbsp;&nbsp;
<img src="docs/screenshot-light.png" width="340" alt="밝은 테마 화면">

</div>

## 이런 프로그램입니다

- 🎤 **켜면 바로 노래방 소리**: 마이크 소리에 에코와 울림을 더해 스피커로 내보냅니다.
- ⌨️ **유튜브를 전체 화면으로 봐도 단축키 동작**: 키 하나로 켜고 끄고, 에코를 조절합니다.
- 📦 **설치 없음, 흔적 없음**: `EchoController.exe` 하나로 실행됩니다. 설정 파일·로그·레지스트리를 만들지 않고, Windows 소리 설정도 바꾸지 않습니다.
- ⚡ **낮은 지연**: Windows 오디오(WASAPI)를 직접 사용합니다. 지원되는 장치에서는 약 13 ms로 동작합니다.
- 🔊 **다른 앱과 함께**: 유튜브 반주와 마이크 소리가 같은 스피커로 함께 나옵니다.
- 🛡️ **스피커 보호**: 저음 잡음을 줄이는 필터와 출력이 지나치게 커지지 않게 막는 리미터가 들어 있습니다.
- 🌗 **밝은/어두운 테마**: 기본은 Windows 설정을 따르고, 버튼으로 바꿀 수 있습니다.

## 시작하기

1. 이 저장소 맨 위의 [`EchoController.exe`](EchoController.exe)를 누르고 오른쪽 **다운로드(↓)** 버튼으로 받습니다.
2. 스피커 볼륨을 작게 해 두고 실행합니다.
3. 가운데 **전원 버튼**(또는 `F2`)을 누르면 마이크 소리가 스피커로 나옵니다.
4. 슬라이더나 단축키로 원하는 소리를 맞춥니다.

## 단축키

키 하나만 누르면 됩니다(조합키 없음). 창이 최소화돼 있거나 유튜브가 전체 화면이어도 동작합니다.

| 키 | 동작 |
|:---:|---|
| `F2` | 켜기 / 끄기 |
| `F3` · `F4` | 에코 − / + |
| `F6` · `F7` | 리버브 − / + |
| `F8` · `F9` | 마이크 볼륨 − / + |

> 유튜브(Space·K·J·L·M·F·숫자·방향키)와 브라우저 핵심 키(F5 새로고침, F11 전체 화면, F12)는 피했습니다.
> 프로그램이 실행 중일 때는 위 F키가 다른 프로그램에서 원래 기능(예: F2 이름 바꾸기, F3 찾기)을 하지 않으며, 종료하면 돌아옵니다.
> 노트북에서 F키가 밝기·볼륨으로 동작한다면 `Fn` 키와 함께 누르세요.

## 조절 항목

| 항목 | 기본값 | 설명 |
|---|:---:|---|
| 마이크 볼륨 | 50% | 50% = 원래 크기, 100% = 약 4배 |
| 에코 | 35% | 0.25초 간격으로 반복되는 메아리 |
| 리버브 | 30% | 넓은 방에서 부르는 듯한 울림 |

- 슬라이더는 드래그, 클릭, 마우스 휠로 조절하고 **더블클릭**하면 기본값으로 돌아갑니다.
- 마이크·스피커는 기본적으로 Windows 기본 장치를 씁니다. 다른 장치는 아래 목록에서 고르세요(↻ 버튼으로 목록 새로고침).
- 설정은 저장하지 않습니다. 실행할 때마다 기본값으로 시작합니다.

## 문제 해결

<details>
<summary><b>소리가 안 나요</b></summary>

'마이크 입력' 막대가 움직이는지 보세요. 움직이지 않으면 🎤 목록에서 다른 마이크를 고르세요.
'마이크 사용이 막혔다'는 메시지가 뜨면 **Windows 설정 → 개인 정보 및 보안 → 마이크**에서 *데스크톱 앱이 마이크에 액세스하도록 허용*을 켜세요.
</details>

<details>
<summary><b>삐— 소리(하울링)가 나요</b></summary>

`F2`로 끈 뒤 마이크를 스피커에서 멀리 두고, 마이크 볼륨이나 스피커 볼륨을 낮추세요.
</details>

<details>
<summary><b>소리가 늦게 들려요</b></summary>

Bluetooth 스피커나 헤드폰은 지연이 큽니다(0.1~0.3초). 유선 스피커를 권장합니다.
</details>

<details>
<summary><b>단축키가 안 돼요</b></summary>

다른 프로그램이 같은 키를 쓰고 있으면 화면 아래에 쓸 수 없는 키가 표시됩니다. 그 프로그램을 끄고 에코 컨트롤러를 다시 실행하세요.
</details>

## 요구 사항

- Windows 10 / 11 (64비트)
- 마이크(무선 마이크 수신기, USB 마이크 등)와 스피커

## 직접 빌드

[Rust](https://rustup.rs)(stable, `x86_64-pc-windows-msvc`)와 Visual Studio Build Tools(C++)가 필요합니다.

```powershell
cargo test
cargo build --release
# 결과: target\release\EchoController.exe
```

C 런타임을 정적으로 링크하도록 설정되어 있어(`.cargo/config.toml`) 만들어진 exe는 다른 PC에서도 단독으로 실행됩니다.

| 파일 | 내용 |
|---|---|
| `src/main.rs` | 화면(egui), 테마 |
| `src/audio.rs` | WASAPI 마이크 입력 → 처리 → 스피커 출력 |
| `src/dsp.rs` | 하이패스 필터, 에코, 리버브, 리미터 |
| `src/hotkey.rs` | 전역 단축키 |
| `build.rs` | exe 파일 속성(제품 이름·버전·저작권) |

## 라이선스

[MIT](LICENSE) © 2026 dbtn259
