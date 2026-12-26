# miy.works 0.31.0 배포와 검증

2026-12-26 UTC · 서울 공용 플랫폼 · [배포 파일과 검증 수치](miy-works-0.31.0-2026-12-26.json) · [업무 데이터 연결 방법](../BUSINESS-DATA.md) · [서버 운영](../SERVER-OPERATIONS.md#miyworks-호스트-2026-11-16)

코어와 워커를 0.31.0으로 갱신하고 DB 스키마를 47에서 53으로 올렸다. 포털, 개발 포털, 관리자 콘솔, 앱 프레임, 웹 Codex와 CLI 설치 파일도 반영했다. 코어를 중지한 시각은 한국 시각 09시 04분 28초였고, 재기동 후 응답과 CLI 확인까지 2.648초 걸렸다. 웹 Codex는 이후 별도로 교체했다.

## 사용자가 확인할 곳

- [관리 콘솔의 업무 데이터 연결](https://console.miy.works/admin/business)에서 제공 앱, 환경, 자료, 대상, 작업과 필드를 검토한다. dev와 prod의 승인은 각각 관리한다.
- [포털의 본인 연결](https://portal.miy.works/settings/business)에서 사용자가 허용된 범위 안에서 자신의 CLI 세션 또는 원격 클라이언트를 선택한다. 연결을 승인하기 전에는 업무용 CLI와 MCP의 검색 결과가 비어 있다.
- [CLI 설치 페이지](https://portal.miy.works/cli/install#cli-setup)에서 0.31.0을 설치한다. 새 앱은 개발 번들 0.20.0, Rust SDK 0.9.0, 지침 1.8.0, 공용 UI 2.1.2를 사용한다. 기존 앱의 전환은 [CLI 갱신 절차](../RUNNING.md#cli-업데이트와-mcp-갱신)를 따른다.

이번 반영에서 업무 앱을 재배포하거나 운영으로 승격하지 않았다. 기존 앱의 자료가 자동으로 공개되지 않는다. 반영 후 관리자 연결, 사용자 연결, 운영 승격 신청은 모두 0건이었다.

## 반영한 소스

| 대상 | 기준 |
| --- | --- |
| 공통 기능과 검토 반영 | `dbf1bc0`, `aecd8a3`, `8eba799`. [업무 데이터 구현 검사](business-data-2026-12-25.md)와 [후속 검토](platform-review-2026-12-25.md)는 당시 작업본의 결과다. |
| 코어, 워커, 포털, 프레임, 웹 Codex, CLI와 설치기 | `8600d41a39c1d5a8c028418e87daaf1fddefc4d0`. Windows의 전용 폴더 생성과 사이트 브랜딩 응답의 프레임 보호를 보완했다. |
| Nginx | `ee07e42`. 포털·개발·관리 화면의 첫 HTML을 다시 확인하도록 설정했다. 버전이 붙은 자산의 캐시 방식은 유지했다. |
| CLI 출력 검사 | `7a89934`. 테스트가 현재 작업의 실행 신호를 확인한 뒤 중단을 요청하도록 고쳤다. 배포 바이너리의 입력은 바뀌지 않았다. |

## 실행한 명령과 결과

Cargo, pnpm과 개인용 개발 도구는 `miy` 계정에서 실행했다. 서버 관리 명령은 `MIY_STATE_DIR=/srv/miy-prod`와 `MIY_DATABASE_CONTAINER=miy-prod-postgres-1`을 지정했다. 아래에는 명령 이름과 주요 옵션을 기록했다. 임시 검사 경로와 인증 입력은 생략했다.

| 단계 | 명령과 확인 내용 | 결과 |
| --- | --- | --- |
| 코어 | `cargo build --release --locked --offline --workspace`, `cargo test --workspace --locked --offline`, 같은 테스트의 `--no-default-features` 실행 | PASS. 기본 구성은 346개와 6개 통과, 15개 무시. 별도 구성은 198개와 6개 통과, 2개 무시. 두 구성에는 중복 검사가 있다. |
| 웹 빌드 | `pnpm brand check --built`, `pnpm typecheck`, 각 웹 패키지의 `vite build --mode production` | PASS. 분리한 출력 폴더에서 두 차례 빌드한 플랫폼, 프레임, 웹 Codex의 결과가 일치했다. |
| 설정 | `scripts/bootstrap.py --profile server --check`, `scripts/check-server-config.py`의 프록시 검사, `nginx -t` | PASS. HTTP·HTTPS·호스트 패턴 검사를 통과했다. 앱 프레임·개발 포털·콘솔 주소·파일 경로 검사 69개와 주소·인증·웹 Codex 등록 검사 10개를 실행했다. |
| 개인 CLI | `scripts/check-cli-install.py`, `scripts/check-cli-output.py`, `scripts/check-cli-reports.py`, `scripts/check-bundle-portability.py`, 이전 CLI를 지정한 `node scripts/check-cli-guidance.mjs` | PASS. Linux 신규 설치와 0.30.0에서의 전환, 프로젝트 MCP, 사용자 코드와 기존 SQL·의존성·연결 대상의 보존을 확인했다. |
| 배포 파일 | [CLI 빌드](https://github.com/hurxxxx/miy-v2/actions/runs/51864222723), [Windows 설치기](https://github.com/hurxxxx/miy-v2/actions/runs/51867961237), `scripts/stage-cli-release.py`와 `scripts/stage-windows-installer.py` 각각 2회 | PASS. macOS와 Linux의 Intel 계열·ARM64, Windows x64 CLI, Linux 연결 도구 2종, Windows EXE를 검증했다. Windows Server 2022에서 설치기 검사 24개가 통과했다. 이전 배포 경로도 유지했다. |
| 복구 준비 | `systemctl start miy-prod-online-backup.service`, `sha256sum -c`, 통신을 차단한 PostgreSQL 18.3의 `pg_restore`와 `miy migrate` 2회 | PASS. 코어와 인증 DB를 복원했다. 코어 원래 테이블 69개의 기존 열과 42,572행에서 변경이 없었다. 실제 전환 직전의 별도 덤프도 보관했다. |
| 인증과 서비스 | `scripts/configure-identity.py --platform-access-only`, `ops/codex-console/register-client.py`, 실제 코어 마이그레이션과 서비스 재시작, `ops/codex-console/update_installed.py`의 `apply` | PASS. 업무용 OAuth 리소스 2개, 범위 3개, 웹 클라이언트 두 곳의 인증 시각과 로그아웃 설정을 확인했다. 실행 파일, 웹 Codex의 SQLite와 복구본, 기존 번들 12개와 새 번들을 대조했다. |
| HTTPS | 네 출처를 실제 TLS로 조회하고 배포 파일과 SHA-256 대조 | PASS. 포털·개발·관리 각 121개와 웹 Codex 364개가 일치했다. 등록된 실행 프레임 18곳의 런타임 버전과 대표 프레임의 자산 109개를 확인했다. 다른 출처의 접근, 익명 업무 API와 MCP, 포털 밖의 업무 엔드포인트를 차단했다. |
| 다운로드와 재설치 | `scripts/check-cli-downloads.py --origin https://portal.miy.works --expected-commit 8600d41a39c1d5a8c028418e87daaf1fddefc4d0`, 설치 스크립트 원문과 고정 해시 대조 | PASS. CLI와 연결 도구 7개 총 277,944,682바이트 및 별도 Windows 설치기를 확인했다. 임시 홈 두 곳에서 각각 Linux 설치, 재설치, 앱 생성을 수행했다. |
| 실제 계정 | `scripts/check-platform-connection.mjs`에서 관리자 용도와 추가 검사만 조정한 일회용 사본, `node ops/codex-console/check-browser.mjs` | PASS. 관리자 계정으로 30개 항목을 통과했다. 웹 Codex 전용 검사에서는 실제 로그인 진입 1개와 모의 응답을 사용한 화면 동작 18개를 확인했다. |
| 새 로컬 앱 | `miy app init`, 프로젝트 MCP, `miy component sync`와 `check`, 프로젝트의 `.miy-tools/miy --no-input --output json app check` | PASS. 서버와 프로젝트의 UI 해시 및 버튼 소스, 7종 에이전트 설정, Rust 테스트와 UI 빌드 등을 확인했다. 앱 검사 12개 통과, 추가 지적 0건. 서버 앱 등록은 하지 않았다. |
| 게시 기준 | `scripts/test-cli-version.py`, `scripts/test-cli-release.py`, `scripts/test-cli-downloads.py`, `scripts/test-windows-installer-package.py`, `scripts/check-cli-version.py --candidate HEAD` | PASS. 자동 검사 33개와 CLI 입력 변경 검사를 통과했다. |

관리자 검사는 별도의 브라우저와 임시 CLI 설정에서 진행했다. 동일 사용자의 포털·개발·관리 세션 용도 분리, 웹 Codex 자동 로그인, 업무 연결 화면, 승인 없는 검색 결과 0건을 확인했다. CLI 세션을 회수하고 포털 로그아웃 뒤 네 화면에서 기존 인증이 거부되는지 확인했다. 검사에 사용한 브라우저·CLI·웹 Codex 세션 중 유효한 세션은 남지 않았다.

## 최초 실패와 재검사

- **FAIL → PASS**. [첫 빌드](https://github.com/hurxxxx/miy-v2/actions/runs/51863534968)에서 Windows의 `unused_mut` 경고가 오류가 됐다. `8600d41`에서 분기별 폴더 생성 코드를 수정해 다시 빌드했다. Apple Silicon 실행기를 배정받지 못한 작업은 같은 소스로 재시도해 통과했다.
- **FAIL → PASS**. 처음 서버 빌드가 종료 코드 143으로 중단됐다. 이후 두 차례 릴리스 빌드가 성공했다. 첫 복원 리허설에서 `runuser`를 찾지 못한 문제는 실행 경로를 고쳐 재검증했다.
- **FAIL → PASS**. CLI 출력 검사에서 중단 신호가 너무 일찍 전달돼 한 번 `-2`로 종료됐다. 전체 8회와 중단 검사 250회에서 다시 나타나지 않아 지연 조건을 따로 재현했다. 앞선 요청의 늦은 응답 때문에 새 프로세스의 첫 요청 전에 신호가 전달됐다. 검사 코드를 수정한 뒤 강제 지연 4회와 일반 검사를 통과했다.
- **FAIL → PASS**. 실제 반영 직후 `app_files` 전체 비교에서 차이가 났다. 중지 시점의 DB를 복원해 11행을 열별로 비교했다. 기존 20개 열 중 워커가 재검사한 첨부 10건의 `verified_at`만 바뀌었다. 추가한 8개 열은 모두 NULL이었다.
- **FAIL → PASS**. CLI 재설치 검사에서 설정과 함께 미로그인 진단 파일의 시각도 비교했다. `login_required` 코드와 기록 시각의 순서를 검사하고 이 시각 외의 모든 JSON 값과 바이너리 해시가 유지되는지 다시 확인했다.
- **FAIL → PASS**. 첫 문서 링크 검사에서 이 문서의 서버 운영 절 링크가 짧게 지정돼 있었다. 실제 제목에 맞춘 뒤 `python3 scripts/check-doc-links.py`로 다시 확인했다.

## 서비스 보존과 복구

배포 전후 실행 중인 개발 앱 13개와 운영 앱 7개의 컨테이너, 릴리스, DB 48개의 목록과 연결, 계정·역할·권한을 대조했다. 보관 파일과 DB 아카이브 3,937개(299,209,765바이트)의 상대 경로와 해시가 배포 전 및 온라인 백업과 일치했다. 앱 DB의 업무 행 전체를 읽어 대조한 검사는 포함하지 않았다.

운영자는 `/srv/miy-prod/evidence/business-0310-20261225T232525Z/RECOVERY.md`를 먼저 확인한다. 같은 폴더에 검사 요약과 체크섬을 보관한다. [배포 기록](miy-works-0.31.0-2026-12-26.json)에서 플랫폼과 웹 Codex의 복구본 위치를 확인할 수 있다. 신규 세션과 승인 이력을 보존할 수 있도록 복구 환경에서 호환성을 확인하고 되돌릴 범위를 결정한다.

## 이번 반영에서 실행하지 않은 범위

- **NOT_RUN**. 이 설치의 일반 개발자 검사 계정이 비활성 상태여서 활성화하거나 권한을 바꾸지 않았다. 실서버에 새 업무 연결을 승인하거나 실제 자료를 수정하는 시험도 하지 않았다. 연결과 변경의 격리 검증은 앞선 보고서에 별도로 남겼다.
- **NOT_RUN**. 신규 업무 앱 배포·승격과 현재 설치 전체의 되돌리기는 서비스 상태를 바꾸므로 수행하지 않았다. 무시된 Rust 검사는 이번 통과 수에 포함하지 않았다.
- **NOT_RUN**. macOS 사용자 PC 설치, [Windows 11 사용자 인수](../WINDOWS-ACCEPTANCE.md), 실제 유료 모델 호출은 이번 서버 반영 검사의 범위 밖이다. 에이전트 설정 검사는 각각의 외부 모델을 호출한 결과로 집계하지 않았다.
- **NOT_RUN**. GitHub 정식 릴리스는 요청 범위에 포함되지 않아 빌드 워크플로의 `publish=false`를 유지했다. 사용자 설치 파일은 포털에 게시했다.
