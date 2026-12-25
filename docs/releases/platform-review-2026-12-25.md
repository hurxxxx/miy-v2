# 업무 데이터 연결·인증·운영 승격 후속 검토

2026-12-25 UTC · CLI 0.31.0 · 개발 번들 0.20.0 · Rust SDK 0.9.0 · 코어 스키마 53 후보

## 결론

Claude Code가 작업을 마치고 대기 상태에 들어간 뒤 커밋 `dbf1bc0` 이후 아직 커밋하지 않은 파일 73개를 검토했다. [앞선 검증 기록](business-data-2026-12-25.md)의 개선 방향은 유지했다. 특히 수신 앱 하나의 장애가 다른 앱의 이벤트 처리를 막지 않게 한 점, 설명만 고쳤을 때와 승인 범위가 바뀌었을 때를 구분한 점이 타당했다. 다만 재로그인, 늦은 로그아웃 통지, 웹 Codex 등록과 화면 갱신, 운영 승격, 대기 이벤트 등 여섯 영역을 추가로 보완했다.

아래 결과는 개발 작업본을 대상으로 직접 실행했다. 실제 서비스의 계정·업무 데이터·승인·배포 상태는 변경하지 않았다.

## 추가로 고친 동작

| 상황 | 검토 당시 | 수정 후 |
| --- | --- | --- |
| 같은 SSO 세션 ID로 재로그인 | 웹에는 다시 로그인했지만 업무용 MCP·REST는 같은 세션의 지난 로그아웃 때문에 거부됐다. | 인증 시각까지 비교한다. 토큰 갱신이면 이어서 확정할 수 있다. 세션이나 인증 시각이 달라지면 이전 준비 건·업로드 영수증을 재사용할 수 없다. 이미 처리한 요청은 요청 번호로 조회한다. |
| 늦은 로그아웃 통지 | 세션 단위 통지는 나중에 인증한 연결까지 끊었고 사용자 전체 통지는 토큰 발급·연결 생성 시각을 사용했다. | 실제 인증 시각으로 판단한다. 인증 시각이 통지와 같은 초이거나 더 이른 연결, 시각을 알 수 없는 연결을 종료한다. 더 늦게 인증한 연결은 유지하고 중복 통지는 무시한다. |
| 웹 Codex 등록 | 전용 클라이언트의 ID 토큰에 원래 인증 시각이 없었다. | 신규·기존 등록에서 `auth_time` 매퍼를 확인한다. 충돌을 덮어쓰지 않으며 같은 설정은 다시 만들지 않는다. 스키마 53부터 코어가 확인한 시각을 저장한다. |
| 웹 Codex 화면 갱신 | 세션 만료 직전 시작한 홈 갱신이 늦게 도착하면 닫힌 작업공간이 다시 표시됐다. | 만료·권한 회수 응답을 받으면 작업공간을 닫고 이전 응답을 무시한다. 다른 탭에서 로그아웃하면 다음 조회에서 닫는다. |
| 운영 승격 | 과거 운영 성공 이력 때문에 바뀐 검증 근거가 통과했다. 승인 요청이 DB 잠금을 기다리는 동안 검증 근거가 바뀌어도 승인에 성공했다. | 과거 이력과 별개로 새 신청의 검증 근거를 승인 시점에 다시 대조한다. 검토 전에 바뀌면 `resubmit_evidence`를 표시한다. 승인 도중 바뀌면 `409 promotion_review_changed`로 거부하고 배포 작업을 남기지 않는다. 다른 릴리스의 신청을 남긴 채 유효한 이전판으로 복귀할 수 있다. |
| 제공 앱 비활성화 | 이미 대기 중이던 이벤트가 수신 앱 복구 시 전달됐다. | 수집·발송 대상 선정과 각 이벤트 전달 직전에 제공 앱 상태를 확인한다. 유효한 구독의 보류분은 재활성화 후 순서대로 전달한다. |

인증 판단에는 [OpenID Connect의 토큰 갱신 규칙](https://openid.net/specs/openid-connect-core-1_0.html#RefreshTokenResponse)과 [로그아웃 통지 처리 규칙](https://openid.net/specs/openid-connect-backchannel-1_0.html#LogoutTokenValidation)을 참고했다. 같은 초의 로그인과 로그아웃을 구분할 수 없을 때 접근을 거부하는 것은 MIY의 보수적인 선택이다. 등록 코드는 [Keycloak 관리 API](https://www.keycloak.org/docs-api/latest/rest-api/index.html)의 전용 클라이언트 매퍼를 사용한다.

승격 검사에서는 검토자가 신청 행의 잠금을 기다리는 시점을 확인한 후, 실제 개발 API로 다른 검증 기록을 제출했다. 수정 전 응답은 HTTP 200이었다. 이 검사는 승인과 대기 작업의 일관성을 확인한다. 실제 운영판이 교체됐다는 의미는 아니다. 작업자는 실행 전에 조건을 한 번 더 확인한다. [PostgreSQL의 트랜잭션 격리](https://www.postgresql.org/docs/18/transaction-iso.html)와 [명시적 잠금](https://www.postgresql.org/docs/18/explicit-locking.html)을 기준으로 신청 행 잠금을 얻은 뒤 개발 런타임과 검증 자료를 같은 트랜잭션에서 확인한다.

## 유지한 개선과 확인 근거

- **권한과 데이터 경계** · 업무용 계정과 개발 위임, 앱과 환경, 허용 필드·행, 사용자·서비스 인증을 구분했다. 개발 위임으로 다른 앱·운영 환경·실제 업무 데이터에 접근하는 요청이 거부됐다.
- **앱 간 계약** · 설명과 독립적인 항목을 추가해도 기존 승인 범위가 넓어지지 않았다. 승인한 속성·작업에 영향을 주는 변경, 새 필수 입력과 상태 전이 규칙은 다시 검토한다.
- **검색과 파일** · 첫 페이지의 마지막 행이 삭제·변경된 경우, 같은 정렬값·누락값·긴 값, 초기 상태 추가, 시간대별 기록을 확인했다. 첨부가 거부되거나 응답이 유실되면 제공 앱의 기록으로 실제 연결 여부를 대조한다.
- **장애 격리** · 700건을 구독별로 처리했다. 중지된 앱과 응답하지 않는 앱이 있어도 정상 앱이 전부 수신했다. 제공 앱 비활성 중에는 보류하고 재개 후 중복을 확인했다. 요청 도중 취소된 트랜잭션이 다음 요청의 쓰기를 삼키지 않는지도 검사했다.
- **앱 수명 주기** · 앱 삭제 시 승격 신청과 구독 의존성을 정리하고 다른 앱의 DB와 파일이 유지되는지 검사했다. 이전 운영판으로 복귀할 때는 현재 운영 DB의 마이그레이션 상태와 연결을 다시 검사한다. 복귀 대상은 실행 코드이며 운영 데이터나 파일을 과거 시점으로 되돌리지 않는다.

## 실패와 수정 이력

| 처음 실행한 검사 | 결과와 원인 | 재실행 |
| --- | --- | --- |
| `python3 scripts/test-inspection.py` | FAIL · 같은 세션 ID의 새 인증을 업무용 MCP에서 거부 | PASS · 신규·이전·같은 초·시각 미확인, 세션별·사용자별 지연 통지와 중복 통지를 추가 검증 |
| `python3 scripts/test-business.py` | FAIL · 이전 운영 이력으로 같은 릴리스의 변경된 신청 근거가 통과 | PASS · 사전 검토와 실제 제출 차단, 철회와 다른 요청 유지 |
| 위 스크립트의 `recovery` 사례 단독 실행 | FAIL · 비활성 제공 앱의 대기 이벤트 전달 | PASS · 전체 업무 데이터 검사에서 보류·재개 확인 |
| `python3 scripts/test-site-brand.py --business` | FAIL · 웹 Codex의 실제 ID 토큰에 인증 시각 누락 | PASS · 신규 등록과 기존 설치 갱신을 각각 두 번 실행 |
| `hosted_previous_sdk_build` 첫 실행 | FAIL · 강제 오프라인 캐시에 `@radix-ui/primitive` 1.1.3 부재 | PASS · 별도 임시 캐시에서 잠금 파일대로 설치하고 이전 CLI 두 버전 확인 |
| `MIY_TEST_QUICK=1 python3 scripts/test-business.py`에 동시 재검증 추가 | FAIL · 같은 신청의 행 잠금을 기다리는 중 근거가 바뀌어도 HTTP 200 | PASS · 전체 검사와 실제 하네스 검사 모두 HTTP 409, 신청 유지와 배포 작업 미생성 확인 |
| `node ops/codex-console/check-browser.mjs --fixtures-only` | FAIL · 모의 서버가 `/auth/activity`를 정적 파일로 읽었다. 응답을 구현하니 세션이 끝난 작업공간이 이전 응답으로 다시 표시됐다. | PASS · 작업공간 재표시 차단, 권한 회수 안내와 다른 탭 로그아웃 반영 |
| `integration::real_database_isolation_migrations_and_crash_recovery` | FAIL · 예전 검사가 개발 전용 DB 준비 API로 운영 DB를 만들려고 해 `forbidden` 반환 | PASS · 거부와 작업 미생성을 확인하고, 해당 테스트의 임시 DB에서 배포 작업자의 DB 준비 코드를 사용해 17개 항목 검사 |

## 검증 범위와 실행 방법

개발 작업본에서 빌드하고 일회용 PostgreSQL·Keycloak·브라우저와 앱 컨테이너로 확인했다. 표의 개수는 검사별로 집계한 수치다. 기능 조합을 바꿔 반복한 검사도 있어 전체 합계로 쓰지 않는다.

| 범위 | 실행한 명령과 방식 | 결과 |
| --- | --- | --- |
| 코어·CLI | `bash scripts/check-static.sh rust` | PASS · 형식, 두 구성의 Clippy, 기본 346개와 기본 기능 제외 198개, 웹 Codex 게이트웨이 각각 6개, 쓰기 트랜잭션 41개와 작성 경로 11개 확인 |
| 앱·업무 데이터 | `python3 scripts/test-business.py` | PASS · 기능 14개와 장애 복구 6개 검사 그룹. 생성한 프로젝트의 전체 검사, 125개 설치의 목록·페이지 이동, 담당자 승인과 동시 요청 포함 |
| 인증·권한 | `python3 scripts/test-inspection.py`와 `python3 scripts/test-business.py --permissions` | PASS · 세션 회수·재인증, 설치·계정·저장소 등 28개와 프레임 출처·사용자·릴리스 19개 |
| 로그인 연동 | `python3 scripts/test-site-brand.py`에 격리 빌드 `--binary`·`--web`을 지정해 `--business`, `--business --existing`, `--existing` 조합 실행 | PASS · 실제 Keycloak과 Nginx, 웹 세 출처, 인증 동의와 PKCE, 갱신과 세션 간 분리, 사용자·서비스 구분, 업무 MCP·REST와 파일 전송, 서명된 로그아웃 통지 |
| 스키마 | 일회용 PostgreSQL 18.3에서 마이그레이션 52까지 적용 후 정상·회수 연결을 넣고 53 추가 | PASS · 종전 모든 열 일치, 기존 연결의 인증 시각은 미확인으로 유지하고 새 연결의 시각만 저장 |
| 사용자 포털·관리·개발 화면 | `bash scripts/check-static.sh web`과 `MIY_MEASURE_TAB_COST=1 pnpm exec playwright test --config scripts/runtime-regression/ui.config.ts tests/panels.spec.ts --grep "idle cost" --fully-parallel --workers=3` | PASS · 타입과 빌드 확인, 일반 검사 399개와 별도 실행한 유휴 탭 3개. 새 승격 신청의 근거 변경과 이전판 복귀 안내 포함 |
| 웹 Codex | 별도 작업본에서 `pnpm --filter @miy/codex-console build`, `node ops/codex-console/check-browser.mjs --fixtures-only`, `MIY_HOSTED_CONTAINER_TEST=1 python3 -B -m unittest discover -s ops/codex-console` | PASS · 브라우저 18개 검사 그룹, 운영 도구 89개. 별도 Playwright 시나리오에서 빌드한 포털의 **업무공간 → AI로 앱 만들기**로 새 탭을 열어 모의 SSO 복귀와 새로고침 확인 |
| 개발 DB·서버 빌드 | `python3 scripts/check-development-database.py`, `python3 scripts/check-server-builds.py`, `python3 scripts/check-database-network.py` | PASS · 개발 DB 21개, 빌드 API 16개, DB 네트워크 3개. 빌드 API 검사 자체에서는 Docker 이미지를 빌드하지 않는다. |
| DB 중단 복구·파일 격리 | 별도 작업본에서 `cargo test --locked --offline -p miy integration::real_database_isolation_migrations_and_crash_recovery -- --ignored --exact`와 `cargo test --locked --offline -p miy local_preview_storage_round_trip -- --ignored` | PASS · 빈 PostgreSQL과 전용 작업자에서 DB 생성·마이그레이션 직후 중단 복구, 이력 검증, 롤백과 양방향 격리 17개. 로컬 파일은 전용 역할로 기본·CLI 빌드에서 각각 확인 |
| 보관·저장 공간 | `python3 ops/miy-works/test_database_archive.py -v`와 `cargo test --locked --offline -p miy the_real_docker_root_is_measured_and_a_full_floor_refuses -- --ignored` | PASS · 보관·복구·한 앱 삭제 후 이웃 앱 유지 세 사례와 실제 저장 장치 측정·여유 공간 하한 거절 |
| 앱 SDK·CLI 안내 | `cargo test --locked --offline --manifest-path templates/rust-react/sdk/rust/Cargo.toml`, `python3 scripts/test-sdk-acl.py`, `node scripts/check-cli-guidance.mjs`, `hosted_previous_sdk_build` | PASS · SDK 21개와 PostgreSQL ACL, 안내 12건, 번들 0.19.0에서 0.20.0으로 갱신, 게시 CLI 0.25.0·0.30.0 조합 |
| 검사 스크립트·프록시 | `scripts/check-static.sh scripts`에서 호스트 전용 예외를 분리하고 `scripts/check-server-config.py`의 호환되는 항목을 따로 실행 | PASS · 실행 범위에서 API 명세·번역·설치 도구·Nginx·Caddy 출처와 HTTPS 검사. 생략한 항목은 아래에 기재 |
| 컨테이너 런타임 | `MIY_RUNTIME_MAX_FILE=1 python3 scripts/runtime-regression/run.py` | PASS · 최초와 최종 각각 168개. 이전 운영판 재실행, 데이터 보존, 2 GiB 파일 256조각 업로드와 무결성 확인·삭제. 두 번 모두 기존 컨테이너 23개의 ID·이미지·시작 시각·실행 상태 유지, 정리 오류 0건 |

## 코딩 에이전트에서 실제로 한 일

네트워크를 루프백으로 한정한 별도 프로세스에서 `MIY_TEST_QUICK=1 python3 scripts/test-business.py --harnesses`를 실행했다. 같은 프로젝트의 생성·전체 검사는 위의 일반 업무 데이터 검사에서 수행했다. 사용자와 작업 중이던 Claude Code 세션에 메시지를 주입하지 않았다.

| 클라이언트 | 도구를 호출한 경로 | 결과 |
| --- | --- | --- |
| Codex 0.177.4 | 실제 `app-server`의 MCP 도구 호출. 모델 대화는 생성하지 않음 | PASS · 개발 도구 12개와 업무 도구 10개 확인, 두 프로필로 작업 |
| Claude Code 2.1.358 | 별도 홈에서 실제 클라이언트 실행, 로컬 모의 모델의 지시 사용 | PASS · 프로젝트 도구와 업무 도구를 분리해 호출 |
| Gemini CLI 0.74.1 | 별도 홈에서 실제 클라이언트 실행, 로컬 모의 모델의 지시 사용 | PASS · 대상 MCP만 연결하고 두 프로필로 호출 |

세 클라이언트 모두 개발 도구로 `get_cli_help`와 `search_business_catalog`를 실행했다. 업무용 도구에서는 `get_record` → `prepare_change` → `commit_change` → `get_operation_status` 순서로 서로 다른 시험 기록을 변경하고 결과를 확인했다. 생성된 실행 명령 8종은 MIY 측 연결을 추가 확인했다. 이 수치는 실제로 실행한 클라이언트 수와 구분한다.

## 반영 전 확인 사항

- 실제 설치는 변경 전 백업·복원 확인을 거쳐야 한다. 스키마 53, 코어와 작업자, 웹 Codex 게이트웨이·정적 웹, IdP 매퍼를 함께 확인한다. 기존 연결에 임의의 로그인 시각을 채우지 않는다.
- 변경 전 연결과 신청에는 새로운 승인 근거가 필요할 수 있다. 담당자는 [업무 데이터 안내](../BUSINESS-DATA.md)와 [웹 Codex 안내](../CODEX-CONSOLE.md)를 따르고, 이전 운영판으로 복귀할 때는 [운영 복귀 절차](../RUNNING.md#운영을-이전-릴리스로-되돌리기)를 확인한다.
- 같은 세션의 재로그인과 로그아웃이 같은 초에 일어났거나 인증 시각이 미래라면 접근을 거부할 수 있다. 호스트와 IdP의 시간을 확인하고 새로 로그인한다. 비활성화 중 대기한 이벤트는 유효한 구독에만 다시 전송한다.

## 실행하지 않은 범위

| 상태 | 범위 | 이유 |
| --- | --- | --- |
| NOT_RUN | 공개 서버의 스키마·서비스·업무 앱 교체, 사용자 권한 변경, Git 푸시와 릴리스 게시 | 이번 요청은 작업 완료 후 검토와 개선이다. 기존 작업자의 미커밋 변경은 함께 커밋하지 않았다. |
| NOT_RUN | `scripts/check.sh`, `scripts/check-architecture.mjs` 전체 실행, 기본 Compose 설정 및 기존 검증 스택을 가리키는 가져오기 거절 사례 두 건 | 현재 호스트에서 이전 스택용 도구를 실행하지 않는 규칙을 따랐다. DB 중단 복구와 브라우저·인증·프록시 검사는 독립적으로 실행했다. |
| NOT_RUN | 실제 사이트 계정의 업무 데이터 이전과 새 계약 승인, 개인 계정의 운영 승격, 라이브 웹 Codex 로그인 | 합성 데이터와 임시 계정으로 검사했다. 실제 사이트에서의 동작은 반영 후 다시 확인해야 한다. |
| NOT_RUN | 유료 외부 모델의 자율 판단, 그 밖의 하네스 실제 실행, Mac·Windows 설치 | 이번 검증은 Linux의 실제 클라이언트 세 종류와 재현 가능한 도구 호출을 대상으로 했다. |
