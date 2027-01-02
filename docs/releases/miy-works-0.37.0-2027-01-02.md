# miy.works 0.37.0: 브라우저 로그인과 Windows 설치 수정

2027-01-01 23:49 UTC(1월 2일 08:49 KST)에 서울 서버의 코어·워커·포털 웹과 [통합 설치](https://portal.miy.works/cli/install#cli-setup)의 CLI를 0.37.0으로 바꿨다. CLI·서버·포털 소스는 `caf7968`, Windows 설치기 소스는 `009f8d9`다. 코어 DB는 schema 60이다. [파일, 해시와 검증 범위](miy-works-0.37.0-2027-01-02.json)

## 바뀐 점

- `miy auth login`이 기본 브라우저를 열고, 승인하면 코드 입력 없이 스스로 끝난다. 브라우저를 열 수 없는 환경에서는 기존 기기 코드를 쓴다. [사용 방법](../RUNNING.md#cli-로그인) · [구현과 보안 검증](cli-browser-login-2027-01-02.md)
- Windows CLI가 Visual C++ 런타임 없이 실행된다. Windows 설치 화면은 배율을 높여도 글자가 잘리지 않고 오류를 한국어로 안내한다. [원인과 검사](windows-runtime-2027-01-02.md)
- 포털 화면의 용어를 정리했다(`a6d39f2`).
- 개발 번들 0.24.0, Rust SDK 0.13.0, 기본 UI 2.1.2는 그대로이고 개발 지침은 1.14.0이다. 기존 로그인은 유지되므로 다시 로그인할 필요가 없다.
- 프레임, 로그인 테마, 공식 앱, 웹 Codex와 그 전용 CLI 0.36.0은 바꾸지 않았다.

## 반영 결과

- 서비스 중지부터 새 서버·워커 확인까지 6.39초가 걸렸다. 이 시간에 중지 상태의 코어 덤프를 만들고 복원해 schema 60 전환까지 연습했다.
- 세 포털의 상태 확인 API와 실행 중인 설치 11개의 상태 검사가 통과했다. 설치, 공식 앱 버전, 권한, 사용자, CLI 세션, 컨테이너는 반영 전과 같다.
- 새 웹 파일 11개와 CLI·설치기 파일을 기존 파일 옆에 추가했다. 0.36.0 패키지 8개의 해시는 그대로다.
- [CLI 빌드 53215180074](https://github.com/hurxxxx/miy-v2/actions/runs/53215180074) · [Windows 설치기 빌드 53217207093](https://github.com/hurxxxx/miy-v2/actions/runs/53217207093)

## Windows 설치기 갱신

2027-01-02 01:03 UTC에 Windows 설치기만 소스 `d2980b9`로 바꿨다. 서버 주소를 찾는 곳과 주소가 틀린 이유를 설치 창에서 안내한다. [바꾼 내용과 검사](windows-runtime-2027-01-02.md#고친-것)

- 파일은 `MiySetup-0.37.0-windows-x64.exe`, 8,673,280 bytes, SHA-256 `bb96cb0fb6b18b747323e52ec5c7ccf315bb5ec20b1f05e258c8e5a0a160bdfc`다. 이름은 전과 같고 폴더와 해시가 다르다. [빌드 53226194233](https://github.com/hurxxxx/miy-v2/actions/runs/53226194233)
- 새 폴더를 추가하고 `installer-index.json`만 교체했다. 서비스는 재시작하지 않았다. CLI·이전 설치기 파일, 서버 실행 파일과 포털 웹은 반영 전과 같다.
- 공개 주소에서 CLI 파일 7개, 새 설치기, 이전 0.37.0·0.36.0·0.35.1 설치기를 내려받아 해시를 대조했다. 모두 PASS다.
- Windows 11에서 새 설치기를 실행하는 것과 운영 되돌리기는 NOT_RUN이다.

## 포털 설치 페이지 갱신

2027-01-02 02:06 UTC에 포털 웹을 소스 `bb04d5f`로 바꿨다. 설치 창이 찾으라고 안내하는 ‘설치에 입력할 서버 주소’라는 이름이 설치 페이지에 보이지 않아, 주소 바로 위에 표시했다.

- 같은 방법으로 이전 소스 `caf7968`을 다시 빌드해 공개 중이던 파일 114개와 바이트까지 같은 것을 확인했다. 새 빌드의 내용 차이는 추가한 한 줄뿐이다.
- 새 파일 7개를 추가하고 `index.html`을 교체했다. 이전 파일은 지우지 않았고 서비스도 재시작하지 않았다.
- 새 화면 시험은 고치기 전 화면에서 실패하고 고친 뒤 통과했다. 공용 UI 65, 포털 374, CLI 42, 출처 경계 38, HTTP 화면 1개와 타입 검사가 통과했다.
- 세 포털에서 파일 114개의 해시를 대조하고 공개 페이지에서 이름이 보이는 것을 확인했다. 운영 되돌리기는 NOT_RUN이다.

## 검사

CLI와 서버는 `caf7968`로 검사했다. 그 뒤 `009f8d9`까지는 Windows 설치기, 그 검사와 문서만 바뀌었다.

| 범위 | 결과 |
| --- | --- |
| `check-static.sh rust` | PASS · 기본 375개와 6개, CLI 전용 219개와 6개 |
| `cargo test --release --locked -p miy --bin miy`(Linux) | PASS · 375개 |
| `runtime-regression/run.py`(Linux) | PASS · 관찰 173개, 실패 0. 남이 만든 링크, 잘못된 state·verifier·복귀 주소, 재사용, 만료, 거절 포함 |
| `check-static.sh scripts`(Linux) | PASS |
| `check-static.sh web` | PASS · 공용 UI 65, 포털 374, CLI 42, 출처 경계 38, HTTP 화면 1 |
| `check-cli-output`·`-install`·`-recovery`·`-reports`·`-build`, `check-write-decisions` | PASS · 기기 코드 전환 포함 |
| `check-cli-guidance.mjs` | PASS · 0.36.0 프로젝트 갱신 포함. 이전 SDK 번들 갱신 1건은 비교할 CLI가 없어 SKIP |
| `server-ui.config.ts` | PASS · 12개. 실제 CLI·코어·브라우저의 승인과 거절, 남이 만든 링크 |
| `stack-ui`의 일회용 스택 | PASS · 6개. 별도로 설치된 Chrome과 Keycloak 계정으로 로그인부터 승인·거절·로그아웃까지 확인 |
| 0.36.0 서버를 schema 60에서 실행 | PASS · 일회용 DB에서 브라우저 검사 10개. 실행 파일만 되돌려도 된다는 근거 |
| Windows CI | PASS · 설치기 26항목, 배율 100~200% 포함. PowerShell 5.1.20348.6016 |
| 백업 복원과 migration 연습 | PASS · 온라인 백업과 중지 덤프 모두 73개 표 일치, 59 → 60 |
| `check-cli-downloads.py`와 공개 설치기 해시 | PASS · CLI 파일 7개와 EXE 1개 |
| 공개 주소로 설치 | PASS · 격리된 홈에서 macOS ARM64 새 설치, Linux x64의 0.36.0 → 0.37.0 갱신 |
| 운영 서버의 로그인 시작 | PASS · 브라우저 주소 전달, 포털에서 콘솔로 이동, 로그인 화면, 로컬 주소 대기, Ctrl-C 취소. CLI 0.36.0의 기기 로그인 시작도 확인 |
| 실제 계정의 운영 로그인 | PASS · 2027-01-02 00:38 UTC. 사용자의 Mac에서 공개 설치 명령으로 0.29.1을 0.37.0으로 갱신하고 `miy auth login`을 실행했다. 사용자가 기본 브라우저에서 로그인하고 승인하자 코드 입력 없이 명령이 끝났다. 세션의 `verified_at`이 승인과 같고 이전 세션은 종료됐다. `doctor --for operate`와 `app list`도 통과했다 |

### 실패와 재실행

- 격리 회귀는 이 Mac에서 관찰 173개를 통과했지만 무관한 컨테이너가 재시작을 반복해 전후 비교가 실패했다. `check-server-config.py`는 macOS LibreSSL에서 실패한다. 둘 다 Linux에서 다시 실행해 통과했다.
- CLI 검사 첫 실행은 빌드가 끝나기 전의 0.36.0 파일을 읽어 실패했다. 두 번째는 실행했던 파일을 덮어써 macOS가 프로세스를 종료했다. 새 경로의 0.37.0 파일로 모두 통과했다.
- macOS의 격리된 홈에서 CLI 0.36.0의 기기 로그인을 시작하자 키체인 창이 떠서 중단했다. 같은 검사를 Linux에서 통과했다.

### 미실행

- 실제 Windows 11, 실제 배율의 설치 화면: 게시할 때 NOT_RUN. 같은 날 [ARM64 가상 머신의 200% 화면에서 설치와 실행을 확인했다](windows-runtime-2027-01-02.md#windows-11에서-0370-설치). x64 PC는 NOT_RUN. [인수 절차](../WINDOWS-ACCEPTANCE.md)
- 설치기 커밋이 CLI와 다른 경우를 받도록 고친 Windows 인수 검사기: NOT_RUN. PowerShell이 없어 실행하지 못했다.
- Safari·Firefox, 실제 SSH·컨테이너·WSL·샌드박스, macOS 공증, GitHub 정식 릴리스, 운영 되돌리기: NOT_RUN.

## 복구

- 반영 전 백업은 `/srv/miy-backups/online/20270101T234552Z`다. 다음 변경 전 백업이 성공하면 교체된다. 직전 계정 정리의 복구점 `20270101T212040Z`에는 지워지지 않도록 `.keep`을 두었다. 필요 없어지면 이 파일을 지운다.
- 이전 서버·CLI·인덱스·웹·브랜딩과 중지 덤프는 `/srv/miy-backups/platform/login-0370-20270101T2318Z`에 있다.
- 되돌리기는 `/srv/miy-prod/evidence/login-0370-20270101T2318Z`에서 `python3 -B rollout.py rollback`이다. 서버·워커·포털·CLI 인덱스와 서버 계정의 CLI를 0.36.0으로 함께 되돌린다. schema 60은 표 하나만 추가했으므로 그대로 둔다. 먼저 같은 폴더의 `RECOVERY.md`를 읽는다. 이 도구는 `installer-index.json`이나 포털 `index.html`이 반영 때와 다르면 멈추므로, 둘 다 갱신한 지금은 아래 방법으로 설치기와 포털을 먼저 되돌려야 한다. 그 뒤 [포털 화면 개편](portal-screens-2027-01-02.md#miyworks-반영)이 서버·포털·로그인 테마를 바꿨으므로 그 반영부터 되돌린다.
- Windows 설치기만 되돌리려면 `/srv/miy-backups/platform/installer-d2980b9-20270102T0102Z`의 `installer-index.json`을 복원한다. 명령은 `/srv/miy-prod/evidence/installer-d2980b9-20270102T0102Z/RECOVERY.md`에 있다. 새 설치기 폴더는 지우지 않는다.
- 포털 웹만 되돌리려면 `/srv/miy-backups/platform/portal-address-20270102T0206Z`의 `index.html`을 복원한다. 명령은 `/srv/miy-prod/evidence/portal-address-20270102T0206Z/RECOVERY.md`에 있다. 이전 파일이 그대로 있으므로 `index.html`만 바꾸면 된다.
