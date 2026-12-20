# 웹 Codex의 MIY 로그인 확인과 배포 결과

서울에서 2026-12-20 09시 40분 KST에 웹 Codex의 브라우저 게이트웨이와 화면 `65bcf18`을 반영했다. [이용 방법](../CODEX-CONSOLE.md#포털에서-콘솔-열기)과 [현재 배포 경로](../SERVER-OPERATIONS.md#miyworks-호스트-2026-11-16)를 참고한다.

## 증상과 조치

- 포털에 로그인한 관리자도 Codex를 열 때 로그인 링크가 보였다. 기존 화면은 콘솔의 첫 응답을 기다리는 동안 로그인 카드를 그렸다. 콘솔 세션이 없으면 사용자가 버튼을 누른 뒤에야 MIY 로그인을 조회했다. 실제로 버튼을 누르면 비밀번호 입력 없이 콘솔이 열렸다.
- [화면](../../web/codex-console/src/App.jsx)은 첫 조회가 끝날 때까지 상태 안내를 표시한다. 첫 조회가 401인 최상위 탭에서만 [게이트웨이](../../crates/codex-console/src/main.rs)에 `prompt=none` 확인을 요청한다. 복귀 표시가 있으면 결과에 관계없이 추가 자동 확인을 멈춘다. 화면에서 복귀 표시를 지우고 콘솔 세션과 접근 권한을 서버에서 확인한다.
- [OpenID Connect 인증 요청](https://openid.net/specs/openid-connect-core-1_0.html#AuthRequest)과 [오류 응답](https://openid.net/specs/openid-connect-core-1_0.html#AuthError)을 따랐다. 자동 확인은 요청마다 브라우저 쿠키를 구분해 동시 탭과 수동 로그인 상태를 보존한다. 5분 안에 같은 브라우저에서 돌아온 일회용 상태만 소비한다. 로그인 서버의 본인 확인과 콘솔 허용 목록, 기존 PKCE 처리, 8시간짜리 호스트 전용 세션과 사용자별 데이터 접근 검사를 유지했다.
- 직접 로그아웃하면 같은 브라우저에서 8시간 동안 자동 진입을 보류한다. 이 표시는 콘솔 로그인을 허용하지 않는다. 수동 로그인에 성공하면 보류를 해제한다. 사용 중 권한을 잃거나 세션이 만료되면 다른 페이지로 자동 전환하지 않는다.

## 실제 브라우저 확인

| 조건 | 관찰 결과 |
| --- | --- |
| 반영 전 | 재현. 콘솔 최초 조회 401 후 로그인 버튼이 표시됐다. 직접 눌러야 로그인 서버를 거쳐 200이 됐다. 비밀번호 입력 화면은 나타나지 않았다. |
| 반영 후 포털에 로그인한 사용자 | PASS. **업무공간 → AI로 앱 만들기**에서 새 탭을 열었다. 콘솔 세션 확인 401, 기존 로그인 자동 확인 한 번, 정상 응답 200 순서였다. 로그인 버튼과 비밀번호 입력 화면은 각각 0회였다. |
| 유효한 콘솔 세션 | PASS. 새로고침하면 홈 조회 200으로 열렸다. 로그인 서버 재방문 없이 `MIY Codex` 탭을 유지했다. |
| 로그인하지 않은 브라우저 | PASS. 두 탭을 동시에 열었다. 각각 한 번만 자동 확인한 뒤 로그인 버튼을 표시했다. 시도 중 로그인 양식을 자동으로 열거나 콘솔 세션을 만들지 않았다. 직접 누르면 전용 로그인 양식이 열렸다. |
| 명시적 로그아웃 | PASS. 포털 세션은 유효했고 콘솔은 새로고침해도 로그인 상태로 돌아가지 않았다. 수동 재진입으로 로그인 보류가 해제됐다. 시험용 브라우저 세션을 종료했다. |
| 배포 전후 | PASS. 기존 브라우저 세션을 유지했다. 진행 중인 대화와 미리보기는 없었다. `miy-codex-web`만 재시작하고 실행기 프로세스와 포털을 유지했다. |

로그인 검사는 이 설치에서 허용된 관리자 계정으로 진행했다. 시험 브라우저에서 작업 재개 등 쓰기 동작을 막고 인증과 홈 조회는 실제 서버를 사용했다. 제한 계정, 권한 회수와 일회용 상태는 격리 검사에서 확인했다.

## 실행 기록

| 명령 또는 절차 | 결과 |
| --- | --- |
| `cargo fmt --check -p miy-codex-console`, `cargo clippy --offline --locked -p miy-codex-console --all-targets -- -D warnings` | PASS |
| `cargo test --locked --offline -p miy-codex-console` | FAIL 후 PASS. 검사용 임시 경로가 길어 기존 프리뷰 Unix 소켓 생성에 실패했다. 기본 임시 경로로 다시 실행해 [로그인 검사](../../crates/codex-console/src/tests/sso.rs) 포함 5건이 통과했다. |
| `cargo build --release --locked --offline -p miy-codex-console`, `cargo test --release --locked --offline -p miy-codex-console` | PASS. 릴리스 빌드와 5건의 테스트 통과. |
| `python3 -B -m unittest discover -s ops/codex-console` | PASS. 기본 실행 84건 통과, 컨테이너 시험 1건 제외. `MIY_HOSTED_CONTAINER_TEST=1`로 다시 실행해 85건 전부 통과했다. |
| `python3 -IB ops/codex-console/check-release-isolation.py --gateway "$GATEWAY" --service /opt/miy-codex/service` | PASS. 후보와 배포한 바이너리 모두 격리된 두 계정으로 확인했다. 자기 작업공간과 미리보기는 200, 다른 사용자의 두 요청은 404였다. |
| `pnpm install --offline --frozen-lockfile`, `pnpm --filter @miy/codex-console build` | PASS. 같은 커밋에서 별도 출력 디렉터리로 빌드한 364개 파일과 모두 일치했다. |
| `node ops/codex-console/check-browser.mjs --fixtures-only`, `node ops/codex-console/check-browser.mjs` | PASS. [자동 로그인 화면 검사](../../ops/codex-console/check-sso.mjs)를 포함해 모의 동작 16건과 실제 로그인 진입 1건이 통과했다. 공개 검사에 해당 설치의 콘솔·로그인 서버 주소를 지정했다. |
| HTTPS와 복구 검사 | PASS. 기존 정적 파일 419개와 새 파일 4개를 확인했다. 공개 진입 문서와 363개 자산, 프리뷰 문서의 정책과 비로그인 접근 제한을 검사했다. 사본에서 화면 적용·복구와 브라우저 DB 스냅샷 무결성을 확인했다. |
| `python3 scripts/check-doc-links.py`, `git diff --cached --check` | PASS |

NOT_RUN. 실제 비허용 계정의 로그인, 유료 대화, 운영 앱 배포와 전체 플랫폼 재빌드는 진행하지 않았다. 브라우저 접근 절차만 변경했다. 실행기, 위임, 앱 데이터, 허용 목록, 포털과 개발 도구 버전은 유지했다.

## 복구 위치

호스트 전용 근거는 `/srv/miy-prod/evidence/portal-console-sso-65bcf18-20261220T003915Z`의 `RECOVERY.md`와 해시 목록이다. 기존 실행 파일과 브라우저 DB 스냅샷은 root 전용 백업에 따로 보관했다. 복구 시 새 화면에서 진입을 멈추도록 먼저 정적 화면을 복원한 뒤 이전 게이트웨이를 적용한다. 기존 로그인과 신규 작업을 보존하기 위해 현재 DB를 계속 사용한다.
