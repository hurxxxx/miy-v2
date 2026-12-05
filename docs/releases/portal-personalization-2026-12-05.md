# 포털 개인화 검증과 miy.works 배포 · 2026-12-05

개발 작업본에서 코어·웹과 공식 PMS 0.1.3을 검증했다. 아래 표는 배포 전 검사 결과다. 운영 반영 결과는 뒤에 기록했다.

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

## miy.works 운영 반영

2026-12-05 15:18 KST에 실제 브라우저 검증을 마쳤다. 포털 개인화와 사이트별 브랜딩을 통합한 소스는 `fca8f41`이다. 병합 전 빌드한 후보 `e0fd37d`와 이 커밋의 소스 트리가 일치한다. 사이트 프로필은 기존 도메인·인증 설정과 대조했고 공개 표시 이름은 기본값을 사용한다. [사이트 프로필 PR #5](https://github.com/hurxxxx/miy-v2/pull/5)

| 결과 | 대상 | 확인한 내용 |
| --- | --- | --- |
| PASS | 코어·워커·포털 | schema 45에서 46으로 이관했다. 업무·개발·관리 포털에서 상태, 첫 화면 및 연결된 정적 파일의 해시를 확인했다. 배포 바이너리 SHA-256은 `8b0fadd483d1486c70d0ac755dc76624cc22ab9c196b2814642bfc8d6d231c5e`다. |
| PASS | PMS 0.1.3 | 공식 소스 해시로 서버 빌드 후 dev 화면·실행 상태·최근 앱을 확인하고 인수를 기록했다. 릴리스 `51c4f64c-2d9e-4ed9-a1a8-4d0ce080380a`를 prod로 승격했다. 양쪽 설치 ID가 유지됐고 새 앱 마이그레이션은 6이다. 각 환경에서 기존 업무 테이블 29개의 내용이 변경 전 복원본과 일치했다. |
| PASS | 실제 로그인 | 콘솔 소유자 설정 화면, dev의 공용 테트리스 검색·고정·새로고침과 고정 해제, dev·prod의 PMS 프레임과 최근 앱 기록을 확인했다. 콘솔에서 포털 전용 최근 작업 API를 요청하면 403을 반환했다. |
| PASS | 웹 Codex | 운영 사이트 프로필로 갱신했다. 웹 전용 CLI 0.27.0, SDK 0.17.2다. HTTPS 첫 화면 200, 비로그인 API 401, 비로그인 프리뷰 403을 확인했다. OIDC 전용 로그인과 소유자별 작업공간·프리뷰 경계 검사도 통과했다. |

변경 전 백업은 `/srv/miy-backups/online/20261205T060406Z`다. 코어와 두 PMS DB를 별도 PostgreSQL에 복원해 마이그레이션과 카탈로그 등록을 리허설했다. 이전 코어·웹, 변경 직전 바로가기 값, Codex 롤백 묶음, 실제 설치·릴리스 ID와 검증 해시는 `/srv/miy-prod/evidence/portal-personalization.35rn81my`에 보관했다. 이전 코어는 전역 바로가기 열을 사용하므로 전체 복구 시 schema 45와 이전 바이너리·웹을 함께 사용한다.

초기 GitHub 격리 회귀 검사는 등록만 된 앱도 직원의 카테고리에서 보여야 한다는 기존 단언에서 실패했다. `c3f2ec8`에서 콘솔의 저장 순서와 포털의 접근 가능한 설치 목록을 각각 검증하도록 수정했다. [후속 격리 회귀 실행](https://github.com/hurxxxx/miy-v2/actions/runs/47488074611)

## 배포 후 검토 수정 · 2026-12-05 (miy.works 미반영)

배포된 `fca8f41`을 검토해 다음을 고쳤다. 개발 작업본에서만 검증했고 miy.works에는 반영하지 않았다.

- 이전에는 바로가기를 편집하면 잠시 사용할 수 없던 앱의 바로가기가 저장 목록에서 지워졌다. 이제는 보이는 항목만 다시 쓴다.
- 이전에는 저장 목록이 없는 사용자의 홈과 사이드바가 비었다. 0047에서 사용자·환경별 저장 여부를 기록하고, 저장 목록이 없으면 기본 바로가기를 보여 준다. 기본 바로가기는 사용할 수 있는 기본 설치 공식 앱이며 dev에서는 본인 소유 앱도 포함한다. 바로가기 편집의 ‘기본 바로가기로’로 기본값에 돌아간다.
- 바로가기에 없는 앱을 열면 사이드바에 현재 앱을 점선으로 표시하고 머리글 별로 추가한다.
- 홈은 아이콘 타일 바로가기, 이어서 작업과 최근 앱 순서로 정리했다. 이어서 작업과 같은 방문 기록인 문서 카드는 생략한다.
- 앱 설정 화면은 테스트 대상을 설명이 있는 선택지로, 아이콘을 미리보기와 아이콘 목록으로 바꿨다. 미리보기 색상은 포털과 같은 앱 ID 기준으로 맞췄다. 전체 앱 메뉴에서 앱 이름이 잘리지 않게 하고, 공급 구분(기본 제공·공식·조직 제작)은 이름 아래 한 줄로 표시한다.

| 결과 | 검사 | 확인한 동작 |
| --- | --- | --- |
| FAIL → PASS | `cargo fmt --all --check` | 처음에는 회귀 테스트 파일의 줄바꿈 형식이 맞지 않아 실패했다. `cargo fmt -p miy`로 정리한 뒤 통과했다. |
| PASS | `scripts/check-static.sh rust`(빈 `MIY_CONFIG_DIR`) | 형식 검사, 기본·서버 없는 빌드의 clippy와 워크스페이스 테스트를 통과했다. 코어 테스트 274개(PostgreSQL이 필요한 9개는 제외)와 서버 없는 CLI 테스트 154개(1개 제외)가 통과했다. |
| PASS | `MIY_WRITE_API_SCHEMA=1 cargo test -p miy --locked api_contract`, `node scripts/api-types.mjs --check`, `python3 scripts/check-api-compat.py`, `python3 scripts/check-write-decisions.py` | 최근 작업 응답의 `coveredHomeCards`와 바로가기 복원 요청을 계약과 생성 타입에 반영했고 0.21.1 호환성을 유지했다. |
| PASS | `pnpm typecheck`, `node scripts/check-i18n.mjs`, `node scripts/check-hardcoded-colors.mjs` | 타입, 한·영 번역 키와 색상 토큰을 확인했다. |
| PASS | `pnpm exec playwright test --config scripts/runtime-regression/ui.config.ts` | 제품 UI 149개가 통과했다. 기존 바로가기 테스트에 현재 앱 표시와 머리글 고정, 문서 카드 생략, 기본 바로가기 복원 테스트 3개를 추가했다. |
| FAIL → PASS | `scripts/check-static.sh web`의 출처 경계 검사 | 첫 실행에서 2개가 실패했다. 홈의 앱 추가 버튼 이름이 바뀌었고, 전체 앱 메뉴에서 공급 구분 표시를 뺀 것이 원인이었다. 공급 구분은 제품 규칙이므로 한 줄 표시로 되살렸고, 테스트에는 새 버튼 이름을 반영했다. 재실행 결과는 아래 시작 화면 절에 있다. |
| PASS | 일회용 `postgres:18.3`에 migration 0001~0047 적용 후 기본·저장 목록 조회와 0047 채움을 실행 | 기본 설치 공식 앱만 기본값이 됐다(dev는 본인 앱 포함). 저장 순서가 유지됐고, 제거 상태의 앱은 숨겨졌다. 다른 앱을 해제한 뒤에도 그 앱은 남아 있다가 복구 후 다시 나타났다. 0047은 행이 있는 목록만 저장 목록으로 표시했다. |
| NOT_RUN | `browser_boundary_regression`(실제 코어·PostgreSQL) | 로컬에서는 실행하지 않았다. 숨은 바로가기 보존과 기본값 복원 단언을 추가했고, push 후 GitHub 격리 회귀 검사에서 확인한다. |
| PASS | GitHub `Isolated runtime regression` [47494866618](https://github.com/hurxxxx/miy-v2/actions/runs/47494866618) | `3a263a5`에서 관찰 165개, 실패와 개수 불일치는 0건이었다. 숨은 바로가기 보존과 기본값 복원을 포함한 출처 경계 검사 19개가 통과했다. |
| NOT_RUN | miy.works 반영과 실제 직원 비교 | 반영은 요청 시 진행한다. 0047은 행 추가와 표 생성만 하며 기존 바로가기를 바꾸지 않는다. |

0046 이관은 당시 사용할 수 없던 앱과 비활성 계정의 바로가기를 옮기지 않았다. 0047은 이 값을 되살리지 않는다. 변경 직전 값은 위 증거 경로에 있다. 이어서 작업을 제공하는 앱(`docs`·`pms`)은 아직 코어에 고정되어 있다.

## 포털 시작 화면 개편 · 2026-12-05 (miy.works 미반영)

업무공간 선택 화면은 이름만 있는 같은 크기의 카드 네 개였다. 화면 위쪽 일부만 차지했고, 각 공간의 용도와 이동할 주소, 주소가 나뉜 이유를 설명하지 않았다. 가장 많이 쓰는 내 업무 앱과 관리 카드의 비중이 같았고, AI로 앱을 만들어 업무에 쓰는 플랫폼의 핵심 흐름도 드러나지 않았다. 이를 인사말이 있는 시작 화면으로 바꿨다. 내 업무 앱 카드에서는 최근 사용한 앱이나 바로가기를 바로 연다. AI 앱 만들기는 3단계 흐름이 있는 강조 카드로 보여 주고, 다른 공간 카드에는 용도와 주소를 표시한다. 권한 판정과 이동 대상은 그대로다. 설계는 [포털 시작 화면](../COMMON-FEATURES-PLAN.md#포털-시작-화면-2026-12-05)에 정리했다.

| 결과 | 검사 | 확인한 동작 |
| --- | --- | --- |
| PASS | `pnpm typecheck`, `node scripts/check-i18n.mjs`, `node scripts/check-hardcoded-colors.mjs`, `python3 scripts/check-doc-links.py` | 새 문구의 한·영 키, 색상 토큰과 문서 링크를 확인했다. |
| PASS | `scripts/check-static.sh web` 중 공통 UI, 제품 UI, CLI 화면, 출처 경계 검사 | 공통 UI 78개(선택 검사 3개 제외), 제품 UI 149개, CLI 화면 17개, 출처 경계 26개가 통과했다. 출처 경계에는 권한별 시작 화면 카드·주소와 최근 사용 앱 또는 바로가기에서 앱을 바로 여는 검사가 있다. 위의 바로가기 수정도 같은 작업본에서 함께 검사했다. |
| NOT_RUN | `scripts/check-static.sh web`의 HTTP IP 검사(`http-ui.config.ts`) | 이 호스트에서는 웹 Codex 콘솔이 고정 포트 18149를 사용해 테스트 서버를 시작하지 못했다. push 후 GitHub `Web and scripts` 검사에서 확인한다. |
| PASS | GitHub `Web and scripts` [47494866623](https://github.com/hurxxxx/miy-v2/actions/runs/47494866623), `CLI foundation` [47494866625](https://github.com/hurxxxx/miy-v2/actions/runs/47494866625) | `3a263a5`에서 `check-static.sh scripts`와 `web` 전체가 통과했다. 여기에는 HTTP IP 검사 1개가 포함된다. CLI 기반 검사도 통과했다. |
| PASS | 데스크톱(1440px)·모바일(390px)·다크 모드 화면 확인 | 권한 조합별로 카드 배치, 강조 카드 대비와 모바일 한 열 배치를 확인했다. |
