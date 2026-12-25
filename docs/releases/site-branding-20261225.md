# 설치별 브랜딩 반영 및 검증 기록

2026-12-25 UTC · 소스 `9cd4eff6ff99125b9a7f451f933edc6e7f333f3a` · 대상과 복구 경로는 [서버 운영 안내](../SERVER-OPERATIONS.md#miyworks-호스트-2026-11-16)를 따른다.

## 반영한 범위

업무·개발 포털, 관리 콘솔, 웹 Codex와 로그인 테마를 연결했다. 저장소 밖에서 관리하는 입력으로 공개 파일 하나를 생성했다. 기존 기본 이름과 디자인을 유지한다. 최초 연결에서는 웹 정적 파일과 프록시 설정을 갱신하고 로그인 서버에 읽기 전용 테마를 연결했다. 다음 이름·로고·색상 변경은 [브랜딩 절차](../../branding/AGENTS.md)를 따른다.

Core·worker와 웹 Codex 게이트웨이 바이너리, 게시 CLI, schema 47, 업무 앱 릴리스, 계정·권한을 바꾸지 않았다. 웹 빌드를 한 번 만들어 여러 설치에서 쓸 수 있다.

## 새 실행의 근거

| 명령·절차 | 결과 |
| --- | --- |
| `origin/main`으로 fast-forward 후 소스 정합성 확인, 변경 전 무중단 백업과 기존 배포 파일 비교 | PASS. DB 덤프 50개. Core 자동 복원 확인과 별도로 로그인 DB 사본을 네트워크 없는 임시 PostgreSQL에 복원해 기존 테마 상태를 확인했다. |
| `pnpm install --offline --frozen-lockfile`, `pnpm typecheck`, 플랫폼·웹 Codex 각각 별도 출력 디렉터리로 `vite build` | PASS. 교체 후 매니페스트 기준 플랫폼 117개, 웹 Codex 364개 경로의 해시를 대조했다. |
| `python3 scripts/test-site-brand-config.py`, `node --test packages/site-brand/tests/*.test.mjs`, `node ops/codex-console/check-browser.mjs` | PASS. Python 9개, Node 3개, 웹 Codex 브라우저 검사 결과 16개. |
| 설치 전용 Compose 래퍼로 로그인 서버만 갱신, `python3 scripts/configure-identity.py --site-brand-only`, `nginx -t` 후 reload | PASS. 로그인 서버 준비까지 약 13초. 테마 선택을 다시 실행해도 상태가 유지됐다. |
| 네 출처의 HTML·브랜딩 응답, 실제 로그인 화면과 브라우저 SSO | 첫 시도 FAIL. 검사가 웹 Codex의 홈 조회에 GET을 사용해 405를 받았다. 정식 POST로 수정한 뒤 PASS. 네 화면 모두 로그인 전 401, 로그인 뒤 200. 탭 제목·아이콘과 로그인 테마를 확인했다. |
| 브라우저 로그아웃 | 첫 관찰에서 포털 로그아웃만 확인한 시점에 나머지 3개가 200이었다. 별도 재검사에서 IdP 확인까지 마치자 포털·개발·관리 401, 웹 Codex 200이었다. 61초 뒤에도 같았으며 IdP에 다시 들어가면 로그인이 필요했다. 웹 Codex 자체 로그아웃 후 네 화면 모두 401이었다. |
| Playwright로 배포 빌드를 루프백에서 열고 가입·개인 설정·전환·권한·승격·경계·브랜딩 화면 검사 | PASS 103개, 건너뜀·재시도 통과 0개. API 응답을 대역으로 제공했다. 실제 계정이나 배포를 변경하지 않았다. |
| `cargo test --workspace --offline --locked`와 같은 명령에 `--no-default-features` 추가 | PASS. 기본 설정 Core/CLI 332개 통과·11개 제외, 웹 Codex 5개 통과. 서버 기능 제외 설정 CLI 194개 통과·2개 제외, 웹 Codex 5개 통과. 중복 범위를 합산하지 않는다. |

이번 작업에서 별도 전체 설치 스택 재구성과 업무 앱 배포, OS별 신규 CLI 설치는 NOT_RUN이다. 기존 설치를 반영하는 작업이며 해당 바이너리와 앱을 바꾸지 않았다. 브랜딩의 신규·기존 설치 시나리오 이력은 [이전 검증](site-branding-20261222.md)에 보존한다. 웹 Codex의 독립 로그인과 후속 제안은 [인증 및 에이전트 검토](../reviews/AGENT-OPERATIONS-2026-12-25.md)에 구분했다.

## 복구 시 유의점

변경 전 웹·프록시·설정과 변경 후 외부 브랜딩 폴더를 별도 보관했다. 복구 전 파일 해시를 확인한다. 기존 프록시·웹 진입 파일과 설정을 한 세트로 복원하고, 로그인 서버의 이전 테마 선택을 먼저 복원한 뒤 테마 마운트를 해제한다. 프록시 설정 검사와 각 화면의 신규 로그인·로그아웃을 다시 검사한다. 이 웹 갱신을 되돌리기 위해 업무 데이터베이스를 덮어쓸 이유는 없다.
