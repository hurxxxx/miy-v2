# Windows CLI의 Visual C++ 런타임 의존과 설치 화면 (2027-01-02)

게시된 Windows x64 CLI 0.36.0은 Visual C++ 런타임이 없는 PC에서 시작하지 않는다. 같은 버전의 GUI 설치기는 화면 배율이 높으면 글자가 잘린다. 둘 다 소스에서 고쳤고 CI 후보 빌드와 설치기 시험을 통과했다. 0.36.1은 따로 게시하지 않고 [브라우저 로그인](cli-browser-login-2027-01-02.md)과 합쳐 [0.37.0으로 게시했다](miy-works-0.37.0-2027-01-02.md). 0.36.0이 실패한 Windows 11 가상 머신에서 [게시된 0.37.0을 설치하고 실행했다](#windows-11에서-0370-설치). 일반 x64 PC에서는 아직 실행하지 않았다.

## 확인한 문제

새로 설치한 Windows 11 ARM64(패러렐즈)에서 게시 파일을 실행했다.

- `miy.exe --version`이 아무것도 출력하지 않고 `0xC0000135`(DLL 없음)로 끝났다. 이 PC의 System32에는 x64용 `VCRUNTIME140.dll`이 없었다.
- `MiySetup-0.36.0-windows-x64.exe`는 열렸지만 `The CLI configuration response could not be verified.`를 표시했고 설치 버튼이 켜지지 않았다.

## 원인

Rust의 `x86_64-pc-windows-msvc` 빌드는 기본으로 C 런타임 DLL을 불러온다. 같은 릴리스 작업으로 만든 0.35.1 `miy.exe`의 가져오기 표에도 `VCRUNTIME140.dll`이 있다. 이 DLL은 Windows가 아니라 Visual C++ 재배포 패키지가 설치한다. GitHub의 `windows-2022` runner에는 이미 있어서 CI의 실행·설치 검사는 모두 통과했다. GUI 설치기는 CLI가 시작하지 못한 경우와 잘못된 응답을 구분하지 않았다.

## 바꾼 것

- `.cargo/config.toml`이 Windows 빌드에 `+crt-static`을 적용한다. 클라이언트에서 C 코드를 빌드하는 의존 크레이트는 `ring` 하나이고, 이 크레이트가 쓰는 `cc`는 이 설정에 맞춰 정적 런타임으로 컴파일한다.
- 포장 단계가 `miy.exe`의 가져오기 표를 검사해 재배포 패키지 DLL이 있으면 후보를 거부한다. 버전 검사는 `.cargo/` 변경도 클라이언트 변경으로 센다.
- GUI·ZIP·온라인 설치기는 Windows가 CLI를 실행하지 못하면 오류 코드와 다음에 할 일을 안내한다.

## 설치 화면의 글자 잘림

사용자가 보낸 0.36.0 설치 화면에서 제목·버전·버튼 글자와 마지막 안내가 잘려 있었다. Windows는 배율만큼 글자를 키우는데 창의 줄 높이와 버튼은 픽셀로 고정돼 있었다. `AutoScaleMode.Dpi`는 기준 크기(`AutoScaleDimensions`)가 없어 동작하지 않았다.

- 모든 크기를 화면 배율과 실제 글자 크기로 계산한다. 긴 안내가 나오면 창이 늘어나고, 화면보다 커지면 창 안에서 스크롤한다. 창이 내용에 맞춰지므로 사용자가 크기를 바꾸는 기능은 뺐다.
- 설치 스크립트의 영어 오류를 그대로 보여 주지 않고 원인과 다음에 할 일을 한국어로 안내한다. 오류가 여러 개면 빈 줄로 나눈다. 터미널용 ZIP·온라인 설치기의 문구는 영어 그대로다.

새 검사를 고치기 전 배치에 먼저 돌려 실패하는지 확인했다. 200%로 그린 화면은 사용자가 보낸 화면과 같은 곳이 잘렸다.

## 검사

| 항목 | 결과 |
| --- | --- |
| 새 가져오기 검사로 0.35.1 `miy.exe` 확인 | PASS. `VCRUNTIME140.dll` 때문에 거부 |
| Windows 대상에만 `+crt-static` 적용 | PASS. macOS에서 `cargo check -v`로 컴파일 인자만 확인했다. Windows 표준 라이브러리가 없어 빌드는 되지 않음 |
| Rust 시험 | PASS. 기본 구성 369건, CLI 전용 구성 215건과 웹 Codex 6건 |
| `test-cli-release`, `test-cli-version`, `test-cli-downloads`, `test-windows-installer-package`, `test-online-cli-install`, `test-core-ops`, `check-api-compat`, `check-doc-links` | PASS. `test-core-ops`는 macOS 기본 임시 경로(심볼릭 링크)에서 수정 전 소스와 똑같이 실패하고, 실제 경로를 `TMPDIR`로 지정하면 111건 통과 |
| macOS CLI로 `check-cli-output`, `check-cli-reports`, `check-cli-install`, `check-cli-recovery`, `check-cli-build` | PASS |
| 설치 화면과 릴리스 노트(`tests/cli-experience.config.ts`), `pnpm typecheck` | PASS. 화면 시험 34건 |
| CLI 0.36.1 후보, 소스 `bbc2c96` | PASS. CI run `53213535669`, 5개 대상과 묶음 검증. 게시 단계는 실행하지 않음 |
| 0.36.1 `miy.exe`의 재배포 패키지 DLL 의존 | PASS. 같은 run의 포장 단계에서 가져오기 표로 확인 |
| ZIP 설치 검사, PowerShell 5.1.20348.6016과 7 | PASS. 같은 run에서 각각 10개 시나리오 |
| GUI 설치기, 화면 수정 전 소스 `bbc2c96` | PASS. CI run `53215815945`, 25항목. 배율 검사는 아직 없었음 |
| 배율 검사를 고치기 전 배치에 실행, 소스 `3c2627c` | FAIL(의도한 결과). CI run `53216073286`, 잘림·벗어남 104건 |
| GUI 설치기, 최종 소스 `8f5b5dd` | PASS. CI run `53216740873`, 26항목. 배율 4종 × 화면 2종 × 상태 3종에서 잘림·벗어남 0건 |
| 배율별 캡처를 눈으로 확인 | PASS. 같은 run의 24장. 1366×768 화면을 200%로 쓰면 설치 버튼이 아래로 밀려 창 안에서 스크롤해야 한다 |
| 실제로 배율을 높인 Windows에서 설치 화면 확인 | PASS. 게시된 0.37.0, Windows 11 ARM64, 200%. 125%와 150%는 NOT_RUN |
| Visual C++ 런타임이 없는 Windows에서 고친 CLI 설치와 실행 | PASS. 게시된 0.37.0, 같은 PC. x64 PC는 NOT_RUN |
| x64 PC에서 0.36.0의 문제 재현, DLL을 넣었을 때의 실행 | NOT_RUN |

내장한 CLI는 `miy-0.36.1-x86_64-pc-windows-msvc.zip`(SHA-256 `7e278d346c4da1aa6d31747600eee87e3e98f1730334f9406e610fffeaa6ed95`)이고 그 안의 `miy.exe`는 `026c8baef65c35f0b24754603dd2bd21355195a734f879e5255e1f3a7c963246`이다.

## Windows 11에서 0.37.0 설치

0.36.0이 실패한 패러렐즈 Windows 11 Pro ARM64(10.0.26300, 화면 배율 200%)에서 2027-01-02에 실행했다. MIY를 설치한 적이 없고, 설치 전후 모두 Visual C++ 재배포 패키지와 `VCRUNTIME140.dll`이 없었다.

| 항목 | 결과 |
| --- | --- |
| 포털에서 `MiySetup-0.37.0-windows-x64.exe`를 내려받아 SHA-256 대조 | PASS. `791d1698…81a5` |
| 설치 창의 첫 화면, 연결 오류, 설치 완료 상태를 캡처로 확인 | PASS. 잘린 글자와 버튼 없음 |
| `https://portal.miy.works`를 넣고 설치 | PASS. 약 10초. 설치된 `miy.exe`의 SHA-256은 게시 기록과 같은 `b7538c3f…0123` |
| 바탕 화면에서 연 새 명령 창에서 `miy --version`, `miy context list` | PASS. `miy 0.37.0`, 등록된 서버 `https://portal.miy.works` |
| 브라우저에서 내려받을 때의 Windows 경고 | NOT_RUN. 스크립트로 내려받아 인터넷 파일 표시가 없었다 |
| `miy auth login`, 갱신, 제거 | NOT_RUN |

설치 단계의 주소 입력과 설치 버튼은 스크립트가 창에 보낸 것이다.

### 서버 주소를 찾기 어렵다

사용자가 같은 창에서 먼저 `http://miy.works`, `https://miy.works`, `https://api.miy.works`를 넣었고 설치되지 않았다. 뒤의 두 주소에서는 "서버에 연결하지 못했습니다"가 나온 것을 확인했다. `http://miy.works`의 결과 문구는 보지 못했다.

- `https://miy.works`는 소개 사이트라 `/api/v1/capabilities`가 404다. 서버에는 연결됐는데 설치기가 404를 연결 실패로 처리해 철자·네트워크·인증서를 확인하라고 안내한다. MIY 서버가 아닌 주소라고 알려야 한다.
- 입력할 주소는 포털 설치 페이지에만 있다. 설치 파일만 연 사람은 창 안에서 그 주소나 찾는 방법을 알 수 없다.

### 고친 것

설치기 소스 `d2980b9`에서 고쳤고 2027-01-02 01:03 UTC에 [게시했다](miy-works-0.37.0-2027-01-02.md#windows-설치기-갱신). CLI는 바뀌지 않았다.

- 주소 입력란 아래에 MIY 포털 설치 페이지의 ‘설치에 입력할 서버 주소’를 복사해 넣으라고 적는다. 다른 곳에서 파일을 받은 사람은 관리자에게 묻도록 한다. 특정 회사의 주소는 넣지 않았다.
- 연결 확인 결과를 다음과 같이 나눠 안내한다. 전에는 404, 웹 페이지, 오류 응답, 인증서 거부, 연결 실패가 모두 같은 문구였다.

| 상황 | 안내 |
| --- | --- |
| 404·405·410, 웹 페이지, MIY 형식이 아닌 JSON, 너무 큰 응답 | MIY 서버가 아닌 주소 |
| 그 밖의 오류 응답(403·503 등) | 서버가 요청을 처리하지 못함. HTTP 번호를 함께 표시 |
| 인증서를 신뢰할 수 없음 | 주소와 PC 시계를 확인하고 회사 인증서 등록을 요청 |
| 이름을 찾지 못함, 연결 거부, 시간 초과, HTTPS 연결 실패 | 서버에 연결하지 못함 |
| 기능이나 형식 버전이 다른 MIY 서버 | 그 서버의 포털에서 설치 파일을 새로 받음 |
| 다른 주소로 이동 | 설치 페이지의 주소를 그대로 입력 |

| 검사 | 결과 |
| --- | --- |
| `test-windows-installer-package`의 새 검사 2개를 고치기 전 소스에 실행 | FAIL(의도한 결과) |
| `test-windows-installer-package`(22건), `test-cli-release`, `test-cli-version`, `test-cli-downloads`, `test-online-cli-install` | PASS |
| `MiySetup.cs`와 `test.ps1`의 시험 서버를 C# 5, .NET Framework 4.8 참조로 컴파일 | PASS. macOS에서 실행 |
| 컴파일한 설치기에서 오류별 한국어 문구 출력 | PASS. macOS의 Mono에서 실행. 창은 띄우지 않음 |
| 시험 서버의 응답과 자체 서명 인증서 거부 | PASS. macOS에서 `curl`과 .NET 8로 확인 |
| `test.ps1` 전체, 소스 `d2980b9` | PASS. CI run `53226194233`, PowerShell 5.1.20348.6016, 27항목. 주소 12개의 실패를 구분하는 `address_failures_are_told_apart` 포함 |
| 늘어난 문구의 배율 검사. 100·125·150·200%에서 48장 | PASS. 같은 run에서 잘림·벗어남 0건. 내용이 같은 파일을 뺀 30장을 눈으로 확인했고 잘린 글자가 없었다. 200%에서 화면보다 긴 내용은 창 안에서 스크롤한다 |
| 게시한 파일의 공개 해시, 이전 설치기와 CLI 다운로드 | PASS |
| 새 설치기를 Windows 11에서 실행 | NOT_RUN. 이번 범위에 넣지 않았다 |

### 포털에서 주소 이름이 보이지 않던 문제

설치기를 게시한 뒤 실제 페이지를 열어 알았다. 설치 창이 찾으라고 하는 ‘설치에 입력할 서버 주소’는 포털 설치 페이지에서 화면 낭독기용 이름표로만 쓰여 눈에 보이지 않았다. 정적 검사는 번역 파일의 문구만 대조해 이 차이를 잡지 못했다.

2027-01-02 02:06 UTC에 [포털 웹을 갱신해](miy-works-0.37.0-2027-01-02.md#포털-설치-페이지-갱신) 주소 바로 위에 이 이름을 표시했다. `tests/cli-install.spec.ts`가 이름이 보이는지 검사한다. 주소는 **설치 파일 직접 다운로드**를 펼치면 Windows 설치 파일 다운로드 버튼 아래에 나온다.
