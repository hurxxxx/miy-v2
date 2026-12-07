# CLI 배포 후보와 Windows 설치기

CLI·Windows 설치기의 후보 빌드, 서버 다운로드 게시, 정식 GitHub Release 조건을 관리한다. 사용자 설치·개발은 [RUNNING](RUNNING.md), Windows GUI·수동 ZIP 설치와 실제 사용자 인수는 [WINDOWS-ACCEPTANCE](WINDOWS-ACCEPTANCE.md)를 따른다. 검사 종류는 [CHECKS](CHECKS.md), 버전별 과거 결과는 [CLI 검증 이력](archive/results/CLI-VALIDATION-MATRIX.md)에 모은다.

서버의 현재 [실행·인증 계약](APP-BOUNDARIES.md#확정-결정)은 prod 포털·dev 포털·관리/로그인 콘솔의 세 출처다. device CLI 승인은 콘솔에서만 처리하고 legacy 시작·승인·교환은 410 `cli_upgrade_required`로 종료했다. 호스트별 게시 CLI의 실제 연결 인수·현재 배포는 [운영 안내](SERVER-OPERATIONS.md)를, 경계 인수의 범위는 [경계 인수](APP-BOUNDARIES.md#경계-인수)를 따른다. 개발 단계의 구 형식 호환은 강제하지 않지만 게시 파일·해시는 불변이다. 후보 생성·서버 다운로드 게시·정식 공개는 서로 다른 단계다.

## miy.works 개인 CLI 0.28.0

SDK 번들 0.18.0의 새 프로젝트는 공용 UI 2.1.0의 앱 메뉴를 사용한다. 기존 프로젝트의 `miy app upgrade`는 SDK와 안내를 갱신한다. 기존 앱은 `miy component update ui --version 2.1.0`으로 선택해 자신의 메뉴를 연결할 수 있다. Rust SDK는 0.7.1이다. 서울 운영 포털에서 설치한 CLI로 새 프로젝트를 만들고 UI 2.1.0 파일 57개의 해시를 확인했다. [운영 배포 기록](releases/miy-works-0.28.0-2026-12-07.json)

## miy.works 개인 CLI 0.27.0

개인 CLI에서 첫 등록 시 개인용·공용을 선택한다. 기존 SDK 0.17.2 작업본은 전역 CLI를 갱신한 다음 `miy app setup`, 그 이전 번들은 `miy app upgrade`로 프로젝트 실행 파일을 갱신한다. `miy job cancel JOB_ID`는 본인이 요청하고 워커가 아직 시작하지 않은 dev 빌드·배포를 취소한다. 콘솔과 HTTP MCP는 같은 권한과 작업 상태를 확인한다. dev 설치를 내리고 재배포해도 기존 DB와 데이터는 보존된다. [설치 안내](https://portal.miy.works/cli/install) · [게시·검증 기록](releases/miy-works-0.27.0-2026-12-05.json)

## miy.works 웹 전용 CLI 0.26.0

CLI 0.26.0과 SDK 번들 0.17.2는 소유자별 앱 키와 등록 UUID를 지원한다. `miy app register`로 프로젝트의 앱을 등록하거나 공유받은 앱의 UUID를 `--app-instance`로 선택한다. `miy app dev-context`와 프로젝트 MCP의 `get_development_context`에서 대상, 현재 권한, 개발 DB와 빌드 상태를 조회한다. 웹 콘솔은 작업공간에 고정된 SDK 버전에 맞춰 전용 CLI를 선택한다. 웹 전용 CLI의 배포 기록은 다음 문서에 있다. [앱 UUID 검증](releases/miy-works-app-instances-2026-12-01-validation.md) · [운영 배포](releases/miy-works-codex-isolation-2026-12-01.md)

개인 CLI 0.25에서 새 앱의 테스트 범위는 [개발 앱 등록](https://console.miy.works/cli/apps/new)에서 고른다. 같은 계정으로 CLI에서 등록을 확인하고 커밋한 소스를 서버 빌드한다. `miy app deploy --environment dev --dry-run` 결과를 확인하고 `miy app deploy --environment dev`로 게시한다. 공용의 사내 테스트 권한은 dev 설치가 완료되면 사용할 수 있다. [에이전트용 최신 절차](https://portal.miy.works/api/v1/cli/agent-setup)

## 온라인 설치 제공

dwdcc.kr의 게시 버전은 **Core·CLI 0.13.0, SDK 번들 0.11.0, 코어 schema 25**다. CLI는 오프라인 `app source-pin`, 확인한 상태를 조건으로 한 배포·승격, 후임 담당자가 공식 릴리스 ID로 dev에 재배포하는 `app deploy --release`를 제공한다. 서버가 접수를 거절한 빌드는 같은 커밋으로 다시 요청할 수 있고, 응답만 유실된 요청은 기존 ID로 재개한다. [공식 앱 공급 절차](RUNNING.md#공식-앱-공급과-설치)

miy.works는 **Core·개인 CLI 0.28.0, schema 47, SDK 번들 0.18.0, Rust SDK 0.7.1, 개인 개발 지침 1.4.0**를 제공한다. CLI 실행 시 선택한 포털의 게시 버전과 차이가 있으면 두 버전을 표시한다. JSON 응답은 `meta.cliVersionNotice`를 제공한다. 이전 CLI에서 안내를 받으려면 전역 CLI를 한 번 갱신하고 프로젝트에서 사용하는 복사본도 갱신한다. [CLI 업데이트와 MCP 갱신](RUNNING.md#cli-업데이트와-mcp-갱신) · [운영 배포 기록](releases/miy-works-cli-version-notice-2026-11-27-deployment.json)

게시된 0.27.0 GNU/Linux CLI는 x86-64와 ARM64 모두 glibc 2.39 이상이 필요하다. 두 배포 바이너리의 ELF 심볼 요구 버전을 확인했다. 설치할 시스템의 버전은 `getconf GNU_LIBC_VERSION`으로 확인할 수 있다.

릴리스를 준비할 때 [릴리스 노트 원본](../crates/miy/release-notes.json) 맨 앞에 CLI·SDK 버전, 날짜, 변경 내용과 기존 프로젝트의 적용 방법을 한국어와 영어로 추가한다. 이전 버전 항목은 보존한다. 같은 데이터가 설치 화면의 ‘업데이트와 연결 관리’, 공개 `GET /api/v1/cli/release-notes`, 설치된 CLI의 `miy --output json describe --topic updates`와 MCP `get_cli_update_guide`에 제공된다. 호스트 배포 기록과 DB 복구 경로는 별도 운영 기록에 남긴다.

0.20.1에서는 조직 앱의 첫 dev 설치 전에 로컬 프리뷰를 시작할 수 있다. 새 코어(schema 36)와 프로젝트 CLI를 함께 사용한다. `miy app dev`의 초기 개발 권한 확인과 디렉터리 API의 릴리스 권한 확인을 분리했다. 서버 빌드는 Docker 공간이 부족하면 미사용 빌드 캐시를 정리하고 같은 빌드 ID로 공간 확보를 기다린다. [서버 빌드 용량과 복구](CAPACITY.md)

Linux 격리 검증에서 실제 CLI의 프리뷰 시작 요청은 미설치 앱의 dev 개발 권한으로 성공했다. 기존 dev 설치의 ID 보존, 첫 설치와 프리뷰의 ID 일치, 디렉터리 권한 승인 전 거부·승인 후 조회를 확인했다. 공유 개발 DB 회귀 20개 항목이 통과했고 새 프로젝트는 CLI 0.20.1과 Codex·Claude Code 개발 지침 1.0.5를 생성했다.

0.15.0은 릴리스 소스 복구를 추가했고 0.16.0은 오프라인 앱 하네스 안내와 검사를 추가했다. [0.15.0 반영 기록](releases/miy-works-0.15.0-2026-11-21-deployment.json) · [0.16.0 반영 기록](releases/miy-works-0.16.0-2026-11-21-deployment.json)

앞서 0.14.0의 `e5ee24f`는 여러 CLI·MCP 호출에서 동시에 로그인 갱신할 때 다른 명령이 `reauthentication_required`로 끝나는 문제를 고쳤다. 0.13.0의 `f8228e1`은 2026-11-20에 게시했다. [0.14.0 반영 기록](releases/miy-works-0.14.0-2026-11-21-deployment.json) · [0.13.0 반영 기록](releases/miy-works-0.13.0-2026-11-20-deployment.json)

Core는 `MIY_CLI_RELEASE_DIR/release-index.json`을 검증하여 `/api/v1/cli/install.sh`와 `/api/v1/cli/install.ps1`을 제공한다. 각 응답은 한 번 읽은 후보의 immutable URL·아카이브/바이너리 SHA-256·버전과 설정된 `MIY_ORIGIN`을 포함한다. URL·해시는 실행 중 별도 mutable index에서 다시 읽지 않는다. 5개 CLI·2개 helper가 완성된 후보를 기존 `stage-cli-release.py`로 게시해야 하며, 미게시 상태나 실행 중인 Core와 index의 CLI 버전이 다르면 503으로 종료한다. 버전 변경은 모든 target을 먼저 준비한 뒤 Core·worker를 중지한 동안 catalog와 바이너리를 함께 교체한다. 복구할 때도 이전 Core·catalog를 함께 복원한다. 온라인 스크립트는 Core에 포함되므로 서버 바이너리 교체가 필요하다. 기존 게시 패키지는 다시 쓰지 않는다.

설치 화면은 명령 한 줄을 우선 표시하고, 패키지·GUI 설치기 직접 다운로드는 접힌 추가 선택지로 제공한다. `scripts/install-cli-online.sh`·`.ps1`은 서버가 값을 넣는 템플릿이므로 저장소 원문을 직접 실행하지 않는다. 사용법과 사용자 PATH 정책은 [RUNNING](RUNNING.md#설치와-발견)에 있다.

## dwdcc.kr 0.13.0 게시

2026-11-18에 `f8228e1c583264fab22cc9847d47e614212a5751`에서 빌드한 CLI 5종과 Linux DB 연결 helper 2종, 같은 Windows CLI를 내장한 GUI 설치기를 사내 포털에 게시했다. 공개 다운로드 파일의 해시를 CI 산출물과 대조하고 Linux에서 온라인 설치·재설치를 확인했다. [설치 안내](https://portal.dwdcc.kr/cli/install) · [CLI CI 44309765293](https://github.com/hurxxxx/miy-v2/actions/runs/44309765293) · [설치기 CI 44312595757](https://github.com/hurxxxx/miy-v2/actions/runs/44312595757) · [배포 기록](releases/dwdcc-0.13.0-2026-11-18-deployment.json)

버전 검사기는 게시 CLI의 버전과 출처를 기준으로 다음 빌드를 검증한다. Windows Server 2022에서는 새 설치기의 설치·갱신·보존·제거·화면 검사 24개가 통과했다. Windows 11 사용자 인수와 정식 GitHub Release 공개는 대기 중이다. [게시 CLI 명세](releases/cli-published.json) · [Windows 후보 명세](releases/windows-candidate.json) · [Windows 인수 절차](WINDOWS-ACCEPTANCE.md)

## miy.works 0.12.1 게시

[CLI 업데이트와 MCP 갱신](RUNNING.md#cli-업데이트와-mcp-갱신)을 CLI·MCP·생성 가이드·설치 화면에 반영했다. `miy describe --topic updates`와 로컬 MCP `get_cli_help({"topic":"updates"})`는 로그인·네트워크·설정 읽기 없이 안내한다. 원격 HTTP MCP는 인증된 `get_cli_update_guide`에서 설정된 포털의 설치 주소를 함께 제공한다. 전역 설치 → 프로젝트별 새 전역 `miy app setup` → 에이전트 재시작 → 버전/인증 상태 확인 순서이며, 업데이트만으로 재로그인을 요구하지 않는다.

`fa0d48de28014397aca2b91f7c53529fa60cf42a`의 [CLI CI 43979915250](https://github.com/hurxxxx/miy-v2/actions/runs/43979915250)에서 5개 네이티브 패키지·helper 2개를 검증한 뒤 miy.works 다운로드와 Core·worker·웹에 반영했다([반영 기록](releases/cli-updates-2026-11-16-deployment.json)). SDK 번들 0.11.0과 schema 24는 유지한다. 공개 HTTPS 설치·재설치, 활성 관리자 device 인증, 생성 stdio MCP 안내, HTTP MCP OAuth와 새 안내 도구, 실제 설치 화면을 확인했다. 실제 사용자 Mac 저장소 복구·외부 데스크톱 인수·정식 GitHub Release는 별도다.

## miy.works 0.12.0 게시

2026-11-16에 `06f2fd7988b818017d5a690ec54f5e856aec17eb`의 [CLI CI 43884479668](https://github.com/hurxxxx/miy-v2/actions/runs/43884479668)에서 5개 target·Linux helper 2개를 검증하고 게시했다. Core·worker·웹과 schema 24도 반영했다. 비로그인 고장 신고·로컬 재전송·관리자 처리, macOS 저장소 오류 진단이 포함된다([사용 계약](SUPPORT-REPORTS.md), [반영 기록](releases/support-reports-2026-11-16-deployment.json)). SDK 번들은 0.11.0 바이트를 유지한다. 공개 HTTPS 설치·실제 비로그인 신고와 관리자 처리·CLI 인증·생성 stdio MCP를 이 Linux 호스트에서 확인했다. 실제 Mac Keychain 원인·복구, 외부 Windows/macOS 데스크톱 인수는 아직 미확인이다.

Core 빌드 입력은 `ec65ce5`이며 CLI 소스 `06f2fd7`은 Windows 검사기의 UTF-8 디코딩만 바꾼다. 웹은 모바일 표 너비·신고 메모 표시를 보완한 `f408261`이다. Workflow `33b6f93`은 ARM runner 배정 실패 후 macOS 26을 선택하며 CLI 후보는 `06f2fd7`로 고정했다. GitHub 정식 Release와 Windows GUI EXE는 게시하지 않았다. 기존 프로젝트는 새 전역 CLI에서 `miy app setup`을 실행하고 에이전트를 재시작해야 프로젝트 CLI·MCP도 갱신된다.

## miy.works 0.11.0 게시 이력

2026-11-16에 `9897f6385ff1228c43fbc28a4f42b4d7a75f59a4`의 [CLI CI 43865661806](https://github.com/hurxxxx/miy-v2/actions/runs/43865661806)를 실행해 5개 target과 Linux helper 2개를 검증하고 `https://portal.miy.works`에 게시했다. `/cli/install`에서 curl/Bash 또는 PowerShell 한 줄로 설치한다. Core·설치 화면과 공개 HTTPS 설치 검증은 [반영 기록](releases/online-cli-2026-11-16-deployment.json)에 있다. 정식 GitHub Release와 0.11.0 GUI EXE는 게시하지 않았다.

## dwdcc.kr 0.12.1 게시

2026-11-17 [0.12.1 반영](releases/dwdcc-0.12.1-2026-11-17-deployment.json)으로 `https://portal.dwdcc.kr/cli/install`에 같은 `fa0d48d`의 CLI 5종·helper 2종과 새 Windows GUI 설치기를 게시했다. CLI 원본은 CI 43979915250이며 바이트를 다시 만들지 않았다. GUI 설치기는 [CI 44034693750](https://github.com/hurxxxx/miy-v2/actions/runs/44034693750)에서 같은 CLI를 내장해 검증했다. Core·worker·웹은 배포 도구 보완을 포함한 `09dca97`, 버전 0.12.1·SDK 번들 0.11.0·schema 24다.

공개 패키지 7개와 EXE·체크섬을 CI 기대값과 대조하고 실제 Linux 온라인 설치·재설치, 일반 OIDC/CLI/stdio·HTTP MCP, 설치 화면의 업데이트·복사 안내를 확인했다. 당시 Windows Server 2022 CI 24항목은 PASS이며 Windows 11 사용자 인수는 NOT_RUN이었다. 기존 0.10.0 게시 파일은 보존했다.

## 기존 v2.dwdcc.kr 0.10.0 게시

아래는 과거 0.10.0 게시 이력이다. 2026-11-17에 주소 전환 후 별도 0.12.1 갱신을 수행했으며, 0.10.0 파일은 이전 commit 디렉터리에 보존한다. [서버 운영 안내](SERVER-OPERATIONS.md)

`9133d700369c43b11abeee1738541e6abda5b4d6`의 [CLI CI 43672504526](https://github.com/hurxxxx/miy-v2/actions/runs/43672504526)(5개 target과 Linux DB 연결 helper 2개, 공개 Release 없음)와 같은 CLI 출처·해시로 만든 [설치 파일 CI 43674150699](https://github.com/hurxxxx/miy-v2/actions/runs/43674150699)를 검증했다. 2026-11-15 서버 0.10.0·schema 23과 함께 [현재 설치 안내](https://portal.dwdcc.kr/cli/install)에 게시했다([0.10.0 반영 기록](releases/pilot-0.10.0-2026-11-15-deployment.json)). SDK 번들 0.10.0은 G4 디렉터리·공통 ACL·작은 첨부의 typed SDK(Rust SDK 0.4.0)를 포함하고, 새 프로젝트는 공용 UI 1.1.0을 기본으로 설치한다. 기존 0.9.0 앱은 `miy app upgrade`로 명시적으로 옮긴다. 0.9.0 CLI·번들·UI 1.0.1 바이트는 그대로 보존한다.

게시 CLI로 실서버에 새 앱을 만들어 서버 빌드·dev 배포·프레임 표시까지 확인했다(같은 Linux 호스트, [pilot 흐름](SERVER-OPERATIONS.md#5-실제-연결-확인)). Windows 11 사용자 인수는 [현재 후보 절차](WINDOWS-ACCEPTANCE.md)를 쓰며 아직 `NOT_RUN`이다. 이전 게시는 [0.9.0 배포 기록](releases/cli-0.9.0-2026-11-13-deployment.json), [0.7.0 배포 기록](releases/core-0.7.0-deployment.json)에 있다. 0.10.0 보호 파일 명세(`crates/miy/bundles/0.10.0.json`)는 게시 소스 `9133d70`의 바이트로 추가했다(같은 생성 규칙으로 `173c6d5`에서 만든 결과가 기존 0.9.0 명세와 바이트까지 같음을 확인).

## 0.11.0 변경

CLI/번들 0.11.0에서 서버가 빌드한 산출물만 배포하도록 바꿨다. 이후 miy.works와 dwdcc.kr에 각각 게시한 0.12.1에도 이 변경을 포함했다. [최초 소스·격리 검증](releases/server-build-only-2026-11-16-validation.json)

- `miy app build`는 항상 선택한 서버에서 빌드한다. `--remote`·`--platform`과 로컬 배포용 Docker 빌드는 없다. 로컬 테스트는 `app dev`(기본 native, `--runtime docker`)다.
- 프로젝트 빌드를 배포하는 `miy app deploy`는 서버 빌드 영수증을 요구한다. 없으면 서버에 요청하기 전에 `server_build_required`로 끝난다. 0.13.0에서 추가한 `--release`는 서버에 등록된 공식 릴리스의 이미지를 선택한다.
- 서버는 이미지 업로드 API를 제공하지 않고 capability `images.idempotency.v1`을 광고하지 않는다. 위임 action `upload`도 없다.
- 번들 0.11.0은 0.10.0과 SDK·UI가 같고 보호 안내 문서(`AGENTS.md`, `CLAUDE.md`, `docs/CONTRACT.md`, `docs/CLI.md`, 앱 skill)만 다르다. 0.10.0 프로젝트는 `miy app upgrade`로 옮기고, 공용 UI 1.1.0(번들 0.10.0용 게시물)은 0.11.0에서도 호환으로 받는다.
- 이전 CLI가 남긴 작업 기록(journal)은 읽는다. 로컬 이미지를 올리던 배포 기록의 `job resume`은 `local_image_deployment_removed`로 거부하고 `miy app build`를 안내한다.

## SDK 번들과 게시 계약

이미 게시한 번들의 보호 파일은 해당 배포 소스의 바이트로 고정한다. 게시할 때는 CI 후보를 만든 뒤 서버·worker와 CLI를 반영하고 `cli-published.json`과 `contracts/api-v1.published.json`을 갱신한다. GUI EXE도 게시하면 `windows-candidate.json`을 함께 갱신한다.

SDK 번들 0.12.0은 표시 설정 전달과 미리보기 토큰을 추가했다. miy.works에 CLI 0.17.0과 함께 게시했다. 공용 UI 2.0.1을 게시했고 공식 앱 7개의 소스가 그 버전을 고정한다. [0.17.0 배포 기록](releases/miy-works-0.17.0-2026-11-22-deployment.json)

새 Windows GUI 설치기를 게시하면 [Windows 후보 파일](releases/windows-candidate.json)을 그 CI 해시로 갱신한다. Windows 인수 검사기는 이 파일을 기대값으로 쓴다.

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

아카이브 이름은 `miy-VERSION-TARGET.tar.gz` 또는 `miy-VERSION-x86_64-pc-windows-msvc.zip`이다. 각각의 `.sha256`, 전체 `SHA256SUMS`, `release-index.json`과 target별 provenance를 함께 보존한다. 아카이브 내부 `release.json`에는 CLI 버전·target·source commit·바이너리 SHA-256이 있다. 이 metadata는 코드 서명이나 서명된 attestation과 동일하지 않다.

로컬의 깨끗한 checkout에서도 이미 빌드한 **해당 OS/CPU의 실행 파일**을 포장할 수 있다.

```sh
python3 scripts/package-cli-release.py package --binary target/x86_64-unknown-linux-gnu/release/miy --target x86_64-unknown-linux-gnu --output .local/release-assets
```

다섯 target의 결과를 같은 디렉터리에 모은 뒤 `python3 scripts/package-cli-release.py verify --directory DIR`로 검증한다. 하나의 OS에서 다른 target 바이너리를 실제 실행한 것으로 기록하지 않는다.

## Windows 설치기 후보 생성

[Windows installer workflow](../.github/workflows/windows-installer.yml)에 설치기 소스 `installer_commit`(40자리), 성공한 CLI 후보의 `cli_run_id`, `cli_version`, `cli_commit`(40자리), `cli_archive_sha256`, `cli_binary_sha256`을 명시한다. 검증한 Windows CLI ZIP을 내장하고 Windows 네이티브 설치 검사·화면 렌더 결과를 artifact로 남긴다. 이 workflow는 다운로드 서버나 GitHub Release에 자동 게시하지 않는다.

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

검증한 aggregate 디렉터리를 서버의 `MIY_CLI_RELEASE_DIR`(기본 `<state>/cli-downloads`)에 게시한다. 설치 안내는 서버 자신의 버전과 같은 CLI만 제공하므로, CLI 버전이 바뀌는 게시는 아래 도구로 운영 디렉터리와 분리된 staging에 먼저 놓고 `core-rollout.py apply --cli-downloads … --cli-installers …`로 같은 버전의 서버와 함께 반영한다([배포 도구](SERVER-OPERATIONS.md#7-배포-도구)). 같은 버전의 파일을 다시 게시할 때만 운영 디렉터리를 직접 대상으로 한다. core 도구는 중지 전에 별도 후보를 복사·완전 검증하고 그 바이트만 게시한다. 두 stage 도구의 `.publish.lock`을 함께 사용하므로 core 배포·복구와 직접 게시가 겹치지 않는다. 다음 명령의 commit은 CLI 후보 소스이며, 이후 서버 전용 수정이나 증거 문서 commit과 혼동하지 않는다.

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
