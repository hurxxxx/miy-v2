# 설치별 브랜딩 검증 기록

2026-12-22 · 시작 소스 `938ddd9` 이후의 작업본 · 소스와 격리 검증까지. 원격 푸시와 현재 서버 반영은 하지 않았다.

## 목표와 확인한 범위

기존 웹은 공개 파일의 `name`만 일부 화면에 적용했다. 작업 전 현재 서버의 포털·개발 포털·관리 콘솔에서 `/site-brand.json`을 요청하면 SPA의 HTML이, 웹 Codex에서는 404가 돌아왔다. 로고·탭 아이콘·강조색·로그인 테마를 함께 바꾸는 공통 경로가 없었다.

[한 폴더의 입력](../SETUP.md#사이트-브랜딩)에서 검증된 공개 파일을 만들어 네 웹 화면과 Keycloak의 로그인 테마에 연결했다. 사용자 요청에 따라 브랜딩용 관리자 페이지, 설정 API, DB 테이블은 포함하지 않았다. 브라우저는 같은 출처의 파일을 로그인 쿠키 및 참조 주소 없이 읽는다. 브랜드가 없어도 기본 로그인 화면을 이용할 수 있다. CLI·MCP 명령과 공개 에이전트 설치 안내는 검토했고 변경하지 않았다.

## 최종 후보의 검사

| 실행한 명령이나 절차 | 결과 |
| --- | --- |
| `pnpm install --frozen-lockfile --offline`, `pnpm brand init --example`, `pnpm brand check`, `pnpm brand preview`, `pnpm brand build`, `pnpm brand check --built` | PASS. 새 작업본에서 실행했다. 오프라인 미리보기의 탭 네 개, 밝은·어두운 로고와 한국어·영어 전환을 확인했다. 외부 요청은 없었다. |
| `python3 scripts/test-site-brand-config.py`, `node --test packages/site-brand/tests/brand.test.mjs` | PASS. Python 7개와 JS 2개. 두 폴더의 독립성, 잘못된 입력과 외부 파일 거절, 이전 공개본 보존, PNG와 SVG 검사, 4,096색의 밝은·어두운 표본별 텍스트와 배경 명암비 4.5 이상을 확인했다. [WCAG의 명암비 기준](https://www.w3.org/WAI/WCAG22/Understanding/contrast-minimum.html)을 사용했으며 전체 화면 접근성 인증은 범위 밖이다. |
| `umask 077`에서 초기화 후 `runuser -u www-data -- test -r` | PASS. 생성한 공개 파일은 읽히고 원본 JSON·이미지·미리보기 HTML은 읽히지 않았다. 대상 폴더가 이미 존재하면 상위 경로의 통과 권한은 설치자가 확인한다. |
| 동일한 `vite build` 산출물과 서로 다른 `MIY_SITE_BRAND_DIR` 두 개로 `vite preview`를 실행한 Playwright 검사 | PASS. 한 곳은 가로 로고와 아이콘, 다른 곳은 기본 화면에서 한글 이름과 보라색 버튼으로 교체했다. 초안·별도 후보·검사 실패·탭 복귀·원복 시 다른 쪽은 그대로였다. 정적 빌드에 예제 이름·폴더 경로가 없었다. |
| `python3 scripts/test-site-brand.py` 및 `--existing` | PASS. 임시 PostgreSQL과 Keycloak, 실제 코어와 Nginx를 루프백에서 실행했다. 세 출처의 설치 안내, 한국어·영어 로그인과 실제 관리자 인증, 파일 교체·복원, 브랜딩 요청 장애 중 로그인 양식을 확인했다. [Keycloak 테마](https://www.keycloak.org/ui-customization/themes)를 적용하고 기존 realm은 `configure-identity.py --site-brand-only`를 두 번 실행해 멱등성을 확인했다. |
| `scripts/check-server-config.py` 중 호스트 허용 범위 | PASS. Nginx와 Caddy의 세 출처에서 두 번의 파일 제공과 원본 비공개를 확인했다. IP·도메인, TLS, 프레임, IdP 경계 회귀와 설치되지 않은 테마·기존 맞춤 테마에 쓰기가 없는지 확인했다. |
| `pnpm install --offline --frozen-lockfile --filter @miy/codex-console`, `pnpm --filter @miy/codex-console build`, `node ops/codex-console/check-browser.mjs --fixtures-only` | PASS. 단독 설치 및 전체 의존성 설치 양쪽에서 확인했다. 브랜딩을 지정한 빌드에도 고객 이름·경로가 들어가지 않았다. 로그인·SSO·승인, 탭 제목, 가로 로고와 아이콘을 확인했다. |
| `cargo test --locked -p miy-codex-console`, `MIY_HOSTED_CONTAINER_TEST=1 python3 -m unittest discover -s ops/codex-console` | PASS. 게이트웨이 5개와 웹 Codex 운영 도구 86개. 기본으로 빠지는 격리 컨테이너 검사도 실행했다. |
| `bash scripts/check-static.sh scripts`의 아래 허용 범위, `python3 scripts/check-doc-links.py`, `git diff --cached --check` | PASS. 테스트용 사본에서 프록시 검사를 분리했다. 추적된 Markdown 문서 275개에서 상대 링크 1,927개를 확인했다. |
| `bash scripts/check-static.sh web` | PASS. 최종 실행에서 타입 검사, 프로덕션 웹과 fixture 빌드, 공용 UI 80개·플랫폼 245개·CLI 안내 23개·출처 경계 35개·HTTP UI 1개가 통과했다. 총 384개다. 영어 설치 안내의 앞선 실패는 아래에 남겼다. |
| `MIY_MEASURE_TAB_COST=1 pnpm exec playwright test --config scripts/runtime-regression/ui.config.ts panels.spec.ts -g 'idle cost with' --workers=3 --fully-parallel` | PASS. 기본으로 생략하는 세 항목을 예제 브랜딩과 함께 별도 포트에서 병렬 실행했다. 앱 1·5·10개가 각각 5분 후에도 열려 있었다. 성능 비교 기준으로 사용하지 않았다. |
| 예제 ZIP을 새 폴더에 풀어 `pnpm brand check`, `preview`, `build`와 `cmp` 실행 | PASS. 검증한 공개 JSON과 오프라인 HTML을 바이트 단위로 재현했다. |

## 재검사 이력

- 구현 방향을 확정하기 전 관리자 저장 방식을 시험했다. 작업 중 모듈 미완성으로 `cargo check`, 버튼 속성으로 `pnpm typecheck`, 설치 안내 fixture로 브라우저 검사, 시드 작업 위치와 적용 대화상자 선택으로 통합 검사가 각각 FAIL이었다. 수정 후 해당 검사는 통과했다. 초기 전체 웹 검사도 공용 UI 한 건이 표시 시간 제한으로 FAIL이었다. 이 시안의 코어·DB·관리자 화면은 제거했으며 당시의 통과 결과를 현재 후보에 합산하지 않았다.
- 초기 격리 사본의 Git 하드링크 생성과 `pnpm install --lockfile-only --offline`은 각각 파일 권한과 오프라인 패키지 메타데이터 부재로 FAIL이었다. 하드링크 없이 다시 복제하고 기존의 정확한 React 버전과 워크스페이스 연결을 lockfile에 반영해 새 사본의 동결 설치로 검증했다.
- 파일 방식 초기 통합 검사는 로고 선택자와 크기 문제로 FAIL이었다. 밝은·어두운 로고 중 표시된 로고를 확인하도록 바꾸고 `viewBox`만 있는 SVG에 비율을 유지한 크기를 부여했다. 실제 화면에서 설치 헤더 180×32px, 로그인 카드 270×48px를 확인했다. 초기 미리보기의 한글 글꼴 누락은 설치된 Pretendard와 라이선스를 선택적으로 포함해 보완했다.
- 웹 Codex 단독 설치에서 공유 패키지의 React 모듈을 찾지 못해 빌드가 FAIL이었다. 호스트의 React와 ReactDOM을 사용하도록 지정한 뒤 같은 설치 명령과 브라우저 검사가 통과했다.
- 파일 방식 첫 전체 웹 검사는 384개 PASS였다. 추가 변경 후 한 차례 영어 설치 안내 목차가 5초 안에 나타나지 않아 FAIL이었다. 원인은 확정하지 못했다. `pnpm exec playwright test --config tests/cli-experience.config.ts -g 'English setup guide' --repeat-each=5 --workers=1`은 5회 모두 통과했다. 마지막 전체 실행에서도 같은 영어 안내 검사가 통과했다.

## 검사 환경과 제외 범위

서비스 계정의 별도 작업 사본을 사용했다. 공개 정적 파일과 실행 중인 웹 Codex 포트를 보존하려고 검증용 HTTP UI는 28249, 병렬 유휴 측정은 28347을 사용했다. 호스트 지침상 일반 Compose와 기존 검증 스택을 향하는 검사 두 부분은 NOT_RUN이다. 사본에서 `check-static.sh scripts`의 프록시 호출을 분리해, 일반 Compose 설정 출력과 과거 설치의 fixture import를 제외한 프록시 검사를 루프백에서 따로 실행했다.

현재 서비스 교체, 기존 고객·계정·업무 앱 데이터 변경, 외부 IdP나 실제 고객의 이미지 인수, 원격 푸시와 릴리스는 NOT_RUN이다. 이번 요청 범위의 검사는 예제 파일과 임시 로그인 계정을 사용했다. 앱 프레임의 내부 화면이나 별도 랜딩 저장소는 변경하지 않았다.
