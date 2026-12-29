# miy.works CLI 0.36.0 게시와 공식 앱 갱신

2026-12-29 UTC에 [통합 설치](https://portal.miy.works/cli/install#cli-setup)에 CLI 0.36.0을 게시하고 서울 서버의 개인 CLI와 웹 Codex 전용 CLI를 같은 실행 파일로 갱신했다. 코어·워커·포털 웹도 [소스 05e4fbe](https://github.com/hurxxxx/miy-v2/commit/05e4fbe2455205fbaa79ac85566f1a13acca45f8)를 사용한다. 코어 DB는 schema 59를 유지했다. [파일, 해시와 검증 범위](miy-works-cli-official-0.36.0-2026-12-29.json)를 함께 확인한다.

## 배포 결과

- [CLI 빌드 52433158924](https://github.com/hurxxxx/miy-v2/actions/runs/52433158924)에서 macOS와 Linux의 x64·ARM64, Windows x64 패키지와 Linux DB 연결 도구 2종을 가져왔다. 게시 전에 GitHub 산출물의 크기·해시·소스 커밋, 압축 파일과 내부 실행 파일을 대조했다. 두 Linux 실행 파일이 요구하는 glibc는 최대 2.39다.
- [Windows 설치기 빌드 52435707471](https://github.com/hurxxxx/miy-v2/actions/runs/52435707471)에 같은 Windows ZIP과 `miy.exe`의 SHA-256을 지정했다. Windows Server 2022의 PowerShell 5.1.20348.6016에서 설치기 검사 24건이 통과했다. 공개 다운로드 8개와 체크섬을 HTTPS로 다시 확인했다. 이전 0.35.1 패키지 8개도 해시가 일치한다.
- 개발 번들 0.24.0, Rust SDK 0.13.0, 기본 UI 2.1.2를 유지하고 지침을 1.13.0으로 갱신했다. [기존 프로젝트 갱신](../RUNNING.md#cli-업데이트와-mcp-갱신)은 프로젝트별로 진행한다. 사용자 PC나 원본 업무 프로젝트의 파일은 수정하지 않았다.
- 코어와 워커 전환에 1.06초, 다운로드 인덱스와 개인 CLI 전환에 1.04초가 걸렸다. 각각 서비스 중지 시작부터 기동 확인까지 측정했다. 세 포털의 상태 확인 API와 실행 중인 설치 20개의 상태 검사가 통과했다. 앱 화면 검사 결과는 아래 표에 따로 기록했다. 프레임과 로그인 테마는 `c30d7d6`을 유지했다.
- Nginx가 쓰는 공개 디렉터리 `/projects/miy-v2/prod/web/platform/dist`를 `server.json`의 `webRoot`에 명시했다. 별도 작업본의 빌드 파일 114개가 공개본과 일치했다. 새 해시 파일 12개를 추가하고 기존 파일을 남겼다. 웹 Codex의 전용 CLI와 번들 카탈로그를 갱신하고 미리보기 페이지의 중복 HSTS 헤더를 제거했다. 게이트웨이와 화면 파일은 유지했다.

## 공식 앱

개발 7개와 기존 운영 4개에 대해 [공식 카탈로그](../../registry/apps/catalog.json)의 소스·압축본 해시와 설치를 확인했다. 개발 4개와 운영 4개의 버전을 바꿨다. 로그인 후 앱 화면과 API 검사는 운영 4개 모두와 개발 6개가 통과했다. 문서·PMS·화이트보드의 개발판은 이미 최신이었다. 운영 4개는 개발에서 인수한 릴리스와 이미지가 일치하고 미적용 마이그레이션이 0건이었다. 운영 신규 설치는 하지 않았다. PLM은 공식 카탈로그에 등록된 릴리스가 없다.

| 앱 | 개발 | 운영 | 개발 인수 | 웹 테스트 | Rust 테스트 |
| --- | --- | --- | --- | ---: | ---: |
| 문서 | 0.3.2 유지 | 0.3.1 → 0.3.2 | 통과 | 138 | 52 |
| PMS | 0.1.4 유지 | 0.1.3 → 0.1.4 | 통과 | 558 | 72 |
| 화이트보드 | 0.3.2 유지 | 0.3.1 → 0.3.2 | 통과 | 72 | 29 |
| 메신저 | 0.2.1 → 0.2.2 | 0.2.1 → 0.2.2 | 통과 | 193 | 58 |
| 게시판 | 0.1.0 → 0.1.1 | 미설치 | 통과 | 67 | 61 |
| 플래너 | 0.1.0 → 0.1.1 | 미설치 | 통과 | 130 | 49 |
| 드라이브 | 0.1.0 → 0.1.1 | 미설치 | 목록 조회 503, 인수 보류 | 85 | 38 |

**드라이브 개발판은 인수를 보류했다.** 0.1.0과 0.1.1 모두 공간 목록에 사용자·그룹 조회가 필요하다. 기존 설치에는 디렉터리 조회를 승인한 이력이 없다. 새 프레임이 열린 뒤 `GET /v1/spaces`가 재검사에서도 HTTP 503 `acl_directory_unavailable`을 반환했다. 관리자가 검토할 항목은 개발판의 `platform:directory:read`다. 파일·알림을 포함해 설치 권한을 변경하지 않았다.

- 문서와 화이트보드에 공용 조회 작업이 각각 3개 추가됐다. 검토한 연결 명세에서 기존 작업의 삭제·변경과 새 연결 승인은 없었다. 모든 앱의 테스트에서 실제 직원 간 편집은 제외했다.
- 변경 전 백업의 데이터베이스 51개 중 코어 73개 테이블과 공식 앱 DB 11개, 201개 테이블의 복원을 확인했다. 버전을 바꾼 8개 설치는 배포 직후 기존 설치·DB·스키마·승인 및 데이터 해시가 일치했다.
- 프레임을 연 뒤 198개 테이블은 행 수와 해시까지 같았다. 게시판 개발판에 기본 제안 채널 한 건이 생겼고 메신저 두 환경에서 디렉터리 캐시 각각 한 건의 갱신 시각만 바뀌었다. 다른 필드는 격리 복원본과 대조했다. 게시판과 드라이브에는 최초 실행용 프레임 출처가 할당됐다. 기존 프레임 주소·사용자 및 그룹 권한·다른 앱 설치 상태와 공식 앱 파일 목록의 해시를 확인했다.

## 실행한 검사

| 범위 | 명령 및 확인 결과 |
| --- | --- |
| 서버와 CLI | `bash scripts/check-static.sh rust` 통과. 기본 구성 369건, CLI 전용 구성 217건과 각 구성의 웹 Codex 6건이 통과했다. `cargo test --release --locked -p miy --bin miy`에서 기본 369건이 통과했다. 13개 격리 전용 검사 중 공유 권한·관리 조회·빌드 API·콘솔·공유 개발 DB 5개는 별도 PostgreSQL로 실행해 통과했다. 구성별 건수를 합산하지 않는다. |
| 화면 | `pnpm typecheck`, 번역·색상 검사, 설치·로그인 34건과 관리 화면 64건 통과. 네트워크와 작업본을 분리한 `bash scripts/check-static.sh web`에서는 공용 UI 65건, 포털 374건, CLI 34건, 출처 경계 39건, HTTP 화면 1건이 통과했다. [공개 설치 안내](https://portal.miy.works/cli/install#cli-setup)에서 1380px와 390px 화면, 설치 명령과 EXE 링크, 첫 릴리스 노트를 대조했다. |
| 게시 | `scripts/stage-cli-release.py`, `scripts/stage-windows-installer.py`로 별도 디렉터리에서 검증했다. `python3 scripts/check-cli-downloads.py --origin https://portal.miy.works --expected-commit 05e4fbe2455205fbaa79ac85566f1a13acca45f8`로 7개 파일을 확인했다. Windows EXE·ZIP·내장 `miy.exe`, 양쪽 설치 스크립트, 에이전트 안내와 노트도 게시 파일과 대조했다. |
| 사용자 설치 | 격리된 0.35.1 설치에서 버전 조회 캐시를 갱신한 뒤 `update_available`과 설치 주소를 확인했다. Linux x64에서 `install.sh --no-modify-path`로 새 설치·0.35.1 갱신·재설치를 확인했다. Fish 4.2.1로 특수 문자 경로를 확인했다. 새 `app init` 및 기존 0.35.1 프로젝트의 `app check --harness-only`, `app setup`, 재검사를 마쳤다. SDK와 업무 코드, Cargo 설정의 해시가 유지됐다. |
| 로그인과 MCP | `node scripts/check-platform-connection.mjs --account admin --browser-channel chromium --profile development`로 게시 CLI와 실서버를 대조했다. 검증 18단계와 별도 정리 7단계가 통과했다. 세 출처 로그인, 개인 CLI 기기 승인, 임시 프로젝트·stdio MCP, 에이전트 7종 설정을 확인했다. 개발·업무 HTTP MCP는 공개 메타데이터와 인증 전 401 응답을 확인했다. |
| 웹 Codex | `update_installed.py`의 stage·preflight와 `install.sh`의 apply를 실행했다. 전용 CLI와 패키지, 설치 파일 447개를 대조했다. `check-release-isolation.py`와 웹 응답 200·미인증 401·미인증 프리뷰 403이 통과했다. |
| 앱 | 고정 버전으로 `app source-pin`, `app check`, 웹 1,243건과 일회용 PostgreSQL을 포함한 Rust 359건이 통과했다. `app deploy`와 `app promote`는 사전 검토를 거쳐 `--if-current`로 수행했다. 검증이 통과한 개발 릴리스는 `app accept` 결과를 저장했고 두 포털에서 로그인 후 실제 화면과 API 응답을 재검사했다. |
| 게시 기록 | `check-doc-links.py`, `check-cli-version.py`, `check-api-compat.py` 통과. `test-cli-version.py` 8건, `test-windows-installer-package.py` 19건, `test-official-apps.py` 16건, `test-api-compat.py` 12건이 통과했다. |

## 실패와 재검사

- 첫 후보 `1edf406` 검사 중에 원격 main이 바뀌어 처음 받은 CLI를 게시하지 않았다. 새 소스의 첫 요청 `52431087528`은 GitHub 대기열에 늦게 들어가 작업을 시작하기 전에 취소했다. 게시에는 위의 성공한 실행만 사용했다.
- Unix 설치 검사에서 Bash의 치환 규칙 때문에 Fish 경로 검사가 실패했다. 최신 소스의 인용 처리로 고쳤고 Linux에서 21건이 통과했다. macOS 전용 8건은 Linux에서 건너뛰었다. 실제 Fish에서 한글·따옴표·역슬래시를 포함하는 경로를 확인했다.
- 게시 후 Fish 검사에서 `--persist-path`를 요청하고도 `.profile` 생성을 실패로 판정한 검사 오류가 있었다. 설치 스크립트의 명세대로 POSIX 셸과 Fish 양쪽에서 경로를 확인하도록 검사를 고쳤다. 재설치 뒤 두 설정 파일의 해시가 같았고 두 셸에서 같은 실행 파일을 선택했다.
- 이전 공식 앱에 새 CLI로 `app check`를 실행하면 `bundle_version_mismatch`가 발생했다. 일부 0.17.2 번들에 다른 시기의 CLI를 적용했을 때 `cli_guidance_invalid`도 확인했다. 원본을 유지하고 각 앱의 번들과 지침에 맞춰 CLI 0.26.0 또는 0.33.0으로 재검사했다.
- 일회용 실행 경로, 브라우저 캐시 쓰기 경로와 모의 운영 검사에 전달된 실제 상태 경로를 분리했다. `test-core-ops.py` 111건, `test-up-state-dir.py` 12건과 브라우저 검사가 통과했다. 종료한 작업용 CLI 세션은 재조회에서 `login_required`로 확인했다.

## 미실행 범위

`NOT_RUN`은 실제 Windows 11·macOS 사용자 설치와 서명·공증, 일반 직원 간 실제 업무 편집, 인증한 원격 MCP 쓰기, 새 코딩 에이전트의 독립 인수다. 실제 단말 또는 별도 사용자와 권한이 필요한 절차다. 다른 호스트용 검증 스택은 실행하지 않았다. 원본 파일과 복구용 해시를 검증했고 실제 서비스 되돌리기는 실행하지 않았다. 포털에 게시했으며 GitHub 정식 릴리스와 태그는 만들지 않았다.

## 복구 위치

- 변경 전 DB·비공개 상태 복구점은 `/srv/miy-backups/online/20261229T014643Z`이다. 호스트 보관 정책에 따라 다음 변경 전 백업이 성공하면 회전한다.
- 코어·CLI·기존 인덱스와 웹·설정 백업은 `/srv/miy-backups/platform/cli-official-0360-20261229T0145Z`, 웹 Codex 백업은 `/srv/miy-backups/codex-console/cli-official-0360-20261229T0145Z`에 있다.
- `/srv/miy-prod/evidence/cli-official-0360-20261229T0145Z`에 이전 설치와 이미지, 배포 영수증, 검증 결과 및 `RECOVERY.md`를 남겼다. 게시한 패키지와 이전 버전의 바이트를 그대로 유지한다. 앱 복구에는 [운영을 이전 릴리스로 되돌리기](../RUNNING.md#운영을-이전-릴리스로-되돌리기)를 따른다.
