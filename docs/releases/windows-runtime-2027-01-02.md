# Windows CLI의 Visual C++ 런타임 의존 (2027-01-02)

게시된 Windows x64 CLI 0.36.0은 Visual C++ 런타임이 없는 PC에서 시작하지 않는다. 소스 0.36.1에서 고쳤다. 이 번호는 게시하지 않고 [브라우저 로그인](cli-browser-login-2027-01-02.md)과 합쳐 0.37.0으로 낸다.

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

## 검사

| 항목 | 결과 |
| --- | --- |
| 새 가져오기 검사로 0.35.1 `miy.exe` 확인 | PASS. `VCRUNTIME140.dll` 때문에 거부 |
| Windows 대상에만 `+crt-static` 적용 | PASS. macOS에서 `cargo check -v`로 컴파일 인자만 확인했다. Windows 표준 라이브러리가 없어 빌드는 되지 않음 |
| Rust 시험 | PASS. 기본 구성 369건, CLI 전용 구성 215건과 웹 Codex 6건 |
| `test-cli-release`, `test-cli-version`, `test-cli-downloads`, `test-windows-installer-package`, `test-online-cli-install`, `test-core-ops`, `check-api-compat`, `check-doc-links` | PASS. `test-core-ops`는 macOS 기본 임시 경로(심볼릭 링크)에서 수정 전 소스와 똑같이 실패하고, 실제 경로를 `TMPDIR`로 지정하면 111건 통과 |
| macOS CLI로 `check-cli-output`, `check-cli-reports`, `check-cli-install`, `check-cli-recovery`, `check-cli-build` | PASS |
| 설치 화면과 릴리스 노트(`tests/cli-experience.config.ts`), `pnpm typecheck` | PASS. 화면 시험 34건 |
| 0.36.1 Windows 빌드와 가져오기 검사 | NOT_RUN. CI 후보 실행 필요 |
| PowerShell 5.1/7 설치 검사, GUI 설치기 빌드와 검사 | NOT_RUN. CI 후보 실행 필요. 이 Mac에는 PowerShell과 C# 컴파일러가 없어 문법도 확인하지 못함 |
| Visual C++ 런타임이 없는 Windows에서 0.36.1 설치와 실행 | NOT_RUN |
| x64 PC에서 0.36.0의 문제 재현, DLL을 넣었을 때의 실행 | NOT_RUN |
