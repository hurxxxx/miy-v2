# 포털 개인화 격리 검증 · 2026-12-05

개발 작업본에서 코어·웹과 공식 PMS 0.1.3을 검증했다. 운영 반영과 직원 대상 사용성 측정은 별도 단계다.

| 결과 | 검사 | 확인한 동작 |
| --- | --- | --- |
| PASS | 격리 PostgreSQL 0045 → 0046, 실제 코어의 로그인 세션과 HTTP API | 기존 순서를 환경별로 이관했다. dev 바로가기를 전부 지워도 prod는 유지됐다. 오래된 수정 요청은 409를 받았다. |
| PASS | 같은 코어에서 소유자와 다른 직원 계정으로 앱 설정·포털·프레임 요청 | 일반 개발자가 본인 앱의 dev 공개 범위와 아이콘을 변경했다. 다른 계정과 다른 출처의 수정은 거부됐다. 개인용으로 전환하면 기존 바로가기·최근 앱·프레임 요청에 권한이 적용됐다. 별도 사용 권한을 가진 직원은 계속 접근했다. |
| PASS | 인수 기록·설치 활성화에 사용하는 SQL을 격리 DB 트랜잭션에서 실행 | dev에서 인수한 아이콘을 승격하고, 그 후 재인수와 복구를 거쳐도 prod 아이콘이 유지됐다. 다음 명시적 승격에서 새 아이콘을 반영했다. |
| PASS | `cargo fmt --all --check`, `cargo clippy --workspace --all-targets --locked -- -D warnings`, `cargo test --workspace --locked` | 코어·CLI 계약, 최근 문서 페이지와 PMS 업무의 정렬·경로·개수 제한, 앱 프레임의 세션 경계를 검사했다. |
| PASS | `cargo clippy -p miy --all-targets --locked --no-default-features -- -D warnings`, `cargo test -p miy --locked --no-default-features` | 서버 없는 개인용 CLI 빌드와 테스트 153개가 통과했다. |
| PASS | `scripts/check-static.sh web`의 Playwright 제품·공통 UI·CLI·출처 경계 검사, 격리 네트워크의 `tests/http-ip.spec.ts` | 공통 UI 78개, 제품 UI 145개, CLI 화면 17개, 출처 경계 25개, HTTP IP 1개가 통과했다. 상주 프레임의 비용을 재는 선택 검사 3개는 기본 실행에서 제외됐다. 50개 앱 중 하나를 찾아 고정하고 새로고침 후 다시 열었다. |
| PASS | 홈에서 바로가기 해제 기능 추가 후 포털·패널·셸·출처 경계 Playwright 재실행, PNPM 타입 검사 | 포털 관련 39개와 출처 경계 25개가 통과했다. 명령 팔레트에서 고정한 앱을 홈에서 해제하면 사이드바에서도 사라졌다. |
| PASS | PMS의 `cargo test -- --include-ignored`와 웹의 Vitest | 격리 PostgreSQL을 사용한 서버 테스트 72개와 화면 테스트 557개가 통과했다. 열람자별 기록, 접근 회수, 스페이스·업무 링크를 확인했다. |
| PASS | 격리 PMS 사본에서 `.miy-tools/miy app check`, MCP `get_contract`·`search_api` | 공식 SDK 번들, 마이그레이션, 앱 API 계약과 배포용 웹 빌드를 검사했다. |
| PASS | `miy app source-pin`, `python3 scripts/test-official-apps.py`, `python3 scripts/official-apps.py plan --app pms` | 공식 카탈로그가 PMS 0.1.3, 소스 `4fcb6ffa40c8ebba66bd3ac42a79a9406dd6bcd8`, 아카이브 SHA-256 `daef9d66d03e478a65b3bb48c97659f4f18ab3bd4caa4982ad2c67ccc74221aa`를 선택했다. |
| PASS | `python3 scripts/check-write-decisions.py`, `node scripts/api-types.mjs --check`, `python3 scripts/check-api-compat.py`, `node scripts/check-i18n.mjs`, Codex 콘솔 `python3 -m unittest test_console` | 서버 쓰기 권한 검사, 생성 타입, API 호환성, 한·영 번역 키와 개발 콘솔 회귀를 확인했다. |
| NOT_RUN | 직원이 처음 보는 앱 탐색 → 고정 → 다음 로그인 후 실행 | 50개 앱 자동 시나리오와 별도로 실제 직원의 성공률과 소요 시간은 비공개 사용자 테스트에서 측정한다. |
| NOT_RUN | miy.works 서비스 배포와 컨테이너를 교체하는 실제 PMS 승격 | 이번 작업은 개발 소스와 격리 환경에서 진행했다. 공식 소스 게시, 코어·웹 반영과 설치별 PMS 갱신이 남았다. |

초기 실행에서는 빈 고정 목록을 전체 앱으로 가정하던 브라우저 테스트, PMS 방문 기록 함수가 없는 테스트 대역, 개인 CLI 설정을 읽는 코어 테스트가 실패했다. 새 UI 경로와 대역을 반영하고 빈 CLI 설정 디렉터리로 재검사했다. PMS 작업본의 기존 프로젝트 CLI로 수행한 앱 검사는 번들 버전 불일치로 실패했다. 격리 사본에서 `miy app setup`으로 해당 CLI와 안내 파일을 맞춘 뒤 앱 검사를 통과했다.

HTTP IP 검사의 기본 포트를 호스트 서비스가 사용 중이어서 첫 실행은 테스트 서버를 시작하지 못했다. 독립 네트워크에서 재실행했을 때 기존 HTTP 테스트의 개발 작업 목록 응답 대역이 빠져 두 오류 문구가 함께 나타났다. 실제 API의 빈 목록 응답을 대역에 추가한 뒤 같은 네트워크에서 검사를 통과했다.
