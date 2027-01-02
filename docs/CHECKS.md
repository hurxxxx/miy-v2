# 변경별 검사 지도

- 작성일: 2026-11-03
- 역할: 무엇을 바꿨을 때 어떤 검사를 최소로 실행하는지 정한다. 검사 결과의 기록 방식은 [문서 지도](README.md#문서-작성-규칙)와 루트 `AGENTS.md`를 따른다.

검사 결과는 사용자에게 보이는 동작이나 실제 요청·저장 상태로 판정한다. 문구·코드 검색, 캡처와 성능 수집만으로 기능의 통과를 기록하지 않는다. 고정된 공개 규격, 번역 키, 배포 파일의 무결성은 각각의 계약으로 검사한다. 결함 수정 시 같은 검사로 수정 전 실패와 수정 후 통과를 확인한다.

- 일회용 DB에서 특정 Rust 검사를 실행할 때 [공통 실행 함수](../scripts/checked_rust.py)는 해당 이름의 성공 결과가 정확히 한 번 있는지 확인한다. Docker 회귀는 묶음별 중복·누락·실패를 확인한다.
- 웹 기본 검사에서 앱 10개를 열고 갱신 응답을 지연해 중복 요청이 없고 응답 후 재개되는지 확인한다. 실제 유휴 비용을 비교할 때는 `MIY_MEASURE_TAB_COST=1 pnpm exec playwright test --config scripts/runtime-regression/ui.config.ts panels.spec.ts --grep "idle cost"`로 1·5·10개를 각 5분 측정한다.

[사이트 브랜딩](SETUP.md#사이트-브랜딩)을 바꾸면 `check-static.sh scripts`의 [파일 생성 검사](../scripts/test-site-brand-config.py)와 [색상·파서 검사](../packages/site-brand/tests/brand.test.mjs), [개발 서버 경로 검사](../packages/site-brand/tests/vite.test.mjs), [테마 파일 버전 검사](../packages/site-brand/tests/theme.test.mjs), `check-static.sh web`의 [웹 검사](../tests/site-brand.spec.ts), [웹 Codex 검사](CODEX-CONSOLE.md#빌드와-검증)를 실행한다. 설치·프록시·로그인 테마 변경에는 `python3 scripts/test-site-brand.py`와 `python3 scripts/test-site-brand.py --existing`을 추가한다. Nginx, PostgreSQL·Keycloak 이미지, Chromium을 사용하며 임시 폴더와 루프백에서 새 설치·기존 설치의 실제 로그인, 파일 교체와 복원을 확인한다.

[앱 실행·소유자 권한](CORE-PERMISSIONS.md#앱-실행과-소유자-권한) 또는 [관리자 조회](CORE-PERMISSIONS.md#관리자-조회)를 변경하면 Rust 및 웹 정적 검사와 `python3 scripts/test-inspection.py`를 실행한다. [격리 HTTP 회귀](../crates/miy/src/inspection_regression.rs)는 루프백에 한시적으로 연 PostgreSQL에서 세션·역할·설치·릴리스 회수, 환경별 자료와 파일, 감사 실패 시 응답 차단을 확인한다. 웹 검사에 [관리자 조회](../tests/inspection.spec.ts)와 [승격 화면](../tests/production-releases.spec.ts)이 포함된다. 격리 시험에서 다른 앱만 배포할 수 있는 계정의 dev·prod 사용과 마지막 권한 회수, 소유자와 일반 사용자의 서명된 신원, 사용자 전환 및 미리보기 제한을 확인한다. 소유자 판정이 바뀌면 `python3 scripts/test-sdk-acl.py`와 `python3 scripts/check-common-work.py`로 앱의 실제 작업과 환경 경계를 검사한다. 실제 호스트에서는 업무 권한을 바꾸지 않고 앱 이름으로 실행, 방패로 조회, 감사와 세션 종료를 별도로 확인한다.

[첫 앱 실습](PORTAL-MATERIALS.md)을 변경하면 웹 검사에 포함된 [실습과 참고 자료 테스트](../tests/portal-materials.spec.ts)를 실행한다. [개인 인증과 실습 상태 조회](../crates/miy/src/materials/tutorial.rs)를 바꾼 경우 Rust·격리 HTTP 경계 검사와 CLI 승인 화면도 확인한다. 실제 앱 검증은 개인용 실습 키를 사용하고, 로컬 미리보기에서 저장한 행을 개발 배포 후 다시 확인한다. 운영 검토 초안은 복사까지만 검사한다. [개인 인증과 수동 실습](releases/portal-first-app-2026-12-19.md), [코딩 에이전트 과정과 탭 제목](releases/portal-agent-tutorial-2026-12-20.md)에 확인 범위를 기록한다. 프롬프트를 바꾸면 두 도구의 복사 결과, 수동 과정의 독립성, 만료·권한 회수·릴리스 변경 시 동작을 함께 검사한다.

[관리자 콘솔](RUNNING.md#관리자-콘솔에서-작업-찾기)을 바꾸면 웹 검사에 포함된 [탐색·검색·승인·DB](../tests/admin-workspace.spec.ts), [계정·그룹·권한](../tests/admin-access.spec.ts), [운영 승격](../tests/production-releases.spec.ts), [런처](../tests/launcher.spec.ts)와 [출처 경계](../tests/surface-boundaries.spec.ts)를 확인한다. 실제 콘솔의 읽기 확인과 모의 응답으로 수행한 변경 검사를 구분해 기록한다. 운영 배포 화면 확인에는 실제 승격 요청이 필요하지 않다. 업무 홈의 내가 만든 앱과 앱 만들기 화면의 연결 상태를 바꾸면 [설치 화면](../tests/cli-install.spec.ts)과 [실제 코어 연동](../tests/server-ui.spec.ts) 검사를 함께 실행한다.

본인 소속·운영 신청 이력·배포 소식을 바꾸면 `python3 scripts/check-development-database.py --console-workflows`로 임시 DB에서 활성 소속, 대기·철회·반려, 같은 시각의 신청과 페이지 경계, 소식 집계를 확인한다. 전체 DB 검사와 범위를 구분한다.

[운영 심사 목록](../crates/miy/src/promotion.rs)의 응답을 바꾸면 `python3 scripts/check-development-database.py`로 [검토자 통합 시험](../crates/miy/src/development_regression.rs)을 실행한다. 격리한 PostgreSQL에서 CLI와 콘솔이 같은 허용 필드만 반환하는지, 운영 설치 전후의 권한 상태가 개발 승인과 구분되는지, 검토 권한 회수 뒤 조회와 반려가 거부되는지 확인한다. 이 시험은 기본 `cargo test`에서 제외된다.

검사는 필요한 환경에 따라 네 층으로 나뉜다. 위층일수록 가볍고 안전하다.

| 층 | 명령 | 필요한 것 | 안전 범위 |
| --- | --- | --- | --- |
| 정적·설정 | `bash scripts/check-static.sh [all\|rust\|web\|scripts]` | Rust 1.99.1, Node 22·pnpm, Python 3, Playwright Chromium. `scripts`의 격리 프록시 검사는 Docker·PostgreSQL/Caddy 이미지·Nginx 필요 | 운영 호스트에서도 실행 가능. 빌드는 `.local/evidence/check-static`에만 쓰고 모의 API를 쓴다. 프록시 검사는 임시 경로·전용 포트만 사용 |
| 격리 Docker | `python3 scripts/runtime-regression/run.py`, `server-ui.config.ts`, `scripts/runtime-regression/stack-ui.sh run` | Docker와 고정 이미지 | 자체 라벨·포트·상태만 만들고 정리한다. 운영 컨테이너·DB를 건드리지 않는다 |
| 로컬 개발 스택 | `bash scripts/check.sh` | `scripts/up.sh`로 띄운 loopback 스택 | `.local`을 읽고 worker를 재시작한다. origin이 loopback이 아니면 거부한다 |
| 운영 | [서버 운영 안내](SERVER-OPERATIONS.md)의 반영 절차와 연결 검사 | 사용자의 반영 요청 | 반영 전 백업·복원 확인, 반영 후 읽기 위주 확인 |

push·PR에 자동 실행되는 GitHub Actions 검사는 없다. 아래 표에서 바꾼 영역에 맞는 검사를 직접 실행하고 결과를 기록한다. GitHub Actions는 수동으로 실행하는 [CLI 릴리스 후보](../.github/workflows/cli-release.yml)와 [Windows 설치기 후보](../.github/workflows/windows-installer.yml)에만 쓴다. macOS·Windows 클라이언트의 Clippy·test·출력 계약은 CLI 릴리스 후보의 대상별 네이티브 작업에서만 실행되므로, 후보를 실행하지 않은 commit에는 이 범위를 `NOT_RUN`으로 기록한다.

웹 Codex 로그인이나 로그아웃을 변경하면 [게이트웨이 검사](../crates/codex-console/src/tests/sso.rs)와 [웹 브라우저 검사](../ops/codex-console/check-sso.mjs)를 [콘솔 검증 절차](CODEX-CONSOLE.md#빌드와-검증)에 따라 실행한다. 로그인한 포털의 업무공간 메뉴에서 콘솔을 여는 경우와 새 브라우저에서 열 때를 구분한다. 권한 거부, 여러 탭, 로그아웃 직후와 새로고침도 확인한다.

Linux CLI 또는 웹 Codex의 위임·준비 검사를 변경하면 `PYTHONDONTWRITEBYTECODE=1 python3 -m unittest discover -s ops/codex-console`을 실행한다. 게시 CLI·빌드 도구와 작업공간 실행 이미지가 준비된 호스트에서 콘솔 실행 계정으로 `python3 -B ops/codex-console/check-project-mcp.py`도 실행한다. 후보 CLI를 배포할 때는 [웹 Codex 배포 preflight](CODEX-CONSOLE.md#빌드와-검증)가 후보 바이너리로 같은 검사를 실행한다.

공식 앱(`apps/<앱>`)을 바꾸면 그 앱 디렉터리에서 독립적으로 검사한다. `miy app check --harness-only`로 보호된 SDK 파일이 원본과 같은지 먼저 확인한다(다르면 서버 빌드가 거부된다). `pnpm install --frozen-lockfile` 후 `node web/api-tools/generate.mjs --check`(Rust 라우터에서 생성한 OpenAPI와 TypeScript 산출물 일치), `pnpm typecheck`, `pnpm test --maxWorkers=1`, `pnpm build`(Federation 빌드)를 실행한다. 문서 앱의 편집 세션 검사는 이 빌드의 `dist/server/codec.mjs`를 쓰므로 Rust보다 먼저 빌드한다. Rust는 일회용 PostgreSQL 18.3의 접속 주소를 `<앱 대문자>_TEST_DATABASE_URL`에 지정하고 `cargo fmt --all -- --check`, `cargo test --locked -- --include-ignored --test-threads=1`, `cargo run --locked --bin miy-app -- --check-openapi`를 실행한다. `apps/`의 소스만 바뀌면 플랫폼 CLI·격리 런타임 검사는 생략한다. 코어에 내장하는 `registry/apps/catalog.json`을 함께 바꾸면 두 검사도 실행한다.

브라우저 기능 변경 시 `tests/runtime-health.spec.ts`는 Playwright의 전체 Chromium과 가상 장치로 교차 출처 앱의 실제 미디어 API·권한 회수를 검사한다. `chromium_headless_shell`만 설치한 환경에서는 `pnpm exec playwright install chromium`을 먼저 실행한다. `scripts/test-inspection.py`는 같은 릴리스의 개발·운영 양쪽에서 자동 허용과 별도 차단, 서버 권한 분리를 검사한다.

격리 Docker 회귀는 `python3 scripts/runtime-regression/run.py`로 실행하고, 서버 빌드·개발 DB·앱 ACL·대표 업무 앱은 `check-server-builds.py`, `check-development-database.py`, `test-sdk-acl.py`, `check-common-work.py`로 따로 검사한다. 회귀의 현재 기대값은 runtime 55·operations 5·CLI 7·auth 14·accounts 12·permissions 28·delegation 10·boundary 20·migration 3·frames 19, 총 173개 관찰이다. 같은 버전의 다른 이미지는 작업을 대기열에 넣기 전 거부하는지 별도로 확인한다. frames에는 콘솔 지정, 당사자 본인의 앱 프레임 수락, 활성 책임자가 있을 때의 복구 거부, 재시도와 별도 앱 입장 권한 검사가 포함된다. CLI에는 다른 프로세스가 로그인 갱신 중일 때 동시 명령이 재로그인을 요구하지 않고 그 결과를 기다려 쓰는지, runtime에는 재생성된 DB 컨테이너를 다른 런타임 작업이 대기하는 동안 실행 중인 앱의 설치 네트워크에 재연결하는지가 포함된다. auth에는 브라우저 로그인에서 남이 만든 링크를 승인해도 시작한 쪽이 세션·코드·계정을 얻지 못하는지와 코드의 1회 사용·결합·거절·만료가 포함된다. accounts는 계정 링크의 발급 권한·1회 사용·취소/만료/시도 소진·발급자 권한 재확인·등록 실패 시 로그인 계정 삭제·재설정 결과 유실·세션 종료 재시도·취소 가능 링크 목록을 실제 PostgreSQL과 HTTP로 검사하며 로그인 서버 관리 호출은 기록용 대역이다. 런타임에는 실패한 승격의 기존 릴리스 복원, 다음 버전이 dev에 있는 동안 운영을 이전 릴리스로 되돌리기, DB 변경 후 명시적 복구, 활성화와 상태 기록의 원자성, 재개 시 공식 앱의 회사 중지 재확인이 포함된다. 권한 스냅샷 변경 중 실제 HTTP 목록·worker 재확인과 위임 발급·사용자 비활성화의 HTTP 경합도 포함한다. 프레임 인증 뒤 본문 수집 중 릴리스가 바뀌는 handler 검사와 발급된 후속 호출의 원 프레임 결합 검사도 포함하며, 브라우저가 GET 본문을 보낸다는 전제는 쓰지 않는다. CLI 응답 타입을 바꿀 때는 정적 검사 외에 실제 클라이언트 빌드로 출력·복구 검사까지 실행한다.

`scripts/test-core-ops.py`는 백업 정리·연결 예산과 유지 관리하는 배포 도구(`scripts/core-rollout.py`, `scripts/ui-rollout.py`)의 실패 경계를 모든 외부 명령을 대체한 모의 시험으로 검사한다. 부분 서비스 장애 중 rollback 유휴 검사, 서로 다른 release의 같은 UI 대상 잠금, 무시된 public/환경 입력·심볼릭 링크와 빌드 중 입력 변경 거부, `core-rollout.py`의 CLI 게시 동시 반영(실제 패키지 검사기를 통과하는 5개 CLI·2개 helper·설치기 fixture, 불완전한 자료·체크섬 거부, 후보 복사·검증 뒤 변경 거부, 기존 게시 도구와 공유하는 잠금 및 실패 시 해제, index 교체 중 실패·시작 후 실패의 복원), `ui-rollout.py --target frame-runtime`의 첫 설치·rollback 뒤 새 빌드, 중단 뒤 index 없이 남은 자산의 보존·충돌 검사도 포함한다. `scripts/test-app-frame-settings.py`는 앱 프레임 설정 도구(`scripts/app-frame-settings.py`)의 설정 패치·복원, 백업/복구 기록 실패와 부분 적용·부분 복원 뒤 재시도, Nginx 차이 검사를 실제 렌더러 출력까지 포함해 검사한다. 프록시 검사에는 upstream 장애 시 앱 자산 능력값이 access/error log에 남지 않는지도 포함한다. `test-frame-diagnostics.mjs`는 브라우저 오류 메시지를 증거로 기록하기 전에 자산 능력값·자격증명을 가리는지 검사한다.

코어 중지 검사는 `failed`·`inactive` 표시와 실제 프로세스 부재를 구분한다. `reset-failed` 전후의 `MainPID`·`ControlPID`, 하위 cgroup을 포함하는 cgroup v2 `populated` 값, 고정 서비스 경로를 확인한다. 잔류 프로세스·읽기 실패·판정 불가 시 배포·복구가 중단되고, 이미 중지된 코어의 rollback 유휴 검사 생략도 실제로 비어 있을 때만 허용되는지 검사한다. 범위와 실행 결과는 [서버 운영 안내](SERVER-OPERATIONS.md#miyworks-호스트-2026-11-16)와 [중지 확인 검증](releases/core-stop-quiescence-2026-11-05-validation.json)에 기록한다.

모의 시험은 운영 배포를 실행하지 않는다. 실제 Vite 빌드와 실제 HTTP·PostgreSQL 위임 검증은 별도 실행으로 기록한다. `docs/releases/evidence/`의 배포별 도구 사본은 당시 기록이며 검사 대상이 아니다. 격리 runtime 도구는 CLI와 테스트 실행 파일을 검증 디렉터리에 복사해 고정하며, worker 자식도 같은 테스트 실행 파일을 사용한다. 다른 Cargo 빌드가 공유 `target`을 바꿔도 실행 중인 회귀의 자식 파일 경로가 사라지지 않게 한다.

격리 런타임 회귀에서 일반 개발자가 실제 CLI로 dev 앱 제거를 요청한다. Docker가 컨테이너를 지운 직후 worker를 강제 종료하고, 재시작 후 중지된 컨테이너까지 조회해 해당 설치에 남은 컨테이너가 없는지 확인한다. 제거 후 및 재배포 후에는 설치에 매핑된 PostgreSQL DB에 새로 접속해 최초 DB 리소스 UUID, PostgreSQL OID와 테스트 행이 모두 같은지 검사한다.

`scripts/test-file-routes-rollout.py`는 유지관리 프록시 도구의 검사·reload·사본 갱신·기록 저장 실패와 부분 복원 재시도를 임시 파일·모의 외부 명령으로 확인한다. 당시 `.local` 배포 도구와 백업은 수정하지 않는다. `node scripts/test-pilot-flow.mjs`는 배포 응답 유실·상태 조회 실패·진행 중 작업·중지 실패와 결과 식별자를 모의 CLI 상태로 확인하며 서버에 앱을 만들지 않는다. 둘 다 `check-static.sh scripts`에 포함한다.

새 서버 안내는 [SETUP](SETUP.md)을 따른다. 별도 VM에서 설치 도중 재접속과 변수/배열 복구, DB/IdP 준비·재부팅, 직원의 첫 암호 변경·중지, 앱 컨테이너의 공통 API 연결, 인증서 갱신, 백업·복원·버전 갱신을 인수한다. 문서 명령/격리 설정 검사를 실제 새 호스트 설치·재부팅 PASS로 확대하지 않는다. 2026-11-16 후속 보완은 사용자가 VM 검증을 맡기로 하여 문서만 반영하며 추가 실행 검사는 NOT_RUN이다.

앱 DB 로그인 경계를 바꾸면 정적 Rust 검사 외에 `scripts/check-development-database.py`를 실행한다. 실제 `session_user`·DB 결합, `RESET ROLE` 뒤에도 비관리자인지, 쿼리의 사용자/암호/DB 이름이 앱 계정을 덮지 못하는지 확인한다. 최초 준비의 관리자 연결도 지정된 앱 DB만 설정하며 관리용 DB의 스키마·기존 권한을 보존하는지 검사한다. 현재 역할만 확인하는 시험으로는 관리자 로그인 후 `SET ROLE`을 구분할 수 없다.

앱 응답의 4MiB 한도·64개 슬롯·Bytes clone/slice 수명·오류/취소 반환은 모든 OS의 `app_response` 단위 검사에서 확인한다. 작은 TCP 송수신 버퍼로 느린 클라이언트를 만드는 추가 시험은 Unix에서만 실행한다. Windows에서는 이 설정에도 OS가 본문 전체를 받아갈 수 있어 애플리케이션 버퍼가 반드시 남는다는 전제가 성립하지 않았다(커밋 `7952c8e`의 CI 실패). Windows의 실제 전송 지연·전체 RSS 검증은 이 시험의 PASS로 대신하지 않는다.

`scripts/test-server-addresses.py`는 도메인 없는 IPv4/IPv6·포트와 도메인 입력, 충돌 거부, 읽기 전용 검사·후보 설정의 원본 보존, 임시 PostgreSQL에서 실제 프레임 이전 SQL의 트랜잭션·기존 주소 예약·세션 회수·스냅샷 변경 거부를 검사한다. `check-server-config.py`는 Keycloak frontendUrl·MCP client ID 보존과 TLS symlink 경로도 확인한다. 실제 호스트의 주소 전환이나 외부 PC 재로그인은 이 격리 검사와 별도다.

`MIY_RUNTIME_MAX_FILE=1 python3 scripts/runtime-regression/run.py`는 기본 격리 회귀에 저장소 최대 크기의 HTTP 업로드를 추가한다. 2GiB를 8MiB 조각 256개로 보내고 커밋된 위치, 최종 SHA-256, 파일 회수를 확인한다. 검사 중 파일 바이트가 격리 작업본에 약 2GiB 쌓인다.

`test-online-cli-install.py`는 임시 홈·HTTP 서버에서 실제 패키지 설치 스크립트를 호출해 다운로드·해시 거부·기존 파일 보존·서버 등록 인자·PATH 중복 방지와 OS 선택을 검사한다. macOS에서는 임시 PATH, 여러 버전의 우선순위, 별도의 한글 `ZDOTDIR`, 시작 파일에서 다른 설정을 불러오는 경우도 검사한다. CLI 실행 파일은 fixture이며 실제 공개 패키지 설치와 Windows/macOS 실기 인수를 대신하지 않는다. Core Rust 검사는 원본 Host 대신 설정한 도메인/IPv4/IPv6·포트 사용과 템플릿 렌더링·미게시 503을, 웹 검사는 명령 복사·미게시 상태·직접 다운로드의 접힌 구성을 확인한다.

## 변경 영역별 최소 검사

| 바꾼 것 | 최소 검사 | 해당할 때 추가 |
| --- | --- | --- |
| 문서만(`docs/`, `README.md`) | `python3 scripts/check-doc-links.py` | 상태·버전·commit을 바꿨다면 실제 증거와 대조. 검사기는 tracked 문서만 순회하므로 신규 untracked 문서의 링크·앵커도 별도 확인 |
| 코어 서버 Rust(`crates/miy/src`의 서버 기능) | `check-static.sh rust` | 배포(서버 빌드 산출물만 접수)·권한·위임: `python3 scripts/runtime-regression/run.py`. 개발 세션 DB: `python3 scripts/check-development-database.py`. 서버 빌드: `python3 scripts/check-server-builds.py`(셋 다 일회용 PostgreSQL·Docker). 실제 DB 복구 테스트는 로컬 개발 스택의 `check.sh` |
| 계정 링크·로그인 서버 연동(`accounts.rs`, `configure-identity.py`의 서비스 클라이언트·보호 설정) | `check-static.sh rust`, `run.py`, `python3 scripts/check-server-config.py` | 실제 Keycloak 동작은 `stack-ui.sh up` 뒤 `node scripts/check-account-links.mjs --origin http://localhost:18300 --credentials-file "$PWD/.local/stack-ui/credentials.json" --output <새 파일> --lockout true`, 끝나면 `stack-ui.sh down`. 실서버 인수는 같은 스크립트가 사람 한 명을 등록하고 끝에 중지한다([계정 발급](ACCOUNTS.md#검사)) |
| DB 보관·복원·앱 삭제 | `python3 ops/miy-works/test_database_archive.py -v` | miy 계정으로 실행한다. 이미 빌드한 서버 테스트 실행 파일을 사용하려면 절대 경로를 `MIY_LIFECYCLE_TEST_BINARY`에 지정한다. 격리 컨테이너에서 실제 복원·권한·실물 삭제·동일 앱 키 두 등록의 권한 분리·과거 보관부 가져오기를 검사한다. 앱 삭제 순서를 전체 외래 키와 대조하므로 앱이나 릴리스를 참조하는 테이블을 추가할 때도 실행한다. |
| core migration(`migrations/core`) | `check-static.sh rust`, `run.py` | 이미 적용한 파일은 고치지 않고 새 번호로 추가(sqlx가 checksum 불일치를 거부). 운영 반영 전 `python3 scripts/core-backup.py create`로 대상 DB를 백업하고 `verify --migrate-with <서버 바이너리>`로 일회용 PostgreSQL에서 복원·migration 리허설 |
| 공식 앱 카탈로그·설치 정책 | `python3 scripts/test-official-apps.py`, `python3 scripts/check-server-builds.py`, `python3 scripts/check-development-database.py` | `bash scripts/runtime-regression/stack-ui.sh up`으로 만든 스택에서 `node scripts/runtime-regression/check-official-apps.mjs` 실행 후 `bash scripts/runtime-regression/stack-ui.sh down`. 시험용 플래너 두 버전의 서버 빌드·승격, 후임 개발자와 dev 배포를 위임받은 에이전트의 같은 릴리스 재배포, DB 보존, 사용 권한 부여·회수, 설치 도구를 다시 실행한 뒤에도 중지 상태가 유지되는지 확인한다. 빌드 큐 거절과 소스 tar 수명은 `python3 scripts/check-cli-build.py --cli target/debug/miy`로 확인한다. |
| CLI 클라이언트(`--no-default-features` 경로) | `check-static.sh rust` | `cargo build --locked --no-default-features` 후 `python3 scripts/check-cli-output.py --cli target/debug/miy`, `check-cli-install.py`, `check-cli-build.py`, `check-cli-recovery.py`. macOS·Windows는 수동 CLI 릴리스 후보의 네이티브 작업 |
| 개발 번들·템플릿·CLI 지침(`templates/`, `crates/miy/guidance/`, `registry/`) | `check-static.sh rust`(번들 바이트 검사 포함) | `node scripts/check-cli-guidance.mjs` 실행 시 `MIY_PREVIOUS_CLI`에는 같은 번들을 쓰는 이전 CLI를, `MIY_PREVIOUS_BUNDLE_CLI`에는 이전 번들의 CLI를 지정한다. 두 경로를 함께 주면 `app setup`과 `app upgrade`를 각각 검증한다. 기준이 없으면 해당 검사는 SKIP이다. 번들 버전 변경은 [CLI 릴리스](CLI-RELEASE.md) 절차 |
| 플랫폼 웹(`web/platform`) | `check-static.sh web`, `node scripts/check-i18n.mjs`(두 언어 키·사용 키·한글 리터럴), `node scripts/check-hardcoded-colors.mjs` | 토큰 값을 바꾸면 `node scripts/check-token-contrast.mjs`(셋 다 `check-static.sh scripts`에 포함). 업무 앱 프레임: `stack-ui.sh up` 후 `pnpm exec playwright test -c scripts/runtime-regression/app-frames.config.ts`(브라우저는 `MIY_FRAME_BROWSERS`). 실제 core 연동: `cargo build` 후 `pnpm exec playwright test --config scripts/runtime-regression/server-ui.config.ts`. 인증·앱 배포 전체: `stack-ui.sh run` |
| SDK·공용 UI(`packages/sdk`, `packages/ui`, `registry/components`, template SDK) | `check-static.sh web`, `node scripts/build-ui-component.mjs --check`, `node scripts/test-sdk-transport.mjs` | ACL SQL: `python3 scripts/test-sdk-acl.py`. 대표 업무 handler: `python3 scripts/check-common-work.py`(둘 다 일회용 PostgreSQL). 새 UI는 유지관리 소스에서 새 불변 버전으로 생성. 기존 바이트를 덮어쓰지 않음 |
| 검증·정리 스크립트(`scripts/`) | `check-static.sh scripts` | 자원을 지우는 스크립트는 소유 표식·기존 자원 보존을 stub 테스트로 확인 |
| 릴리스·설치 파일(`scripts/package-*`, `stage-*`, 릴리스 workflow) | `check-static.sh scripts` | GitHub Actions 후보 실행(`publish=false`) 후 `package-cli-release.py verify`, `package-windows-installer.py verify`. Windows 11 실제 설치는 [Windows 인수](WINDOWS-ACCEPTANCE.md)로 사용자가 수행 |
| 서버 구성 생성(`bootstrap.py`, `render-server-config.py`, `configure-identity.py`) | `check-static.sh scripts`(`check-server-config.py` 포함) | 운영 `.local`에 bootstrap·seed·Keycloak 재설정을 실행하지 않는다 |
| 설치별 운영 반영 | 위 해당 검사 전부, [배포 도구](SERVER-OPERATIONS.md#miyworks-호스트-2026-11-16)의 `inspect`(백업·별도 복원 확인과 연결 예산은 `core-rollout.py apply`가 수행) | health·설치 안내 버전, 게시 CLI로 `node scripts/check-platform-connection.mjs`, 읽기 위주 브라우저 확인, 운영 기록 갱신. 새 앱 생성·빌드·dev 배포·프레임까지의 실서버 인수가 필요하면 `node scripts/check-pilot-flow.mjs`(서버에 `pilot-*` 앱 하나를 만든다) |

최소 보안 구현은 [경계 인수](APP-BOUNDARIES.md#경계-인수)의 필수 행을 검사한다. 업무 포털(prod)·dev 포털(dev)·콘솔+Keycloak 세 출처, portal/dev_portal/console 용도·환경별 Use 판정·기존 SDK/CLI 호환이 기준이다. 후속 BV-13·외부 앱 격리·별도 IdP·MFA 의무화·자동 CA는 현재 기능 개발의 선행 검사가 아니다. 같은 BV ID의 이전 iframe 결과는 이월하지 않으며 문서 PASS로 제품 NOT_RUN을 바꾸지 않는다.

CLI 로그인을 바꾸면 `check-cli-output.py`(로컬 수신·기기 코드 전환·출력), `run.py`의 auth, `cli-experience`(승인 화면), `server-ui`(실제 CLI·Core·브라우저의 승인·거절과 다른 컴퓨터의 링크)를 함께 실행한다. `check-cli-output.py`와 `server-ui`는 OS의 브라우저 실행기를 대역으로 바꾸므로 실제 기본 브라우저가 열리는지는 대상 OS에서 따로 확인한다.

실제 Core·브라우저로 포털 세션의 관리 변경·CLI 로그인 승인 거부와 콘솔의 정상 승인, device 시작·poll/refresh·상대 verificationPath redirect, legacy start/approve/exchange의 410 종료를 확인한다. 같은 호스트 다른 출처의 쿠키 인증 요청(GET·탐색 포함)이 거부되는지도 확인한다. realm/sub·callback·MCP 호환, CLI 세션과 legacy 토큰 회수, 사용자/그룹 권한 회수, API sandbox/nosniff·정상 JSON/MF/preview·Nginx anti-frame을 검사한다. 관리 계정의 포털 사용·dev 개발 편의가 유지되는지도 확인한다. 전면 CLI 중지나 개발자 앱 사용 금지는 기본 인수가 아니며 구 위험 경로를 임시 중지할 때만 영향·복구를 별도 시험한다.

단일 IP HTTPS는 인증서 반입·CA 신뢰/IP SAN·만료 거부·수동 교체, 실제 OIDC/CLI, 포트 공유 쿠키·잘못된 목적/중복 인증 쿠키 거부·기본 복구를 확인한다. 쿠키 가용성 잔여를 기록하고 자동 CA·전 기기 스트레스는 후속으로 둔다. [공통 ACL·PLM 연계](CORE-PERMISSIONS.md#대표-인수와-검토할-결정)는 G4·G5·G6·Invoke·서비스·이벤트·파일의 해당 기능을 구현할 때 검사하며 모두를 최소 경계의 선행 조건으로 묶지 않는다. 기존 HTTP IP 결과로 새 HTTPS 인수를 대신하지 않는다.

## 업무 데이터·인증·운영 신청 검사

- `python3 scripts/test-site-brand.py --access --binary PATH --web DIST`는 일회용 설치에서 로그인과 웹 Codex 클라이언트 설정을 재검사한다. `DIST`에는 `check-static.sh web`이 만든 `.local/evidence/check-static/platform`을 지정할 수 있다. 검사는 빌드 파일과 인덱스 참조를 확인하고 임시 공개 경로로 복사한 뒤 설치 설정에서 그 경로를 읽는다.
- `python3 scripts/check-server-builds.py`와 `python3 scripts/runtime-regression/run.py`는 각자 소유하는 임시 자원에서 빌드·권한·이전 작업 복구·dev/prod 실행을 확인한다. `tests/admin-workspace.spec.ts`, `tests/console-features.spec.ts`와 `tests/production-releases.spec.ts`는 브라우저의 표시·조작용 모의 API 검사다.
- 이전 SDK 작업본의 호스팅 미리보기는 `MIY_HOSTED_TEST_PINNED_CLI`에 검증한 이전 실행 파일 경로와 `MIY_HOSTED_TEST_BUNDLE`에 예상 번들 버전을 지정하고 `cargo test --locked -p miy hosted_previous_sdk_build -- --ignored`로 검사한다. 이전 CLI 0.25.0에는 0.17.1, 0.30.0에는 0.19.0을 사용한다. 현재 번들은 이 검사의 대상이 아니다. 실제 로그인과 서버가 필요한 인수 도구 `scripts/check-server-development-flow.mjs`가 새 프로젝트에서 `miy app dev`를 실행한다.
- 호스트 규칙을 따른다. 기존 설치의 서비스·데이터, 기본 Compose 프로젝트에 이 검사를 연결하지 않는다. [업무 데이터 연결](BUSINESS-DATA.md)의 사용 예와 설치 순서를 함께 점검한다.

## CLI·앱 개발 인수의 구분

고장 신고·인증 저장소 변경은 `python3 scripts/check-cli-reports.py --cli target/debug/miy`(비로그인 전송·저장소 장애·응답 유실·재전송·크기 제한)와 `check-cli-output.py`의 교환 후 저장소 읽기 실패/새 세션 회수 경로를 추가한다. 실제 DB·관리자 조회·CSRF·중복·접수량·화면 처리는 `server-ui.config.ts`의 신고 인수에서 검사한다. 이 검사들은 Mac의 Keychain/Background 복구를 대신하지 않는다.

CLI 0.5 계획·과거 검증표의 실행 이력은 [보관 결과](archive/results/CLI-VALIDATION-MATRIX.md)에 둔다. 새 변경은 위 최소 검사를 선택하고 아래 실제 사용 경계를 해당 후보의 소스·바이너리·환경별로 확인한다.

| 범위 | 별도로 확인할 결과 |
| --- | --- |
| CLI 자동화 계약 | help·describe·입력 타입과 실제 명령 일치, UTF-8 JSON stdout/stderr 분리·종료 코드, pagination·오류 복구 인수. 빌드·작업 응답 유실·resume·retry에서 중복 변경 없음 |
| 인증·권한·운영 | 실제 OIDC/device 승인·갱신·철회, context 혼동과 비밀 출력 거부, 최소 권한 개발자와 관리자 결과 구분. dry-run·권한 거부·확인 누락의 변경 없음과 접수/worker 재검사. Core 사용자 비활성화와 상위 IdP의 실제 전파 증거는 구분 |
| 네이티브 개발과 원격 배포 | 로컬 `app dev`의 실제 CRUD·인증·종료, 원격 build·dev 재배포 뒤 같은 DB UUID와 레코드 보존, 새 migration. 로컬 preview와 원격 설치별 프레임 브라우저 인수는 각각 실행. 명시적 Docker runtime은 별도 경로 |
| 설치·OS | 같은 후보의 네이티브 바이너리·번들 해시, 경로/인코딩·프로세스 종료·자격증명 보호·파일 잠금/복구·설정 보존. Windows Server CI는 실제 Windows 11 PowerShell 5.1/7 인수를 대신하지 않음 |
| 독립 AI 앱 개발 | 도구별 새 폴더·앱 ID·대화에서 v1 개발, 자신의 대화로 v2 변경, 실제 호출·개입·소스/build/job/release/image와 데이터 보존을 별도 평가. 기존 대화를 다른 도구/반복의 새 세션으로 재집계하지 않음 |

사용자 Windows 실행은 [WINDOWS-ACCEPTANCE](WINDOWS-ACCEPTANCE.md)로 인계하며, 새 후보를 만들었다는 이유로 남은 `NOT_RUN`을 지우지 않는다. OS·독립 AI 반복·별도 서버 등 정식 공개에 필요한 전체 조건은 [CLI-RELEASE의 공개 게이트](CLI-RELEASE.md#공개-릴리스-게이트)를 따른다. 독립 AI의 앱 개발 평가는 플랫폼 Hermes 실행 기능이나 전체 V7 인수의 완료 증거가 아니다. 새 서버는 프레임 런타임 설치를 포함한 전체 경로로 인수해야 하며 `up.sh`·플랫폼 빌드 성공만으로 완료 처리하지 않는다([실행 안내](RUNNING.md#현행-서버-구성-https-도메인과-사내-http-ip)).

[기업용 기능 재검증](releases/enterprise-e2e-2026-12-28-remediation.md)에는 Codex와 Claude Code의 독립 실행 및 신규 설치 다섯 곳의 CLI·포털 흐름, 검증 명령과 시험별 한계가 있다. 패키지, 코어 및 시험 환경이 달라진 경우 같은 버전 문자열만으로 이전 결과를 적용하지 않는다.

## 현재 설치에서 공통 플랫폼 검사

### CLI·MCP 연결

연결 검사 결과의 `passCount`는 확인한 단계 수다. 로그아웃과 프로세스 종료는 `cleanupCount`로 따로 기록한다. 하나라도 정리에 실패하면 전체 검사는 실패한다. 여러 번 실행한 공통 로그인·준비 단계 수를 합산해 업무 시나리오 수로 보고하지 않는다. 권한 검증은 실제 사용자 역할, 승인 전후의 결과, 제공 앱 호출 여부와 저장된 값으로 설명한다.

기본 검사는 일반 개발자 계정으로 로그인과 로그아웃을 수행하고 별도 임시 출력 디렉터리 안에만 로컬 앱을 만든다. 아래 명령은 개발 작업본에서 실행한다. 테스트용 JSON에 `developerUsername`과 `developer`(암호)를 넣고 실행자만 읽을 수 있게 한다. 실제 운영 상태 파일을 입력으로 쓰지 않는다. 인증 코드와 쿠키를 저장하지 않는다.

```sh
node scripts/check-platform-connection.mjs \
  --origin https://portal.example.org --cli /absolute/path/to/miy \
  --credentials-file /private/connection.json --output /private/new-check
```

- 관리자 연결을 따로 검증할 때는 `--account admin`과 관리자용 임시 입력 파일(`adminUsername`, `admin`)을 사용한다. 콘솔에서만 관리자로 표시되고 두 포털은 일반 권한으로 응답해야 한다. 결과의 `account`에 검사 대상을 기록한다. 일반 개발자 검증을 대신하지 않으며 로그인 실패 시 자동으로 계정을 바꾸지 않는다.
- 기본 검사는 공개 설치 안내의 CLI 바이너리 해시와 Core 버전을 대조한다. Core만 앞서 있는 경우 설치의 실제 버전을 `--expected-server-version VERSION`으로 명시한다. 기존 공개 CLI의 해시 검증은 유지한다.
- 미게시 바이너리는 같은 빌드의 `--candidate-provenance /private/provenance-TARGET.json`을 제공한다. 버전·바이너리 해시·대상과 출처 커밋 형식을 확인한다. 이 검사는 후보의 서명이나 게시를 증명하지 않는다.
- `--profile development`는 새 앱을 생성한 뒤 프로젝트 실행 파일과 Codex·Claude Code·Pi·OpenCode v2·Kilo 설정, Cline CLI 전용 파일과 프로세스 환경, Hermes 등록 인수, 디렉터리 해시, SDK·MCP 지침·명령, 리소스·프롬프트, UI 동기화 전후 MCP의 설치 상태와 버전·해시, CLI·MCP·설치 파일의 Button 원본 바이트까지 대조한다. 에이전트 모델을 실행하거나 서버에 앱을 등록하지 않는다. 실제 모델의 도구 호출·앱 변경과 dev/prod 인수는 별도 기록한다.
- `result.json`만 결과로 보존한다. 검사에서 생성한 임시 앱과 설정 디렉터리는 종료 후 정리한다. 관리자용 웹 Codex는 [시연 전 점검](CODEX-CONSOLE.md#관리자-시연-전-점검)을 따른다.

### 설치별 DB·실행 환경·파일

Linux에서 한 Core가 하나의 PostgreSQL 클러스터와 로컬 Docker를 사용하는 경우에 적용한다. 해당 호스트의 `MIY_STATE_DIR`와 `MIY_DATABASE_CONTAINER`를 명시하고 승인된 Compose 래퍼의 절대 경로를 지정한다. [운영 안내](SERVER-OPERATIONS.md#miyworks-호스트-2026-11-16)에서 실제 값을 확인한다. 래퍼의 `postgres` 서비스 ID와 지정 DB 컨테이너가 다르면 중단한다. Core DB 이름은 `miy_core`다. 배포·삭제가 진행 중이면 각 스냅샷에 시차가 생길 수 있다.

```sh
python3 -B scripts/check-platform-isolation.py --compose-wrapper /absolute/path/to/approved-wrapper
```

- [DB 권한 검사](../scripts/check-database-isolation.sql)는 준비된 DB마다 실행·마이그레이션·소유 역할의 로그인, 연결 상한, 상속과 소속, 다른 설치·Core·그 외 DB의 CONNECT 권한, 실제 세션의 접속 DB를 확인한다. [스키마 검사](../scripts/check-installation-schema.sql)는 각 앱 DB에서 테이블 소유권, DDL, 마이그레이션 이력 접근, 검색 경로를 확인한다. 카탈로그 및 권한을 조회하며 앱의 업무 행은 읽지 않는다.
- [실행 검사](../scripts/check-platform-isolation.py)는 실행 대상과 현재 실행 중인 설치를 대조한다. 컨테이너·릴리스·이미지와 네트워크 참여자, DB 경로, 실행 권한, 파일시스템, 장치, 자원 한도, 루프백 공개 상태를 확인한다. Docker의 필요한 필드만 요청한다. 외부 통신 차단, 물리적 호스트 분리나 앱 내부의 사용자별 행 권한을 보증하지 않는다.
- [파일 검사](../scripts/check-storage-isolation.py)는 설치당 첨부 최대 8개, 전체 최대 512개의 위치와 inode·크기를 대조한다. 원본은 기본적으로 읽지 않는다. 직접 만든 테스트 파일만 있는 설치 두 곳 이상을 `--installation UUID`로 각각 명시한 경우 `--verify-bytes`를 추가해 SHA-256까지 검사할 수 있다. 지정한 설치에 첨부가 하나도 없으면 `selected_installations_without_attachments`와 해당 설치 수를 반환한다. 위치 검사는 NOT_RUN이고, 명시한 전체 표본이 필요한 `--verify-bytes` 검사는 FAIL이다. 존재하지 않는 설치나 메타데이터에 있는 파일의 실제 누락도 FAIL이다. 과거 경로와 분할 경로 양쪽에서 중복을 찾는다. 앱을 통한 업로드·다운로드·ACL 회수의 동작 확인을 별도로 수행한다.
- 출력은 합계와 위반 건수만 담는다. 종료 코드 0은 PASS, 1은 FAIL, 2는 표본 부족에 따른 NOT_RUN 또는 인자 오류다. 하나라도 실패하면 전체 FAIL이다. `python3 -B scripts/test-platform-isolation.py`와 `python3 -B scripts/test-storage-isolation.py`는 실행 환경을 바꾸지 않고 잘못된 권한·네트워크·파일 표본을 잡아내는지 검사한다.

## 루트 Playwright 설정

루트 `playwright.config.ts`(`pnpm test:e2e`)는 명시적인 격리 상태·DB·origin·빌드 경로(`MIY_STATE_DIR`, `MIY_DATABASE_CONTAINER`, `MIY_TEST_ORIGIN`, `MIY_TEST_WEB_DIST`, `MIY_FIXTURE_DIST`, `MIY_BROWSER_CDP`)를 요구하는 `validation.spec.ts`, `development-login.spec.ts`만 실행한다. 운영 `.local`·DB와 `web/platform/dist`는 거부한다. 이 호스트에서는 `check.sh` 대신 정적/격리 도구를 사용한다. `validation.spec.ts`는 `stack-ui.sh up` 뒤 그 상태(`MIY_STATE_DIR=.local/stack-ui`, `MIY_DATABASE_CONTAINER=miy-stack-ui-postgres-1`, `MIY_TEST_ORIGIN=http://localhost:18300`, `MIY_TEST_WEB_DIST=.local/stack-ui/site`), 별도 fixture 빌드와 CDP로 연 Chromium으로도 실행할 수 있다. 다른 spec은 자기 설정과 서버를 함께 쓴다.

| spec | 설정 | 서버 |
| --- | --- | --- |
| `runtime-health`, `platform-shell`, `runtime-confirmation`, 개인 설정·콘솔 기능(사용자 전환 시작 포함)·알림·런처·보조 패널과 홈 카드(`panels`)·사용자 전환 포털 화면(`switch-user`)·통합 검색(`search`) | `scripts/runtime-regression/ui.config.ts` | 격리 빌드 preview + 모의 API·모의 앱 프레임(`tests/frame-mock.ts`) |
| `cli-experience`, `cli-install` | `tests/cli-experience.config.ts` | 격리된 프로덕션 빌드의 Vite preview + 모의 API |
| `surface-boundaries` | `tests/surface-boundaries.config.ts` | 세 목적의 UI·환경별 이동 계약과 콘솔의 MF 미적재를 검사하는 모의 서버 |
| `http-ip` | `scripts/runtime-regression/http-ui.config.ts` | 비 loopback IPv4의 격리 preview |
| `server-ui` | `scripts/runtime-regression/server-ui.config.ts` | 일회용 PostgreSQL과 이 작업본의 코어. 기본 포트가 사용 중이면 [격리 검사 안내](../scripts/runtime-regression/README.md)에 따라 `MIY_SERVER_UI_PORT`로 시작 포트를 지정 |
| `stack-ui` | `scripts/runtime-regression/stack-ui.config.ts` | `stack-ui.sh`의 일회용 전체 스택 |

### 앱 간 API

- `python3 scripts/test-inspection.py --shared`는 폐기용 PostgreSQL, 두 앱의 개발·운영 설치, 실제 코어의 HTTP 인증·승인과 서명 검사를 사용한다. 제공 앱의 응답은 시험 서버가 만든다. 승인 전후의 사용자별 결과와 제공 앱 호출 횟수를 함께 확인한다. 일반 Rust 검사에서 이 시험은 제외된다. 이름이 바뀌어 지정한 시험을 실행하지 못하면 검사에 실패한다.
- 변경 경로를 수정했다면 `python3 scripts/test-sdk-acl.py`도 실행한다. 미리보기, 실패, 동시 요청 뒤의 DB 값과 처리 기록을 검사한다. 이 검사는 OAuth 클라이언트나 배포된 앱의 동작을 보증하지 않는다.
- 원격 폼을 변경하면 실제 클라이언트에서 `check_confirmation`의 **두 변경 전후 값이 화면에 모두 표시**되는지 확인한다. 하나만 확인했을 때 거절, 모두 확인했을 때 수락을 검사한다. HTTP 응답에 값이 포함됐어도 터미널이 줄을 숨길 수 있다.
- 실제 서비스에서는 시험 전용 개발 앱으로 인증, 승인·거절과 회수, 같은 요청의 중복 제출 뒤 원본 값을 확인한다. 사용한 클라이언트 버전, 사용자 역할 및 자동으로 대신 응답한 구간을 함께 기록한다.
- `tests/admin-workspace.spec.ts`에서 제공 앱 쪽 승인 방향, 거절·조회·회수와 취소, 환경과 버전 고정을 확인한다.
- 배포 전 공유 API 비교를 변경하면 `--shared`로 사전 검토 응답을, `tests/production-releases.spec.ts`와 `tests/console-features.spec.ts`로 운영 승격과 공식 앱 업데이트 화면을 확인한다. `scripts/check-cli-recovery.py --cli <실행 파일>`로 CLI가 사전 검토의 공유 API 정보를 유지하고 `--dry-run`에서 배포를 제출하지 않는지 확인한다.
