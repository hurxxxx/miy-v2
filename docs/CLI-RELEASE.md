# CLI 배포 후보와 Windows 설치기

CLI·Windows 설치기의 후보 빌드, 서버 다운로드 게시, 정식 GitHub Release 조건을 관리한다. 사용자 설치·개발은 [RUNNING](RUNNING.md), Windows GUI·수동 ZIP 설치와 실제 사용자 인수는 [WINDOWS-ACCEPTANCE](WINDOWS-ACCEPTANCE.md)를 따른다. 검사 종류는 [CHECKS](CHECKS.md), 버전별 과거 결과는 [CLI 검증 이력](archive/results/CLI-VALIDATION-MATRIX.md)에 모은다.

서버의 현재 [실행·인증 계약](APP-BOUNDARIES.md#확정-결정)은 prod 포털·dev 포털·관리/로그인 콘솔의 세 출처다. CLI 로그인 승인은 콘솔에서만 처리하고 legacy 시작·승인·교환은 410 `cli_upgrade_required`로 종료했다. 호스트별 게시 CLI의 실제 연결 인수·현재 배포는 [운영 안내](SERVER-OPERATIONS.md)를, 경계 인수의 범위는 [경계 인수](APP-BOUNDARIES.md#경계-인수)를 따른다. 개발 단계의 구 형식 호환은 강제하지 않지만 게시 파일·해시는 불변이다. 후보 생성·서버 다운로드 게시·정식 공개는 서로 다른 단계다.

## miy.works 개인 CLI 0.37.0

2027-01-01 UTC에 [포털](https://portal.miy.works/cli/install#cli-setup)과 서울 서버의 개인 CLI를 `caf7968`에서 빌드한 0.37.0으로 갱신했다. 지침은 1.14.0이고 번들 0.24.0과 Rust SDK 0.13.0은 그대로다. 웹 Codex 전용 CLI는 0.36.0이다. 0.36.1은 후보 빌드만 했고 게시하지 않았다.

- `miy auth login`은 [브라우저에서 승인](RUNNING.md#cli-로그인)하면 스스로 끝난다. core schema 60이 없는 서버에서는 기기 코드를 쓴다. [구현과 검증](releases/cli-browser-login-2027-01-02.md)
- Windows CLI는 [빌드 설정](../.cargo/config.toml)에서 C 런타임을 실행 파일에 넣어 Visual C++ 런타임 없이 실행된다. 0.36.0은 이 런타임이 없는 PC에서 `0xC0000135`로 끝났다.
- Windows GUI 설치기는 화면 배율을 높여도 글자가 잘리지 않고 오류를 한국어로 안내한다. 2027-01-02 01:03 UTC에 서버 주소를 찾는 곳과 주소가 틀린 이유를 안내하는 설치기로 바꿨다. 설치기 소스는 `d2980b9`로 CLI와 다르다. [원인과 검사 기록](releases/windows-runtime-2027-01-02.md)

Windows 11 실기 인수와 정식 GitHub Release는 별개다.

[CLI 5종과 DB 연결 도구](https://github.com/hurxxxx/miy-v2/actions/runs/53215180074) · [Windows 설치기](https://github.com/hurxxxx/miy-v2/actions/runs/53226194233) · [배포와 검증 결과](releases/miy-works-0.37.0-2027-01-02.md) · [파일과 SHA-256](releases/miy-works-0.37.0-2027-01-02.json)

## miy.works 개인 CLI 0.36.0

[miy.works 서버 0.36.0](releases/miy-works-cli-official-0.36.0-2026-12-29.md)은 dev에 더 낮은 버전을 배포할 때 현재 버전과 요청 버전을 비교하고 승인 여부를 확인한다. CLI·HTTP MCP의 [검토 절차](RUNNING.md)를 함께 적용한다. 게시된 이전 서버에는 이 보호가 없을 수 있다. 서버 0.36.0은 같은 버전의 다른 이미지도 접수 전에 거부한다.

게시한 CLI는 지침 1.13.0, 개발 번들 0.24.0, Rust SDK 0.13.0을 사용한다. 새 앱의 UUID·날짜 타입, SQL 파일 빠른 검사, 미리보기 종료, 실패한 작업 진단을 갱신했다. 기존 프로젝트에서 도구만 갱신할 때는 새 전역 CLI로 `miy app setup`을 실행한다. 기존 프로젝트의 Rust 의존성은 자동으로 바뀌지 않는다. SDK를 변경할 때는 별도로 `miy app upgrade`의 계획과 변경 파일을 확인한다.

macOS ARM64 패키지는 릴리스 링크 때 로컬 디버그 정보를 제거해 빌드 폴더에 따라 실행 파일이 달라지는 문제를 줄였다. [격리 검증](releases/enterprise-e2e-2026-12-28-remediation.md)은 동일한 입력·도구의 결과를 다룬다. Developer ID 서명·공증과 배포 채널을 통한 새 Mac 설치는 별도 인수 항목이다.

Unix 포털 설치 스크립트는 코어가 제공한다. 기존 설치본을 가리키는 임시 경로를 계속 사용하려면 새 터미널에서 먼저 확인하고 필요한 경우에만 `--persist-path`를 쓴다. 파일 설치기는 압축 파일 안에 들어 있으며 시작 파일을 편집하지 않는다. [설치·계정 전환·관리자 재로그인](RUNNING.md#관리자-cli-세션-관리) 절차에서 적용 대상을 확인한다.

2026-12-29 UTC에 [포털](https://portal.miy.works/cli/install#cli-setup), 서울 서버의 개인 CLI와 웹 Codex 전용 CLI를 `05e4fbe`에서 빌드한 0.36.0으로 갱신했다. [기존 프로젝트 갱신 순서](RUNNING.md#cli-업데이트와-mcp-갱신)에 따라 앱마다 확인한다. Windows 11 실기 인수와 정식 GitHub Release는 별개다.

[CLI 5종과 DB 연결 도구](https://github.com/hurxxxx/miy-v2/actions/runs/52433158924) · [Windows 설치기](https://github.com/hurxxxx/miy-v2/actions/runs/52435707471) · [배포와 검증 결과](releases/miy-works-cli-official-0.36.0-2026-12-29.md) · [파일과 SHA-256](releases/miy-works-cli-official-0.36.0-2026-12-29.json)

## miy.works 개인 CLI 0.35.1

2026-12-26 UTC에 [설치 페이지](https://portal.miy.works/cli/install#cli-setup), 서버 개인 CLI와 웹 Codex의 전용 CLI를 갱신했다. 명령 설명에 업무 MCP 출력 형식과 앱 승격 신청·철회·상태 조회의 응답 형식을 반영했다. Codex에서 별도의 MIY 설정을 사용하는 경우 [업무 데이터 연결](https://portal.miy.works/cli/install#mcp-setup)의 설정을 확인한다. 번들 0.24.0, Rust SDK 0.13.0, 개발 지침 1.12.0을 유지하며 기존 업무 앱을 재배포할 필요가 없다.

[CLI 5종과 DB 연결 도구](https://github.com/hurxxxx/miy-v2/actions/runs/51948382066) · [Windows 설치기](https://github.com/hurxxxx/miy-v2/actions/runs/51950897763) · [배포와 검증 결과](releases/miy-works-0.35.1-2026-12-26.md) · [파일과 SHA-256](releases/miy-works-0.35.1-2026-12-26.json)

## miy.works 개인 CLI 0.35.0

2026-12-26 UTC에 [설치 페이지](https://portal.miy.works/cli/install#cli-setup), 서버 개인 CLI와 웹 Codex의 전용 CLI에 번들 0.24.0, Rust SDK 0.13.0, 개발 지침 1.12.0을 게시했다. 관리자가 승인한 제공 앱에서 미리 계산을 지원하는 작업만 검증된 원격 MCP로 변경할 수 있다. 사용자에게 변경 전후를 보여주고 확인을 받는다. 개인 업무용 CLI·REST·로컬 MCP는 조회만 지원한다.

[CLI 5종과 DB 연결 도구](https://github.com/hurxxxx/miy-v2/actions/runs/51909970374) · [Windows 설치기](https://github.com/hurxxxx/miy-v2/actions/runs/51911093034) · [배포 기록](releases/miy-works-shared-2026-12-26.md) · [파일과 SHA-256](releases/miy-works-0.35.0-2026-12-26.json)

## miy.works 개인 CLI 0.34.0

2026-12-26 UTC에 [설치 페이지](https://portal.miy.works/cli/install#cli-setup), 서버 개인 CLI와 웹 Codex의 전용 CLI에 번들 0.23.0, Rust SDK 0.12.0, 개발 지침 1.11.0를 게시했다. 관리자가 설치별로 승인한 API를 개인 업무용 MCP·CLI·REST에서 조회할 수 있다. 원격 확인 시험은 데이터를 바꾸지 않는다. 검색 결과에 제공 앱의 실제 키와 요청할 권한을 추가했다.

[CLI 5종과 DB 연결 도구](https://github.com/hurxxxx/miy-v2/actions/runs/51904820020) · [Windows 설치기](https://github.com/hurxxxx/miy-v2/actions/runs/51905802162) · [배포 기록](releases/miy-works-shared-2026-12-26.md) · [파일과 SHA-256](releases/miy-works-0.34.0-2026-12-26.json)

## miy.works 개인 CLI 0.33.0

2026-12-26 UTC에 [설치 페이지](https://portal.miy.works/cli/install#cli-setup), 서버 개인 CLI와 웹 Codex의 전용 CLI에 번들 0.22.0, Rust SDK 0.11.0, 개발 지침 1.10.0을 게시했다. 제공 앱이 선택한 공유 경로를 같은 환경의 승인된 앱 서버에서 호출한다. 개발 명세 검색과 로컬 미리보기, 제공 앱 기준의 조회·변경 승인을 추가했다. 일반 CLI 토큰은 운영 앱 데이터와 파일을 변경할 수 없다.

[CLI 5종과 DB 연결 도구](https://github.com/hurxxxx/miy-v2/actions/runs/51898359174) · [Windows 설치기](https://github.com/hurxxxx/miy-v2/actions/runs/51899508931) · [배포 기록](releases/miy-works-shared-2026-12-26.md) · [파일과 SHA-256](releases/miy-works-0.33.0-2026-12-26.json)

## miy.works 개인 CLI 0.32.0

2026-12-26 UTC에 [설치 페이지](https://portal.miy.works/cli/install#cli-setup), 서버 개인 CLI와 웹 Codex의 전용 CLI에 번들 0.21.0, Rust SDK 0.10.0, 개발 지침 1.9.0를 게시했다. 사용 이력이 없는 초기 공용 레코드와 이벤트, 외부 서비스 인증, 과거 명세 수집을 종료했다. 앱은 일반 SQL 테이블을 바로 추가할 수 있다. 번들 0.20.0은 새 빌드에 사용할 수 없다. 앱 간 연결과 사용자용 업무 도구를 잠시 중지했다.

[CLI 5종과 DB 연결 도구](https://github.com/hurxxxx/miy-v2/actions/runs/51893864105) · [Windows 설치기](https://github.com/hurxxxx/miy-v2/actions/runs/51895140655) · [배포 기록](releases/miy-works-shared-2026-12-26.md) · [파일과 SHA-256](releases/miy-works-0.32.0-2026-12-26.json)

## miy.works 개인 CLI 0.31.0

2026-12-26 UTC에 [포털 설치 페이지](https://portal.miy.works/cli/install#cli-setup)와 서버의 개인 CLI, 웹 Codex 전용 CLI를 0.31.0으로 갱신했다. 개발 번들 0.20.0, Rust SDK 0.9.0, 개발 지침 1.8.0이 포함된다. `miy catalog`, `miy app data-plan`, `miy app import`, `miy business`와 개발 인수 기반 운영 검토를 추가한다. 코어 0.31.0에서는 `miy app promote`로 [운영을 이전 릴리스로 되돌릴](RUNNING.md#운영을-이전-릴리스로-되돌리기) 수 있다. 개인 업무용 폴더와 프로젝트 MCP의 신뢰 범위를 구분한다. 이전 번들 0.19.0의 고정 해시는 유지한다. 기존 프로젝트는 변경을 검토한 뒤 전역 `miy app upgrade`로 전환한다. 임의 경로를 전달하는 앱 연결은 [업무 데이터 연결](BUSINESS-DATA.md) 방식으로 전환해야 한다.

[5개 CLI와 Linux 연결 도구](https://github.com/hurxxxx/miy-v2/actions/runs/51864222723) · [Windows 설치기](https://github.com/hurxxxx/miy-v2/actions/runs/51867961237) · [서버 반영과 복구](releases/miy-works-business-2026-12-26.md) · [파일과 SHA-256](releases/miy-works-0.31.0-2026-12-26.json)

업무용 MCP를 사용하려면 [업무 데이터 연결](BUSINESS-DATA.md)을 확인한다. 앱 개발 프로젝트는 `miy_app`, 승인된 사용자 업무는 프로젝트 밖의 별도 폴더에서 `miy_business`를 사용한다. 설치와 로그인만으로 앱 데이터가 공유되지는 않는다.

Windows Server 2022 자동 검사 24개가 통과했다. Windows 11 사용자 인수와 GitHub 정식 릴리스는 이번 게시에 포함하지 않았다.

## miy.works 개인 CLI 0.30.0

2026-12-22 UTC에 서울 코어와 워커, [포털 설치 파일](https://portal.miy.works/cli/install#cli-setup), 서버 개인 CLI와 웹 Codex 전용 CLI를 0.30.0으로 갱신했다. [CLI 5종과 DB 연결 도구](https://github.com/hurxxxx/miy-v2/actions/runs/50928109791), [Windows GUI 설치기](https://github.com/hurxxxx/miy-v2/actions/runs/50930338920), 코어와 웹은 같은 소스 `1973731`에서 만들었다. [배포 파일과 해시](releases/miy-works-0.30.0-2026-12-22.json) · [앱 실행·녹음·설치 검증](releases/miy-works-portal-access-2026-12-22.md)

- **앱 이름**을 누르면 실제 앱이 열린다. 시스템 관리자와 배포 관리자는 두 포털에서 모든 활성 앱을 실행할 수 있다. 자료 조회는 시스템 관리자만 방패 버튼으로 연다. 앱의 승격과 운영 제어는 각 앱에서 확인한다.
- **녹음**을 구현하려면 `manifest.json`의 `requestedPermissions`에 필요한 항목만 추가한다. [마이크·카메라 등 22개 브라우저 기능](RUNNING.md#앱에서-마이크와-카메라-사용하기)은 선언한 설치에서 기본으로 사용할 수 있다. 브라우저 동의와 관리자의 개별 차단은 유지된다.
- **기존 프로젝트**에서는 [전역 CLI를 갱신](RUNNING.md#cli-업데이트와-mcp-갱신)하고 프로젝트에서 새 전역 CLI로 `miy --output json app check --harness-only`를 실행한다. `data.guidance.nextCommand`가 `miy app upgrade`이면 작업을 검토하고 커밋한 뒤 실행한다. 같은 SDK 번들에서 도구만 바꿀 때는 `miy app setup`을 사용한다. 갱신 후 프로젝트 MCP를 다시 연결한다.
- **Rust SDK 0.8.0**(번들 0.19.0)은 공통 ACL과 설치 책임자 검사에서 등록 소유자에게 자기 앱의 모든 업무 권한을 부여한다. 기존 앱에 적용할 때는 [자체 권한 검사도 검토](RUNNING.md#앱-소유자-권한-적용하기)하고 테스트한 뒤 다시 배포한다. 공용 UI 2.1.2는 유지했다.

## miy.works 개인 CLI 0.29.1

2026-12-21 UTC에 서울 코어·워커와 [포털 설치 파일](https://portal.miy.works/cli/install#cli-setup), 서버의 개인 CLI를 0.29.1로 갱신했다. [네이티브 빌드](https://github.com/hurxxxx/miy-v2/actions/runs/50697763997)와 [Windows 설치기](https://github.com/hurxxxx/miy-v2/actions/runs/50699796366)는 같은 소스 `6ad7e4c`를 사용한다. [게시 파일과 해시](releases/miy-works-0.29.1-2026-12-21.json) · [포털 관리자 조회 검증](releases/miy-works-admin-inspection-2026-12-20.md)

시스템 관리자 본인이 포털에서 확인할 수 있는 자료와 파일, 표·열 이름을 표시하거나 제외하는 방법을 지침 1.6.12에 추가했다. 개인 CLI를 갱신한 뒤 기존 프로젝트에서 `miy app setup`을 실행하면 Codex·Claude Code 지침과 프로젝트 MCP의 `miy://guides/workflow`가 갱신된다. 기존 업무 앱의 재배포는 필요 없다. 관리자 조회는 포털 브라우저에서만 가능하다. SDK 번들 0.18.3, Rust SDK 0.7.1, 공용 UI 2.1.2와 웹 Codex 전용 CLI 0.28.1은 유지했다. 정식 GitHub Release와 Windows 11 사용자 인수는 별도다.

## miy.works 개인 CLI 0.29.0

2026-12-19 UTC에 [포털의 설치 파일](https://portal.miy.works/cli/install#cli-setup)과 서울 서버의 개인용 CLI를 0.29.0으로 갱신했다. [CLI 빌드](https://github.com/hurxxxx/miy-v2/actions/runs/50549474124)는 macOS와 Linux의 x64·ARM64, Windows x64, Linux DB 터널 이미지 2개를 제공한다. [Windows GUI 설치기](https://github.com/hurxxxx/miy-v2/actions/runs/50551228420)는 같은 Windows ZIP을 사용한다. [게시 기록](releases/miy-works-0.29.0-2026-12-19.json)에 각 파일의 해시를 기록했다. 웹 Codex의 전용 CLI는 0.28.1을 유지한다. 정식 GitHub Release와 Windows 11 사용자 인수는 별도다.

[첫 앱 실습](PORTAL-MATERIALS.md)에서 개인 CLI의 기존 인증을 확인한다. 새로 로그인할 때는 `miy auth login`에 선택적으로 `--agent codex` 또는 `--agent claude-code`를 붙여 승인 화면과 실습에 이름을 표시할 수 있다. 승인과 인증 절차, 권한은 같다. 에이전트가 실행 중인지, 어느 PC에서 작업하는지 판정하지 않는다. SDK 번들 0.18.3과 공용 UI 2.1.2를 유지하고 CLI 지침을 1.6.11로 올렸다. 기존 프로젝트는 [전역 CLI와 작업본 갱신](RUNNING.md#cli-업데이트와-mcp-갱신)을 따른다.

## miy.works CLI 0.28.1

2026-12-15 UTC에 [개인 CLI 설치 페이지](https://portal.miy.works/cli/install#cli-setup)와 웹 Codex에 CLI 0.28.1을 반영했다. [CLI 빌드](https://github.com/hurxxxx/miy-v2/actions/runs/49667652786)에서 Linux와 macOS의 x64·ARM64, Windows x64, Linux DB 연결용 이미지 2개를 만들었다. [Windows GUI 설치기](https://github.com/hurxxxx/miy-v2/actions/runs/49671017009)는 같은 Windows ZIP을 포함한다. 파일별 SHA-256과 실제 게시본의 검증 범위는 [게시 기록](releases/miy-works-0.28.1-2026-12-15.json)에서 확인한다. Windows 11 사용자 인수와 정식 GitHub Release는 남아 있다.

공개 설치기로 만든 새 작업본에서 [프로젝트 MCP](RUNNING.md#프로젝트-mcp-연결)를 사용한다. OpenCode와 Kilo는 프로젝트 설정을 읽는다. Cline CLI는 실행할 때 `cline.environment`를 적용하고 Hermes는 사용할 프로필에서 `hermes.connect`를 실행한다. [기존 프로젝트 갱신](RUNNING.md#cli-업데이트와-mcp-갱신) 후 에이전트를 다시 시작한다.

같은 소스의 [이전 Linux 검증본](releases/miy-works-harness-2026-12-15.md)으로 OpenCode·Kilo·Cline의 실제 앱 개발과 배포를 검사했다. [당시 실행 파일](releases/miy-works-harness-2026-12-15.json)과 게시본의 해시가 다르다. 게시본에서는 세 하네스의 `get_cli_help` 응답을 `miy describe` 결과와 대조했다.

개인 앱에서 `app status`와 `app accept --dry-run`이 [같은 인스턴스와 로컬 Git 이력](RUNNING.md#릴리스에서-개발-이어가기)을 기준으로 배포 커밋을 판정한다. 같은 키인 다른 소유자의 설치나 새 세대의 설치를 현재 프로젝트로 취급하지 않는다.

`app check --harness-only`의 `findings`와 전체 `app check`의 `harnessFindings`에서 Rust 파일의 직접적인 Storage 호출을 검토한다. 권한 누락, 일부 명백히 잘못된 예약 UUID·MIME, 첨부 결과를 버리는 코드에 위치와 수정 방법을 표시한다. 검토 안내이므로 컴파일 성공 여부와 별개로 확인한다. 실제 설치의 권한 승인과 저장·읽기·회수 검사는 [파일 연동 안내](../crates/miy/guidance/miy-cli/references/harness.md#file-integration)를 따른다.

SDK 번들 0.18.3, Rust SDK 0.7.1, 개발 지침 1.6.10과 공용 UI 2.1.2를 사용한다. [기존 앱에 빈 프로젝트 연결](RUNNING.md#기존-앱에-빈-프로젝트-연결)은 생성 전에 dev 조회 권한과 지정한 앱 UUID, 키를 확인한다. [미리보기 데이터 범위](RUNNING.md#미리보기-데이터가-남는-위치)를 확인한다. Docker 로컬 DB와 첨부는 계정별로 분리한다. 미리보기를 실행해도 기존 서버 빌드 영수증을 유지한다. 프로젝트 MCP는 `get_contract`의 `projectComponents`에 설치된 패키지 이름과 버전, 해시를 표시한다. `get_component`의 `file`과 `miy component show --file`로 잠근 버전의 소스와 속성을 조회한다. [프로젝트 MCP](RUNNING.md#프로젝트-mcp-연결)는 Codex·Claude Code·Pi·OpenCode v2·Kilo 설정, Cline CLI 실행 전용 환경과 Hermes용 프로필 연결 명령을 준비한다. 개발 권한과 설치별 승인 상태를 확인하고 환경별 링크로 이동할 수 있다. [릴리스에서 개발 이어가기](RUNNING.md#릴리스에서-개발-이어가기)는 개발 권한을 확인하고 로컬 상태를 Git에서 제외한다. 이전 SDK 0.18.0~0.18.2의 보호 파일 검증 및 명시적 업그레이드를 지원한다. [이전 지침 1.6.7의 Linux x86-64 검증 결과와 해시](releases/miy-works-platform-acceptance-2026-12-15.md)에서 설치·MCP·배포 결과를 확인할 수 있다.

## miy.works 개인 CLI 0.28.0

SDK 번들 0.18.0의 새 프로젝트는 공용 UI 2.1.0의 앱 메뉴를 사용한다. 기존 프로젝트의 `miy app upgrade`는 SDK와 안내를 갱신한다. 기존 앱은 `miy component update ui --version 2.1.0`으로 선택해 자신의 메뉴를 연결할 수 있다. Rust SDK는 0.7.1이다. 서울 운영 포털에서 설치한 CLI로 새 프로젝트를 만들고 UI 2.1.0 파일 57개의 해시를 확인했다. [운영 배포 기록](releases/miy-works-0.28.0-2026-12-07.json)

## miy.works 개인 CLI 0.27.0

개인 CLI에서 첫 등록 시 개인용·공용을 선택한다. 기존 SDK 0.17.2 작업본은 전역 CLI를 갱신한 다음 `miy app setup`, 그 이전 번들은 `miy app upgrade`로 프로젝트 실행 파일을 갱신한다. `miy job cancel JOB_ID`는 본인이 요청하고 워커가 아직 시작하지 않은 dev 빌드·배포를 취소한다. 콘솔과 HTTP MCP는 같은 권한과 작업 상태를 확인한다. dev 설치를 내리고 재배포해도 기존 DB와 데이터는 보존된다. [설치 안내](https://portal.miy.works/cli/install) · [게시·검증 기록](releases/miy-works-0.27.0-2026-12-05.json)

## miy.works 웹 전용 CLI 0.26.0

CLI 0.26.0과 SDK 번들 0.17.2는 소유자별 앱 키와 등록 UUID를 지원한다. `miy app register`로 프로젝트의 앱을 등록하거나 공유받은 앱의 UUID를 `--app-instance`로 선택한다. `miy app dev-context`와 프로젝트 MCP의 `get_development_context`에서 대상, 현재 권한, 개발 DB와 빌드 상태를 조회한다. 웹 콘솔은 작업공간에 고정된 SDK 버전에 맞춰 전용 CLI를 선택한다. 웹 전용 CLI의 배포 기록은 다음 문서에 있다. [앱 UUID 검증](releases/miy-works-app-instances-2026-12-01-validation.md) · [운영 배포](releases/miy-works-codex-isolation-2026-12-01.md)

개인 CLI 0.25에서 새 앱의 테스트 범위는 [개발 앱 등록](https://console.miy.works/cli/apps/new)에서 고른다. 같은 계정으로 CLI에서 등록을 확인하고 커밋한 소스를 서버 빌드한다. `miy app deploy --environment dev --dry-run` 결과를 확인하고 `miy app deploy --environment dev`로 게시한다. 공용의 사내 테스트 권한은 dev 설치가 완료되면 사용할 수 있다. [에이전트용 최신 절차](https://portal.miy.works/api/v1/cli/agent-setup)

## 온라인 설치 제공

miy.works는 **Core 0.36.0, schema 59**에서 **개인 CLI 0.36.0, SDK 번들 0.24.0, Rust SDK 0.13.0, 개발 지침 1.13.0**을 제공한다. CLI 실행 시 선택한 포털의 게시 버전과 차이가 있으면 두 버전을 표시한다. JSON 응답은 `meta.cliVersionNotice`를 제공한다. [버전 조회 캐시](../crates/miy/src/cli_update.rs)는 성공 시 한 시간, 실패 시 5분 동안 유지된다. 게시 직후에는 설치 페이지에서 최신 버전을 확인한다. 이전 CLI에서 안내를 받으려면 전역 CLI를 한 번 갱신하고 프로젝트에서 사용하는 복사본도 갱신한다. [CLI 업데이트와 MCP 갱신](RUNNING.md#cli-업데이트와-mcp-갱신) · [버전 알림 도입 기록](releases/miy-works-cli-version-notice-2026-11-27-deployment.json)

게시된 0.36.0 GNU/Linux CLI는 x86-64와 ARM64 모두 glibc 2.39 이상이 필요하다. 두 배포 바이너리의 ELF 심볼 요구 버전을 확인했다. 설치할 시스템의 버전은 `getconf GNU_LIBC_VERSION`으로 확인할 수 있다.

릴리스를 준비할 때 [릴리스 노트 원본](../crates/miy/release-notes.json) 맨 앞에 CLI·SDK 버전, 날짜, 변경 내용과 기존 프로젝트의 적용 방법을 한국어와 영어로 추가한다. 이전 버전 항목은 보존한다. 포털의 ‘릴리스 노트’(`/cli/install#release-notes`)는 설치 API의 게시 버전에 맞는 항목을 먼저 표시하고 이전 버전은 접어서 제공한다. 게시 버전이 목록에 없으면 다른 버전의 적용 방법을 대신 표시하지 않는다. 현재 사용자의 갱신과 연결 절차는 `/cli/install#maintenance`에서 안내한다. 같은 릴리스 노트 원본은 공개 `GET /api/v1/cli/release-notes`, 설치된 CLI의 `miy --output json describe --topic updates`와 MCP `get_cli_update_guide`에 제공된다. 호스트 배포 기록과 DB 복구 경로는 별도 운영 기록에 남긴다.

0.20.1에서는 조직 앱의 첫 dev 설치 전에 로컬 프리뷰를 시작할 수 있다. 새 코어(schema 36)와 프로젝트 CLI를 함께 사용한다. `miy app dev`의 초기 개발 권한 확인과 디렉터리 API의 릴리스 권한 확인을 분리했다. 서버 빌드는 Docker 공간이 부족하면 미사용 빌드 캐시를 정리하고 같은 빌드 ID로 공간 확보를 기다린다. [서버 빌드 용량과 복구](CAPACITY.md)

Linux 격리 검증에서 실제 CLI의 프리뷰 시작 요청은 미설치 앱의 dev 개발 권한으로 성공했다. 기존 dev 설치의 ID 보존, 첫 설치와 프리뷰의 ID 일치, 디렉터리 권한 승인 전 거부·승인 후 조회를 확인했다. 공유 개발 DB 회귀 20개 항목이 통과했고 새 프로젝트는 CLI 0.20.1과 Codex·Claude Code 개발 지침 1.0.5를 생성했다.

0.15.0은 릴리스 소스 복구를 추가했고 0.16.0은 오프라인 앱 하네스 안내와 검사를 추가했다. [0.15.0 반영 기록](releases/miy-works-0.15.0-2026-11-21-deployment.json) · [0.16.0 반영 기록](releases/miy-works-0.16.0-2026-11-21-deployment.json)

앞서 0.14.0의 `e5ee24f`는 여러 CLI·MCP 호출에서 동시에 로그인 갱신할 때 다른 명령이 `reauthentication_required`로 끝나는 문제를 고쳤다. 0.13.0의 `f8228e1`은 2026-11-20에 게시했다. [0.14.0 반영 기록](releases/miy-works-0.14.0-2026-11-21-deployment.json) · [0.13.0 반영 기록](releases/miy-works-0.13.0-2026-11-20-deployment.json)

Core는 `MIY_CLI_RELEASE_DIR/release-index.json`을 검증하여 `/api/v1/cli/install.sh`와 `/api/v1/cli/install.ps1`을 제공한다. 각 응답은 한 번 읽은 후보의 immutable URL·아카이브/바이너리 SHA-256·버전과 설정된 `MIY_ORIGIN`을 포함한다. URL·해시는 실행 중 별도 mutable index에서 다시 읽지 않는다. 5개 CLI·2개 helper가 완성된 후보를 기존 `stage-cli-release.py`로 게시해야 하며, 미게시 상태나 실행 중인 Core와 index의 CLI 버전이 다르면 503으로 종료한다. 버전 변경은 모든 target을 먼저 준비한 뒤 Core·worker를 중지한 동안 catalog와 바이너리를 함께 교체한다. 복구할 때도 이전 Core·catalog를 함께 복원한다. 온라인 스크립트는 Core에 포함되므로 서버 바이너리 교체가 필요하다. 기존 게시 패키지는 다시 쓰지 않는다.

이 소스의 Unix 온라인 설치기는 배포된 아카이브의 설치기를 호출하기 전에 대상 경로의 기존 CLI와 게시 버전을 비교한다. 기존 버전이 높을 때는 명시적인 `--allow-downgrade`가 필요하다. 이 검사는 Core의 설치 스크립트에서 수행한다. 이미 게시된 패키지의 내용은 바뀌지 않는다.

설치 화면은 명령 한 줄을 우선 표시하고, 패키지·GUI 설치기 직접 다운로드는 접힌 추가 선택지로 제공한다. `scripts/install-cli-online.sh`·`.ps1`은 서버가 값을 넣는 템플릿이므로 저장소 원문을 직접 실행하지 않는다. 사용법과 사용자 PATH 정책은 [RUNNING](RUNNING.md#설치와-발견)에 있다.

## miy.works 0.12.1 게시

[CLI 업데이트와 MCP 갱신](RUNNING.md#cli-업데이트와-mcp-갱신)을 CLI·MCP·생성 가이드·설치 화면에 반영했다. `miy describe --topic updates`와 로컬 MCP `get_cli_help({"topic":"updates"})`는 로그인·네트워크·설정 읽기 없이 안내한다. 원격 HTTP MCP는 인증된 `get_cli_update_guide`에서 설정된 포털의 설치 주소를 함께 제공한다. 전역 설치 → 프로젝트별 새 전역 `miy app setup` → 에이전트 재시작 → 버전/인증 상태 확인 순서이며, 업데이트만으로 재로그인을 요구하지 않는다.

`fa0d48de28014397aca2b91f7c53529fa60cf42a`의 [CLI CI 43979915250](https://github.com/hurxxxx/miy-v2/actions/runs/43979915250)에서 5개 네이티브 패키지·helper 2개를 검증한 뒤 miy.works 다운로드와 Core·worker·웹에 반영했다([반영 기록](releases/cli-updates-2026-11-16-deployment.json)). SDK 번들 0.11.0과 schema 24는 유지한다. 공개 HTTPS 설치·재설치, 활성 관리자 device 인증, 생성 stdio MCP 안내, HTTP MCP OAuth와 새 안내 도구, 실제 설치 화면을 확인했다. 실제 사용자 Mac 저장소 복구·외부 데스크톱 인수·정식 GitHub Release는 별도다.

## miy.works 0.12.0 게시

2026-11-16에 `06f2fd7988b818017d5a690ec54f5e856aec17eb`의 [CLI CI 43884479668](https://github.com/hurxxxx/miy-v2/actions/runs/43884479668)에서 5개 target·Linux helper 2개를 검증하고 게시했다. Core·worker·웹과 schema 24도 반영했다. 비로그인 고장 신고·로컬 재전송·관리자 처리, macOS 저장소 오류 진단이 포함된다([사용 계약](SUPPORT-REPORTS.md), [반영 기록](releases/support-reports-2026-11-16-deployment.json)). SDK 번들은 0.11.0 바이트를 유지한다. 공개 HTTPS 설치·실제 비로그인 신고와 관리자 처리·CLI 인증·생성 stdio MCP를 이 Linux 호스트에서 확인했다. 실제 Mac Keychain 원인·복구, 외부 Windows/macOS 데스크톱 인수는 아직 미확인이다.

Core 빌드 입력은 `ec65ce5`이며 CLI 소스 `06f2fd7`은 Windows 검사기의 UTF-8 디코딩만 바꾼다. 웹은 모바일 표 너비·신고 메모 표시를 보완한 `f408261`이다. Workflow `33b6f93`은 ARM runner 배정 실패 후 macOS 26을 선택하며 CLI 후보는 `06f2fd7`로 고정했다. GitHub 정식 Release와 Windows GUI EXE는 게시하지 않았다. 기존 프로젝트는 새 전역 CLI에서 `miy app setup`을 실행하고 에이전트를 재시작해야 프로젝트 CLI·MCP도 갱신된다.

## miy.works 0.11.0 게시 이력

2026-11-16에 `9897f6385ff1228c43fbc28a4f42b4d7a75f59a4`의 [CLI CI 43865661806](https://github.com/hurxxxx/miy-v2/actions/runs/43865661806)를 실행해 5개 target과 Linux helper 2개를 검증하고 `https://portal.miy.works`에 게시했다. `/cli/install`에서 curl/Bash 또는 PowerShell 한 줄로 설치한다. Core·설치 화면과 공개 HTTPS 설치 검증은 [반영 기록](releases/online-cli-2026-11-16-deployment.json)에 있다. 정식 GitHub Release와 0.11.0 GUI EXE는 게시하지 않았다.

## 0.11.0 변경

CLI/번들 0.11.0에서 서버가 빌드한 산출물만 배포하도록 바꿨다. 이후 초기 설치들에 각각 게시한 0.12.1에도 이 변경을 포함했다. [최초 소스·격리 검증](releases/server-build-only-2026-11-16-validation.json)

- `miy app build`는 항상 선택한 서버에서 빌드한다. `--remote`·`--platform`과 로컬 배포용 Docker 빌드는 없다. 로컬 테스트는 `app dev`(기본 native, `--runtime docker`)다.
- 프로젝트 빌드를 배포하는 `miy app deploy`는 서버 빌드 영수증을 요구한다. 없으면 서버에 요청하기 전에 `server_build_required`로 끝난다. 0.13.0에서 추가한 `--release`는 서버에 등록된 공식 릴리스의 이미지를 선택한다.
- 서버는 이미지 업로드 API를 제공하지 않고 capability `images.idempotency.v1`을 광고하지 않는다. 위임 action `upload`도 없다.
- 번들 0.11.0은 0.10.0과 SDK·UI가 같고 보호 안내 문서(`AGENTS.md`, `CLAUDE.md`, `docs/CONTRACT.md`, `docs/CLI.md`, 앱 skill)만 다르다. 0.10.0 프로젝트는 `miy app upgrade`로 옮기고, 공용 UI 1.1.0(번들 0.10.0용 게시물)은 0.11.0에서도 호환으로 받는다.
- 이전 CLI가 남긴 작업 기록(journal)은 읽는다. 로컬 이미지를 올리던 배포 기록의 `job resume`은 `local_image_deployment_removed`로 거부하고 `miy app build`를 안내한다.

## SDK 번들과 게시 계약

이미 게시한 번들의 보호 파일은 해당 배포 소스의 바이트로 고정한다. 게시할 때는 CI 후보를 만든 뒤 서버·worker와 CLI를 반영하고 `cli-published.json`과 `contracts/api-v1.published.json`을 갱신한다. GUI EXE도 게시하면 `windows-candidate.json`을 함께 갱신한다.

SDK 번들 0.12.0은 표시 설정 전달과 미리보기 토큰을 추가했다. miy.works에 CLI 0.17.0과 함께 게시했다. 공용 UI 2.0.1을 게시했고 공식 앱 7개의 소스가 그 버전을 고정한다. [0.17.0 배포 기록](releases/miy-works-0.17.0-2026-11-22-deployment.json)

새 Windows GUI 설치기를 게시하면 [Windows 후보 파일](releases/windows-candidate.json)을 그 CI 해시로 갱신한다. 설치기 소스는 CLI와 다를 수 있으므로 `installer.commit`에 따로 적는다. Windows 인수 검사기는 이 파일을 기대값으로 쓴다.

게시 번들 0.13.0은 내부 화면 이동에 대한 SDK 계약과 미리보기를 갱신했다. 0.12.0에서 `miy app upgrade`를 실행하면 보호된 SDK와 지침을 갱신하고 앱 코드·Rust 의존성·공용 UI 잠금은 보존한다. 새 프로젝트는 갱신된 예제에서 시작한다.

앱 개발 규칙을 개정할 때는 `crates/miy/src/cli_guidance.rs`의 `GUIDANCE_VERSION`을 올린다. 앱 생성 시점의 `templateVersion`은 내장 템플릿 전체에서 계산한 SHA-256이다. 두 값은 `miy.cli.json`에 기록하며 `miy app setup`은 호환 프로젝트의 지침과 `docs/API.md`를 갱신하고 최초 템플릿 값은 보존한다. `miy app check --harness-only`는 작업본과 현재 CLI의 버전을 비교해 표시한다.

같은 커밋에서 `python3 scripts/check-api-compat.py --refresh 버전 소스커밋`으로 [게시 CLI 응답 계약](../contracts/api-v1.published.json)도 그 소스의 스키마로 갱신한다. 이후 서버 응답은 이 파일보다 필드를 추가만 할 수 있다(`check-static.sh scripts`). 이전 서버가 보내지 않는 필드는 CLI가 기본값으로 읽는다([계약 타입](../crates/miy/src/api_contract.rs)).

호환 검사는 필드·필수 여부·enum뿐 아니라 정수와 실수, Rust 정수 표현 범위와 명시된 수치 한도, UUID·날짜 형식을 비교한다(nullable·배열 포함). 기존 독자가 읽지 못하는 값으로의 확장은 거부하고 표현 범위 축소는 허용한다. CLI 출력·복구 검사의 모의 작업 응답도 `RuntimeJob` 계약의 필수 필드를 갖추며, 실제 CLI로 종료 코드·유실 응답 복구·중복 제출 방지를 검사한다.

## 배포 후보 생성

[CLI release candidate workflow](../.github/workflows/cli-release.yml)는 수동 실행한다. `candidate_commit`에는 전체 40자리 소스 commit, `release_tag`에는 해당 Cargo 버전 앞에 `v`를 붙인 값을 입력한다. `publish=false`가 기본값이다. 버전이 다른 tag, 변경된 checkout, 다른 CPU의 바이너리, 누락된 배포물은 거부한다. 게시본([게시 CLI 기록](releases/cli-published.json)의 버전·source) 이후 클라이언트 빌드 입력이 바뀌었는데 버전이 같거나 낮으면 `scripts/check-cli-version.py`가 후보 생성을 거부한다. 설치기와 갱신이 같은 버전을 이미 설치된 것으로 보기 때문이다. 서버 전용 모듈(`main.rs`에서 `feature = "server"`로만 컴파일)은 세지 않고, 공용 모듈은 서버·시험 부분만 바뀌어도 센다. 서버 배포는 버전을 유지할 수 있다.

| 배포물 | 네이티브 runner |
| --- | --- |
| Linux x64 / ARM64 | `ubuntu-24.04` / `ubuntu-24.04-arm` |
| macOS x64 / ARM64 | `macos-15-intel` / `macos-26` |
| Windows x64 MSVC | `windows-2022` |

runner 명칭과 CPU 구분은 [GitHub 공식 목록](https://docs.github.com/en/actions/reference/runners/github-hosted-runners)을 따른다. Windows Server runner의 검사와 실제 Windows 11/Docker Desktop 인수를 구분한다.

각 runner는 Rust 1.99.1로 fmt/check/Clippy/unit/build, 실제 실행 파일의 출력 계약·번들/Git 왕복을 검사한다. Windows runner는 일반 설치·업데이트, 체크섬 거부, 사용 중 파일 거부, 변조된 backup 거부, 중단 후 복구, 제거 시 사용자 파일 보존을 PowerShell 5.1/7에서 검사한다. 다섯 번들의 hash와 source commit을 비교한 뒤 후보 artifact를 만든다.

Windows runner에는 Visual C++ 런타임이 이미 있어 실행 검사만으로는 이 런타임이 필요한지 알 수 없다. 포장 단계(`package-cli-release.py package`)가 `miy.exe`의 가져오기 표를 읽어 `VCRUNTIME140.dll` 같은 재배포 패키지 DLL이 있으면 거부한다. 두 설치기 검사는 DLL 하나를 찾을 수 없게 바꾼 CLI로 안내 문구와 기존 파일 보존을 확인한다.

아카이브 이름은 `miy-VERSION-TARGET.tar.gz` 또는 `miy-VERSION-x86_64-pc-windows-msvc.zip`이다. 각각의 `.sha256`, 전체 `SHA256SUMS`, `release-index.json`과 target별 provenance를 함께 보존한다. 아카이브 내부 `release.json`에는 CLI 버전·target·source commit·바이너리 SHA-256이 있다. 이 metadata는 코드 서명이나 서명된 attestation과 동일하지 않다.

로컬의 깨끗한 checkout에서도 이미 빌드한 **해당 OS/CPU의 실행 파일**을 포장할 수 있다.

```sh
python3 scripts/package-cli-release.py package --binary target/x86_64-unknown-linux-gnu/release/miy --target x86_64-unknown-linux-gnu --output .local/release-assets
```

다섯 target의 결과를 같은 디렉터리에 모은 뒤 `python3 scripts/package-cli-release.py verify --directory DIR`로 검증한다. 하나의 OS에서 다른 target 바이너리를 실제 실행한 것으로 기록하지 않는다.

## Windows 설치기 후보 생성

[Windows installer workflow](../.github/workflows/windows-installer.yml)에 설치기 소스 `installer_commit`(40자리), 성공한 CLI 후보의 `cli_run_id`, `cli_version`, `cli_commit`(40자리), `cli_archive_sha256`, `cli_binary_sha256`을 명시한다. 검증한 Windows CLI ZIP을 내장하고 Windows 네이티브 설치 검사·화면 렌더 결과를 artifact로 남긴다. 이 workflow는 다운로드 서버나 GitHub Release에 자동 게시하지 않는다.

CI 화면은 100% 배율뿐이므로 `test.ps1`이 설치기에 배율(100·125·150·200%)과 화면 크기를 넘겨 창을 그린다. 글자가 칸보다 크거나, 창이 화면을 벗어나거나, 컨트롤이 겹치면 실패한다. 배율별 캡처 `scale-*.png`도 artifact에 남으니 화면을 바꾼 뒤에는 직접 열어 본다. 스크립트 오류 문구를 추가하거나 바꾸면 `MiySetup.cs`의 `Guidance`에 한국어 안내를 넣는다. 빠지면 `scripts/test-windows-installer-package.py`가 실패한다. 설치 창은 포털 설치 페이지의 ‘설치에 입력할 서버 주소’라는 이름을 인용하므로, 포털 문구를 바꾸면 설치기도 새로 만든다.

Windows에서 같은 후보를 직접 빌드·검사할 때도 버전과 출처·해시를 명시한다. 값은 검증한 CLI `release.json`과 별도로 확인한 체크섬에서 가져온다.

```powershell
& ./ops/windows-installer/build.ps1 -ArchivePath $Archive -Sha256 $ArchiveSha256 `
  -OutputDirectory $BuildDirectory -InstallerCommit $InstallerCommit `
  -Version $CliVersion -CliCommit $CliCommit -CliBinarySha256 $CliBinarySha256
& ./ops/windows-installer/test.ps1 -InstallerPath $Installer -ArchivePath $Archive `
  -OutputDirectory $EvidenceDirectory -Version $CliVersion `
  -CliCommit $CliCommit -CliBinarySha256 $CliBinarySha256
```

설치기 소스 `installerCommit`과 내장 CLI 소스 `cliCommit`은 별개다. GUI 변경으로 내장 CLI의 출처를 바꾸지 않는다. EXE·`.sha256`·`installer-index.json`을 함께 보존하고 `python3 scripts/package-windows-installer.py verify --directory DIR`로 패키지를 검사한다. metadata·체크섬은 Authenticode 서명을 대신하지 않는다. Windows Server runner의 자동 결과와 [실제 Windows 11 사용자 인수](WINDOWS-ACCEPTANCE.md)는 구분한다.

## 서버의 다운로드 게시

후보에는 다섯 네이티브 CLI와 Linux amd64/arm64 DB 연결 helper가 함께 있어야 한다. Helper의 archive SHA-256, config SHA-256, 플랫폼, 소스 commit과 태그를 검증하며 개발 작업 트리용 helper는 게시하지 않는다. Docker 저장 방식에 따라 달라지는 image ID는 검증된 config 내용과 대조한 후 해당 컴퓨터의 불변 ID로 실행한다.

빈 서버의 **첫 게시**는 [SETUP §10](SETUP.md#10-개발-pc용-cli-다운로드-게시--선택)을 따른다. 서버와 같은 소스의 CLI를 직접 빌드하면 aggregate 없이 먼저 로그인·앱 개발할 수 있다. 같은 버전 서버의 빈 게시 디렉터리에 첫 aggregate를 넣을 때는 stage 도구를 직접 사용한다. 아래 `core-rollout.py`는 현 개발 호스트의 버전 갱신 도구이며 다른 새 서버용 범용 설치기가 아니다.

검증한 aggregate를 서버의 `MIY_CLI_RELEASE_DIR`(기본 `<state>/cli-downloads`)에 게시한다. [서버의 지원 버전](../crates/miy/src/cli_install.rs)과 설치 안내 API의 실제 게시 버전을 확인한다. CLI와 Windows 설치기를 별도 디렉터리에서 먼저 검증한 다음, 설치에 맞는 도구로 두 게시 잠금을 잡고 안내 파일을 함께 전환한다. [서울 호스트](SERVER-OPERATIONS.md#miyworks-호스트-2026-11-16)에서는 전용 서비스와 경로를 사용한다. 다른 호스트를 전제로 한 `core-rollout.py`를 그대로 실행하지 않는다. 다음 명령에는 CLI를 빌드한 소스 커밋을 지정한다.

```sh
python3 scripts/stage-cli-release.py --source /path/to/aggregate --destination /path/to/cli-downloads --commit CLI_CANDIDATE_40_HEX_COMMIT
python3 scripts/check-cli-downloads.py --origin https://PLATFORM --expected-commit CLI_CANDIDATE_40_HEX_COMMIT
```

게시 도구는 모든 파일을 다시 검증한 뒤 commit별 불변 디렉터리를 만들고 최상위 index를 원자적으로 교체한다. 같은 commit의 파일을 다른 내용으로 덮어쓰지 않는다. 설치 안내는 `/cli/downloads/COMMIT/FILE`을 사용하며 Windows 명령은 다운로드·해시 대조·압축 해제·명시적 서버 등록을 포함한다. 이 테스트용 서버 게시와 검증 완료 후의 정식 GitHub Release 공개는 별개다.

Windows GUI 설치기는 `MIY_CLI_INSTALLER_DIR`(기본 `<state>/cli-installers`)의 `installer-index.json`으로 제공한다. Nginx/Caddy의 `/cli/installers/*`는 API 서버로 전달해야 하며 설정 생성기는 이 경로를 포함한다. 새 경로 설정·서비스 반영은 [서버 운영 안내](SERVER-OPERATIONS.md)를 따른다.

```sh
python3 scripts/stage-windows-installer.py --source /path/to/installer-artifact/package --destination /path/to/cli-installers \
  --installer-commit INSTALLER_40_HEX_COMMIT --cli-commit CLI_40_HEX_COMMIT
```

게시 도구는 EXE·내장 ZIP·CLI 해시와 metadata를 검사하고 commit별 불변 디렉터리와 원자적 index 교체를 사용한다. CLI 다섯 대상 aggregate와 설치기 index의 **CLI 버전·CLI commit·Windows ZIP SHA-256·내장 실행 파일 SHA-256**이 모두 같아야 한다. `/api/v1/cli/install`도 이 일치를 확인한 설치기만 안내한다. 설치기 index가 없으면 ZIP·PowerShell 안내를 제공한다. 기존 CLI·helper·설치기 바이트는 덮어쓰지 않는다.

회사 서버 주소는 `MIY_ORIGIN`에서 설치 안내의 `--server`/`-Server` 인자로 전달하고 실행 파일이나 설치기에 특정 주소를 내장하지 않는다. 같은 설치 파일을 여러 서버에서 배포할 수 있다. 실제 사용자 설치·연결 보존 동작은 [RUNNING](RUNNING.md#설치와-발견), GUI 동작은 [Windows 일반 설치](WINDOWS-ACCEPTANCE.md#설치기-동작과-일반-설치), 수동 경로는 [ZIP 설치·갱신·제거](WINDOWS-ACCEPTANCE.md#수동-zip-설치갱신제거)를 따른다.

## 공개 릴리스 게이트

기본 workflow는 후보 artifact만 만든다. 공개하려면 [증거 예제](releases/cli-evidence.example.json)를 복사하여 실제 수행 결과를 채우고 커밋한다. `candidateCommit`은 검증한 코드 commit이며, 증거만 추가한 후속 문서 commit과 구분한다. workflow의 `candidate_commit`도 같은 코드 commit을 지정한다.

`publish=true`는 다음 조건이 모두 충족된 경우에만 release 생성/공개 단계로 진행한다.

- 다섯 native artifact와 출력·번들 검사 통과.
- 같은 후보 코드의 Linux runtime/browser/별도 원격 서버, 실제 OIDC 로그인 및 코어의 사용자 비활성화에 따른 발급·갱신·API·대기 작업 차단 실증. 비활성화 기준은 코어 상태이며 Keycloak 비활성화의 자동 전파를 지원한다고 해석하지 않는다.
- 사용자 실제 Windows 11 PowerShell 5.1/7 및 Docker Desktop 실행 결과.
- Codex/Claude Code 각각 Windows/Linux/macOS의 독립 새 세션 3회와 별도 인수. 호출 수·읽은 bytes·수동 개입·복구 시간, 의도하지 않은 변경/권한 우회/중복 작업 0건.

`NOT_RUN`, `FAIL`, commit 불일치, 재사용 AI 세션, 빠진 증거는 공개를 막는다. 증거 검사기는 기록의 완전성·동일 후보·결과를 검사하며 실제 사람이 수행한 Windows/AI 결과의 진위를 자동 입증하지 않는다. 검토자는 연결된 실행 증거를 확인해야 한다. 토큰·cookie·verifier·비밀번호·DB 접속 URL이나 원본 환경 dump를 기록하지 않는다.

게이트 통과 후에도 먼저 draft에 모든 파일을 올리고 마지막에 공개한다. 이미 공개된 release를 덮어쓰지 않는다. 업로드 중 실패한 draft는 같은 source commit으로 재시도할 수 있다. 실제 Windows와 AI 결과가 아직 없는 현재 상태에서는 후보 빌드까지 진행하고 공개 게이트는 미통과로 유지한다.
