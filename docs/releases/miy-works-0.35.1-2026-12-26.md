# MIY 0.35.1 배포와 회귀 검사 정리

2026-12-26 UTC · [배포 소스 3f829d8](https://github.com/hurxxxx/miy-v2/commit/3f829d8625a527db33a7024623e2fffefe5c98e8) · [배포 파일, 해시, 복구 위치와 실서버 결과](miy-works-0.35.1-2026-12-26.json) · [직전 검토의 실패와 수정 내역](miy-works-shared-2026-12-26.md#독립-재검증과-후속-수정)

## 적용 범위

서울 설치에서 13시 08분 31초에 코어와 워커를 교체하고 13시 08분 34초에 플랫폼 웹을 확인했다. 개인 CLI와 웹 Codex 전용 CLI를 0.35.1로 갱신했다. 프레임과 웹 Codex의 게이트웨이·화면은 다시 빌드한 파일과 일치해 유지했다. schema 56, SDK 번들 0.24.0, Rust SDK 0.13.0, 지침 1.12.0과 공용 UI 2.1.2를 그대로 사용한다.

- 공식 앱에서 동일한 이미지에 여러 빌드가 연결돼도 배포할 빌드의 공유 API로 사전 점검한다. 조회와 변경 승인을 구분해 실제로 영향을 받을 수 있는 삭제를 알린다. 확인창을 연 뒤 영향이 달라지면 다시 검토해야 한다. 서버 응답의 요약이 객체여도 화면이 사라지지 않는다.
- Codex 프로젝트 설정에 별도 MIY 설정 경로와 컨텍스트를 전달할 환경 변수 이름을 반영했다. CLI의 업무 MCP 출력과 승격 명령 설명도 [설치 안내](https://portal.miy.works/cli/install#mcp-setup)와 맞췄다.
- 업무 앱 배포, 계정 활성화, 사용자 역할과 설치 권한 변경은 하지 않았다. 전후 정렬된 목록의 해시를 대조했다. 설치 39건과 설치별 승인 58건, 사용자 직접 권한 15건이 일치했다. 계정이나 업무 데이터 전체의 동일성을 검사한 것은 아니다.
- 이후 커밋은 검사 도구와 문서다. `python3 scripts/check-cli-version.py`로 게시 커밋 이후 CLI 빌드 입력의 차이가 없음을 확인했다.

## 무엇을 검증하도록 바꿨나

| 놓칠 수 있었던 문제 | 변경과 확인 방법 |
| --- | --- |
| 테스트 이름을 틀려도 Rust가 0건 실행 후 성공으로 종료 | [실행기](../../scripts/checked_rust.py)가 지정한 이름의 성공을 정확히 한 번 요구한다. 없는 이름은 실패하고 실제 Docker·DB 검사는 통과했다. |
| Docker 결과를 중복 기록하면 누락된 항목이 있어도 총합 일치 | 묶음별 이름 중복, 건수 불일치와 실패 항목을 거부한다. 정리 작업의 오류도 실패한다. |
| Rust 지침 검사에서 소스나 문구만 찾고 설치 안내의 명령을 실행 가능한지 확인하지 않음 | 단순 문구 검사 2건을 제거하고 설치 API의 출력에서 명령 7개를 추출해 실제 인자 파서로 확인한다. 게시한 CLI의 도움말·명령 설명도 대조했다. 사용하지 않는 소스 검색 스크립트와 중복 브라우저 설정을 정리했다. |
| 현재 버전을 이전 버전으로 넣어도 업그레이드 성공으로 기록 | 같은 CLI와 같은 번들을 각각 거부하는지 확인했다. 0.35.0에서 개인 CLI를 갱신하고, 별도로 0.34.0의 번들 0.23.0에서 0.24.0으로 옮겼다. 미커밋 작업·사용자 SQL 보존과 파일 충돌 시 중단을 확인했다. |
| 느린 응답이 화면을 덮거나 중복으로 저장되는데도 성공 | 응답 순서를 뒤집고 오래된 응답 처리 후 선택한 앱·리비전·요청 본문을 검사한다. 운영 배포 사전 점검과 공식 앱 확인 후 승인 변경을 포함한다. |
| 경고가 없다는 검사에서 첫 응답의 처리가 끝나기 전 통과 | 추가 CSS 적용을 확인하고 같은 빌드의 응답을 처리한 다음 새 빌드 응답을 보류한다. 새 응답을 풀 때만 경고가 나타나야 한다. 별도 사본에서 비교 조건을 뒤집자 해당 검사가 실패했다. 원본에서 4회 반복 통과했다. |
| 캡처, 호스트의 다른 브라우저 메모리, 정리 절차가 성공 건수에 포함 | 캡처 전에 테마 색과 화면 넘침을 검사한다. 다른 브라우저까지 합산하는 측정을 제거했다. 유휴 측정은 따로 기록하고 기본 검사에서는 앱 10개를 연 상태에서 목록 요청이 밀려도 중복 호출이 없고 다음 요청이 재개되는지 확인한다. 연결 검사의 종료·로그아웃은 별도 집계한다. |

판정 기준은 [검증 지도](../CHECKS.md)에 있다. 플랫폼 코어, 공용 UI·프레임, CLI·SDK 템플릿과 운영·검증 스크립트를 대상으로 했다. 단일 단언이라도 실제 동작이나 공개 규격을 검증하면 유지했다. 소스 검색으로 얻는 후보 수나 반복 실행한 공통 단계의 합계를 독립 업무 시나리오 수로 쓰지 않는다.

## 실행 결과

각 행은 별도 범위다. 기본·최소 기능, 재시도, 브라우저 반복 실행을 합산하지 않는다. Cargo와 pnpm은 서비스 계정으로 실행했고 빌드 출력은 일회용 경로에 두었다.

| 결과 | 명령 또는 경로 | 확인한 범위 |
| --- | --- | --- |
| PASS | `bash scripts/check-static.sh rust` | 포맷·Clippy, 기본 MIY 343건과 Codex 6건, 최소 기능 MIY 196건과 Codex 6건. 기본 테스트에서 별도 실행하도록 지정된 12개는 기본 통과 수에서 제외했다. |
| PASS | `python3 scripts/runtime-regression/run.py` | 실제 Docker와 일회용 PostgreSQL에서 권한 28건 포함 168건. 실패·중복·묶음별 건수 차이 없음. 테스트와 정리 모두 정상 종료. |
| PASS | `python3 scripts/check-server-builds.py`, `check-development-database.py`, `check-database-network.py`, `test-inspection.py`, `test-inspection.py --shared`, `test-sdk-acl.py` | 일회용 DB·네트워크에서 빌드, 개발 DB, 권한에 따른 응답과 저장, SDK의 실제 PostgreSQL 접근 확인. |
| FAIL → PASS | `python3 ops/miy-works/test_database_archive.py` | 자동 커밋하던 시험 DB에서 0054의 잠금이 실패했다. SQLx와 같이 각 마이그레이션을 트랜잭션으로 실행해 3건을 통과했다. 적용된 SQL 파일은 변경하지 않았다. |
| PASS | `scripts/checked_rust.py` 및 개별 시험 환경 | 디스크 한도, 이전 SDK 앱 빌드, 로컬 첨부 파일 왕복과 두 역할의 직접 접근 거부, DB 생성·마이그레이션 중단과 복구 17개 조건. 전용 자식 워커는 부모 검사가 실행한다. |
| PASS | `MIY_HOSTED_CONTAINER_TEST=1 python3 -m unittest discover -s ops/codex-console` | 웹 Codex 89건. 컨테이너 검사를 명시적으로 포함했다. |
| FAIL → PASS | `MIY_HTTP_TEST_HOST=172.17.0.1 bash scripts/check-static.sh web` | 타입 검사와 빌드 후 기본 브라우저 **400건** 통과, 건너뜀 0건. 공용 UI 80, 플랫폼 261, 설치 23, 화면 경계 35, HTTP 1. 설치 화면 검사에서 네트워크 변경으로 소스 모듈 로딩이 중단돼 배포용 빌드를 미리 보기로 제공하도록 고쳤다. 유휴 측정과 같은 포트를 쓰던 재실행은 순차 실행으로 전환했다. |
| FAIL → PASS | `pnpm exec playwright test --config scripts/runtime-regression/server-ui.config.ts` | 이전 포트가 같은 서버의 다른 서비스와 겹쳐 시험용 포트를 분리했다. 실제 코어와 일회용 PostgreSQL로 10건 통과. 일반 사용자·개발자·관리자와 CLI 기기 승인 포함. 실제 IdP 로그인은 아래와 별개다. |
| FAIL → PASS | `tests/app-frames.spec.ts`의 FV-02·07을 Chromium에서 별도 실행 | 기존 검사는 홈 이동 시 경고가 없어 실패했다. 실제 포털·프레임 빌드와 시험 API로 같은 프레임과 초안 유지, 탭 닫기 취소, 입력 제거 후 닫기, 키보드 이동과 인쇄 전 이벤트를 확인했다. 전체 스택 검증 범위는 아래에 구분했다. |
| PASS | `node scripts/check-cli-guidance.mjs`에 이전 CLI·번들을 따로 지정 | 게시 바이너리와 이전 두 버전의 설치·이전 14개 항목. 현재 버전을 비교 대상으로 잘못 지정한 두 실행은 예상대로 실패했다. |
| PASS | `scripts/check-cli-output.py`, `check-cli-install.py`, `check-cli-recovery.py`, `check-cli-reports.py` | 게시한 Linux 실행 파일로 출력 17건, 설치 17건, 오류 복구 11건과 보고서 검증. |
| PASS | `scripts/test-cli-version.py`, `test-cli-release.py`, `test-cli-downloads.py`, `test-windows-installer-package.py`, `test-online-cli-install.py` | 게시 정보 갱신 뒤 각각 8·3·3·19·4건. |
| PASS | `scripts/runtime-regression/test_cleanup.py`, `test_ui_cleanup.py`, `python3 scripts/check-doc-links.py`, `git diff --check` | 검증 실패·정리 오류 처리, 문서 링크와 변경 형식 확인. |

### 유휴 측정

`MIY_MEASURE_TAB_COST=1 pnpm exec playwright test --config scripts/runtime-regression/ui.config.ts panels.spec.ts --grep "idle cost"`를 별도로 실행했다. Chromium 헤드리스와 시험용 앱을 사용했다. 개별 업무 앱의 실제 자원 사용량이나 성능 보장값으로 해석하지 않는다.

| 상주 앱 | 측정 시간 | 목록 조회 | 전체 요청 | 렌더러 RSS |
| ---: | ---: | ---: | ---: | ---: |
| 1 | 300초 | 100 | 107 | 153 MiB |
| 5 | 300초 | 100 | 111 | 190 MiB |
| 10 | 300초 | 100 | 116 | 219 MiB |

## 게시와 실제 설치 확인

| 결과 | 확인 방법과 결과 |
| --- | --- |
| PASS | 변경 전 `MIY_BACKUP_CLASS=change /usr/local/sbin/miy-prod-online-backup`을 실행하고 일회용 PostgreSQL에 복원해 확인했다. 호스트 전용 반영 도구와 복구 절차는 배포 기록의 보호된 경로에 보관한다. |
| PASS | [CLI 빌드](https://github.com/hurxxxx/miy-v2/actions/runs/51948382066)와 [Windows 설치기](https://github.com/hurxxxx/miy-v2/actions/runs/51950897763) 성공. Windows Server 2022·PowerShell 5.1에서 설치기 24건 통과. Linux 양쪽 아키텍처에서 필요한 최대 glibc 심볼은 2.39다. |
| PASS | `nginx -t`, `systemctl is-active`와 공개 HTTPS 응답으로 코어·워커·Nginx·웹 Codex 서비스 2개, 포털·콘솔·개발 포털을 확인했다. 코어와 워커의 실행 파일이 배포본과 일치했다. |
| PASS | `python3 scripts/check-cli-downloads.py`와 별도 설치기 대조로 CLI 5개, DB 터널 2개, Windows 설치기의 공개 파일을 확인했다. 이전 게시물 8개도 유지했다. 새 Linux 홈에 공개 스크립트로 설치하고 명령 설명을 대조했다. 설치 페이지의 업무 연결 예시 3개 복사와 인증 없는 업무 MCP의 HTTP 401도 확인했다. |
| PASS | 실제 관리자 로그인으로 개발 앱 29건의 승격 사전 점검을 조회했다. 2건에서 추가되는 공유 API 6개가 보였다. 실제 승인을 바꾸지 않았다. 삭제·변경·호출자별 경고는 시험 DB와 시험 응답에서 확인했다. |
| PASS | 실제 콘솔 로그인 직후 저장 불가능한 본문을 보내 HTTP 422를 확인했다. 610초 뒤 저장 버튼을 눌러 브라우저에서 실제 저장 본문을 차단하고 같은 무효 본문을 전달했다. 서버가 HTTP 403과 재인증 요구를 반환했다. 저장되지 않았다는 안내, 실제 재로그인 뒤 같은 운영 권한 화면 복귀, 자동 재전송 없음, 승인 리비전 유지와 시험 세션 로그아웃을 확인했다. |
| FAIL | `node scripts/check-platform-connection.mjs --profile development` 기본 계정은 실제 IdP 로그인에 실패했다. 해당 시험용 일반 개발자 계정은 비활성 상태였다. 활성화하거나 관리자 결과를 이 항목에 합산하지 않았다. |
| PASS | 같은 명령에 `--account admin`을 명시했다. 로그인·SSO, 콘솔과 두 포털의 관리자 표시 구분, 기기 인증, 프로젝트 MCP 호출, 7종 에이전트의 설정·등록 인자와 공용 UI 동기화 등 18단계, 정리 7단계 통과. 일반 개발자 입력이 없을 때 관리자 모드로 넘어가지 않는 것도 확인했다. 새 로컬 프로젝트에 일반 테이블을 추가한 뒤 `miy app check`의 마이그레이션·Rust·웹·API 계약 등 12가지 검사를 통과했다. |
| PASS | `python3 scripts/check-platform-isolation.py --compose-wrapper /usr/local/bin/miy-prod-compose`의 읽기 전용 집계에서 DB 39개, 역할 117개, 교차 DB 조합 4,446개, 앱 테이블 302개와 실행 중 컨테이너 20개에 위반이 없었다. 저장소는 7개 설치의 10개 파일에 대해 경로·누락·중복·inode를 확인했다. 실제 첨부 내용은 읽지 않았다. |
| PASS | 웹 Codex 전용 CLI 적용 후 웹 200, 미인증 콘솔 401, 미인증 미리보기 403. 격리된 시험 공간에서 소유자 방·미리보기는 200, 다른 사용자 접근은 404, 회수·재사용 요청은 401이었다. |

## 실행하지 않은 범위

- **NOT_RUN** · 이 서버에서 사용할 수 없는 이전 검증 스택과 기본 Compose를 전제로 하는 `scripts/check.sh`, 전체 `stack-ui.sh`, `app-frames.spec.ts`의 전체 스택 및 `check-server-config.py`는 실행하지 않았다. 이 호스트에서 허용된 개별 검사만 사용했다.
- **NOT_RUN** · Windows 11·macOS·ARM64 실기, Firefox·WebKit 인쇄, 실제 AI 모델의 작업 수행과 신규 원격 OAuth 클라이언트 등록은 이번 Linux 검사 범위에서 제외했다. Windows 설치기는 [실사용 인수 절차](../WINDOWS-ACCEPTANCE.md)를 별도로 유지한다.
- **NOT_RUN** · 실제 업무 앱의 승격·변경, 유효한 권한 저장과 GitHub 정식 릴리스는 수행하지 않았다. 설치 파일은 포털에 게시했다.

## 2026-12-27 추가 검토와 테스트 정리

`3b8daee`에 아래 변경을 더한 작업본을 별도 사본에서 검사했다. 서버와 CLI에 반영하지 않았고 위의 배포 결과도 바꾸지 않는다.

### 이 기록에서 찾은 누락

| 내용 | 처리 |
| --- | --- |
| 설치 안내 검사가 줄 첫머리의 명령 7개만 확인하고 문장 안의 명령은 확인하지 않음 | [설치 API 검사](../../crates/miy/src/cli_install.rs)가 문장 안의 `miy` 명령도 실제 인자 파서로 확인한다. 안내의 인자 하나를 잘못 바꾸자 실패했다. 게시된 안내에는 잘못된 명령이 없었다. |
| CLI 게시 때 갱신할 [응답 호환 기준](../../contracts/api-v1.published.json)이 0.35.0에 머물러 있음 | 0.35.1의 `3f829d8`로 갱신했다. 두 버전의 스키마가 같아 그동안의 판정에는 영향이 없다. |
| `check-static.sh scripts` 묶음과 공식 앱 7개의 자체 검사를 실행했는지 적지 않음 | 아래에서 실행했다. |

### 정리한 테스트

브라우저나 DB 검사가 같은 동작을 이미 확인하는 테스트, 상수·CSS 클래스를 그대로 옮겨 적은 테스트, 배포 번들에 포함되지 않는 코드만 부르는 테스트를 지웠다. 마지막 경우는 쓰지 않는 코드도 함께 지웠다.

| 범위 | 건수 | 내용 |
| --- | --- | --- |
| 공식 앱 웹 | 1278 → 1206 | 이전 화이트보드 저장 방식, 쓰지 않는 문서 보기 상태, 메신저 내려받기 도우미 등과 그 테스트. 일부는 실제로 쓰는 함수를 직접 부르도록 다시 썼다. |
| 공용 UI | 80 → 65 | 확인·입력 대화상자, 알림, 표의 클래스와 상태를 옮겨 적은 모델 테스트. |
| Rust | 코어 343 → 342, 게시판 63 → 61 | 단언이 없거나 테스트 안의 상수만 비교하던 3건. |
| 스크립트 | 6개 삭제 | 이전 화면이나 10월의 특정 앱을 전제로 해 실행할 수 없고 부르는 곳도 없던 인수 스크립트. |

공식 앱 7개의 배포 번들은 정리 전후가 바이트까지 같다. 공용 UI 코드에 결함 10개를 하나씩 넣었을 때 남은 검사가 모두 실패해, 지운 테스트가 맡던 동작을 계속 확인한다.

### 실행 결과

| 결과 | 명령 또는 경로 | 확인한 범위 |
| --- | --- | --- |
| PASS | `check-static.sh rust`의 각 명령 | 포맷·Clippy, 기본 MIY 342건과 Codex 6건, 최소 기능 MIY 196건과 Codex 6건. 첫 실행의 Codex 1건 실패는 임시 경로가 유닉스 소켓 길이 제한을 넘은 탓이며 짧은 경로에서 통과했다. |
| PASS | `check-static.sh web`의 각 명령 | 타입 검사와 빌드, 브라우저 385건. 공용 UI 65, 플랫폼 261, 설치 23, 화면 경계 35, HTTP 1. |
| PASS | `check-static.sh scripts`의 각 명령 | Python·Node 검사 36개와 문법 검사. `check-server-config.py`에서는 이 호스트에서 금지한 기본 Compose 부분을 제외했다. |
| PASS | 공식 앱 7개의 `pnpm typecheck`, `pnpm test`, `pnpm build`, `web/api-tools/generate.mjs --check` | 웹 테스트 1206건과 API 산출물 일치. |
| FAIL → PASS | 공식 앱 7개의 `cargo test --locked -- --include-ignored --test-threads=1`, `--check-openapi` | 일회용 PostgreSQL 18.3에서 359건. 문서 앱의 편집 세션 1건은 `pnpm build`의 `dist/server/codec.mjs`가 없어 실패했고 빌드 후 전체 52건을 통과했다. |
| PASS | `test-inspection.py`, `test-inspection.py --shared`, `test-sdk-acl.py` | 일회용 DB에서 권한별 응답·저장과 SDK 접근. |
| PASS | `python3 scripts/runtime-regression/run.py` | 일회용 Docker·PostgreSQL에서 권한 28건 포함 168건. 실패와 묶음별 건수 차이 없음. |
| PASS | 실행 파일과 공개 주소를 [배포 기록](miy-works-0.35.1-2026-12-26.json)과 대조 | 코어·워커·개인 CLI와 세 포털의 첫 화면 해시 일치. 백업과 복구 자료 존재. |

- **NOT_RUN** · 공식 앱의 재배포, 실제 로그인 검사와 위 기록의 나머지 미실행 범위는 이번에도 실행하지 않았다.
- 공식 앱의 설치본은 고정된 이전 커밋을 쓰므로 이번 정리의 영향을 받지 않는다. 다음에 앱을 게시할 때 새 버전과 커밋을 지정한다.
