# 업무 포털 관리자 자료실 레슨 적용 기록

2026-12-19 UTC, miy.works에 Core·worker `0e0d057`을 반영했다. 플랫폼 웹은 `0e0d057`을 반영한 후 키보드 이동을 보완한 `faec391`을 배포했다. [관리자 자료실](https://portal.miy.works/materials)에서 처음 방문한 사람은 입문 과정부터 시작한다. 관리자가 선택한 자료만 보여 주며 일반 사용자에게 공유하는 기능은 없다.

## 무엇부터 볼까

| 목적 | 과정 | 레슨 | 세부 분류 | 원본 |
| --- | --- | ---: | ---: | ---: |
| 플랫폼을 처음 살펴보기 | [플랫폼 한 바퀴](https://portal.miy.works/materials?course=start) | 5 | — | — |
| 앱을 찾고 전환하기 | [업무 포털 사용법](https://portal.miy.works/materials?course=portal) | 5 | 5 | 31 |
| 웹에서 앱과 첨부 결과 시연하기 | [웹 Codex 시연](https://portal.miy.works/materials?course=codex) | 5 | 3 | 11 |
| 개발 도구와 배포 환경 비교하기 | [CLI와 코딩 에이전트](https://portal.miy.works/materials?course=agents) | 5 | 6 | 58 |
| 권한과 개발 릴리스 검토하기 | [운영 배포 연습](https://portal.miy.works/materials?course=promotion) | 5 | 2 | 8 |
| 개편 전후와 시안 비교하기 | [포털 디자인 비교](https://portal.miy.works/materials?course=design) | 6 | 9 | 120 |
| 인증·격리·복구 근거 읽기 | [플랫폼 검증 결과](https://portal.miy.works/materials?course=platform) | 4 | 7 | 66 |
| 합계 | [전체 자료](https://portal.miy.works/materials?mode=all) | 35 | 32 | 294 |

입문은 여러 주제에서 자료를 골라 구성했다. 전체 레슨 35개에 원본 32개를 사용하며 3개는 다른 관점으로 다시 다룬다. 참고 자료는 원본 294건을 한 곳씩 분류했다. 입문에서는 첫 배포, 배포 연습에서는 버전 교체를 모의 콘솔에서 진행한다. 실제 업무 앱의 배포나 데이터 변경은 없다.

## 구현 및 범위

- 목차와 자료 목록은 업무 포털의 `GET /api/v1/me/materials`에서 [현재 관리자 권한](../CORE-PERMISSIONS.md#확정-권한-행렬)을 확인한 후 전달한다. [목차 검증](../../crates/miy/src/materials/guide.rs)은 자료 ID와 순서를 검사한다. 목차가 없거나 유효하지 않을 때는 자료 목록을 제공한다. 원본, 표지, PDF 페이지의 권한 검사와 해시 검증은 유지한다.
- 당시 포털 레슨(`faec391`의 `web/platform/src/materials/Lessons.tsx`, [현재 첫 앱 실습](../../web/platform/src/materials/tutorial/Tutorial.tsx))은 입문, 주제별 과정, 순서와 학습 안내, 완료·이어 보기, 관련 레슨 검색과 분류별 원본 목록을 제공한다. 진도는 탭의 세션 저장소에서 계정과 목차 개정별로 관리한다. [관리자 이용 및 교체 방법](../PORTAL-MATERIALS.md)을 참고한다.
- Core와 worker를 함께 교체했다. schema 47, 앱 DB, 스토리지, 게시 CLI, 앱 프레임과 Codex 서비스는 변경하지 않았다. 기존 미커밋 운영 배포 관리 화면은 게시 대상에서 제외했다. 브라우저 전용 읽기 화면 변경에 따라 공개 에이전트 안내의 설치·개발 명령은 유지했다.

## 검사와 실제 반영

| 실행 | 결과 |
| --- | --- |
| `bash scripts/check-static.sh rust`, `cargo build --release --locked -p miy --bin miy` | PASS. 포맷과 양쪽 기능 구성의 Clippy, 테스트 519건 통과. 기본 무시 12건은 합계에서 제외했다. 선택 목차가 없거나 잘못된 경우, 미등록 자료, 중복, 심볼릭 링크, 추가 필드와 순서를 검사했다. |
| `pnpm install --lockfile-only --frozen-lockfile --offline --ignore-scripts`, `bash scripts/check-static.sh web` | PASS. 공용 UI 80건, 포털과 콘솔 185건, 설치 안내 23건, 출처 경계 35건, HTTP 1건. 18149는 기존 서비스가 사용 중이므로 검사용 사본에서만 내부 인터페이스 18549로 실행했다. 기본 제외 3건은 `MIY_MEASURE_TAB_COST=1`로 앱 1·5·10개 각각 300초씩 별도 통과했다. |
| `node scripts/check-i18n.mjs`, `node scripts/check-hardcoded-colors.mjs`, `node scripts/check-token-contrast.mjs`, `python3 scripts/test-portal-materials.py` | PASS. 두 언어의 UI 키와 색상 토큰, 명암비 42쌍, 원본 준비 도구 2건. 레슨과 원본 자체의 내용은 한국어다. |
| `pnpm exec playwright test`로 [자료실 검사](../../tests/portal-materials.spec.ts) | PASS. 모의 계정으로 Chromium, Firefox, WebKit 각 9건. 과정별 순서, 건너뛰기, 완료와 재개, 계정 전환과 개정, 저장 차단, 권한 회수, 기존 링크, 검색과 분류 전환을 확인했다. |
| 실제 자료와 배포 후보 | PASS. 1024×768, 1280×720, 1366×768, 1440×900, 1920×1080에서 7개 과정의 목차를 확인했다. 각 크기에서 입문 5개가 첫 화면에 보였다. 모의 체험에서 첫 배포와 버전 교체, 앱 40개·100개 탐색과 넓게 보기를 확인했다. |
| 서버 교체와 `ui-rollout.py build`, `inspect`, `apply` | PASS. 교체 전 웹 146개 파일, 바이너리와 카탈로그를 별도 경로에서 복원해 SHA-256을 대조했다. 새 웹 108개 파일이 검사본과 일치했다. 새 자산 8개를 추가하고 색인을 교체했다. 웹 번들에 레슨 제목이나 비공개 원본 파일명이 포함되지 않았음을 확인했다. |
| HTTPS와 관리자 세션 | PASS. 세 출처의 상태, 7개 경로, 108개 정적 파일씩 확인했다. 관리자 응답의 목차와 비공개 원본 목차가 일치했다. 원본 294개, 표지 189개, PDF 페이지 30개 모두 SHA-256, 응답 형식과 캐시 금지를 확인했다. 비로그인 업무 포털 401, dev와 관리 콘솔의 로그인 세션은 403이었다. |
| 배포 후 실제 포털 Chromium | PASS. 비로그인 상태에서 열었던 특정 과정의 3강으로 로그인 후 복귀했다. 모의 배포 완료와 초기화, 4강 재개, 레슨 35개, 세부 분류 32개와 294개 항목 순서, 검색과 목록 위치 복귀, 원본 294개와 PDF 30쪽 열람을 확인했다. 자료 응답 오류와 페이지 예외가 없었고 검사 세션은 로그아웃했다. |
| `python3 scripts/runtime-regression/run.py` | PASS. 게시한 서버 소스로 임시 사용자·PostgreSQL과 HTTP 리스너를 사용하는 회귀 검사 168건이 통과했다. 경계 검사 20건에 자료실의 관리자 허용 및 일반 사용자·같은 세션에서 강등된 관리자·다른 출처·CLI·비로그인 요청 거부를 포함한다. 검사와 임시 자원 정리 모두 종료 코드 0을 확인했다. |
| 키보드 보완 후 `bash scripts/check-static.sh web`와 브라우저 재검사 | PASS. 웹 검사 324건, 별도 탭 비용 3건, 세 엔진의 자료실 검사 27건을 다시 통과했다. 두 언어, 두 테마와 두 화면 폭의 8가지 조합으로 키보드 이동을 검사했다. |
| 수정본 배포 후 HTTPS 재검사 | PASS. 세 출처에서 각각 7개 경로와 정적 파일 108개를 대조했다. 실제 로그인 뒤 과정의 참고 자료 위치와 키보드 포커스가 복원됐다. 관리자 메뉴에서 35강과 32개 분류의 순서, 6개 주제별 과정의 연속 키보드 이동과 체험 전용 목록 3건을 확인했다. 초성 검색과 레슨 검색, 목록 복귀, 원본 294건과 PDF 30쪽을 다시 열어 자료 응답과 페이지에 오류가 없음을 확인했다. 실제 검사에 사용한 세션은 모두 종료했다. |
| `python3 scripts/check-doc-links.py` | PASS. 추적 중인 Markdown 파일의 상대 경로와 문서 내 링크를 검사했다. |

## 실패와 실행하지 않은 범위

- FAIL 후 PASS. 실제 포털 순회 검사 초안에서 PDF 쪽 주소를 조합하는 지역 변수가 빠졌다. 검사 코드의 경로를 바로잡고 입문 1강부터 전 과정을 다시 실행해 통과했다.
- FAIL 후 PASS. 임시 회귀 검사에서 파일 생성 권한을 `077`로 제한한 첫 실행은 개발 앱 컨테이너를 시작하는 단계에서 중단됐다. 테스트용 이미지에 복사하는 코드 파일이 소유자 외에 읽히지 않는 상태였고, 실행 계정은 UID 10001이다. 비공개 상위 디렉터리는 0700으로 유지한 채 검사 프로세스의 umask를 호스트 기본값 022로 복원했다. 기본값으로 다시 실행해 168건을 통과했다. 두 실행의 정리 종료 코드는 모두 0이었다.
- FAIL 후 PASS. 키보드로 ‘참고 자료’를 열면 화면만 이동하고 포커스가 이전 위치에 남았다. 첫 보완에서 같은 위치로 재이동하는 경우가 누락됐다. 브라우저의 기본 문서 내 링크와 위치 복원을 적용하고 같은 링크를 두 번 따라가는 검사를 추가했다. 세 엔진에서 자료실 9건씩 통과했다.
- FAIL 후 PASS. 수정본의 탭 비용 검사를 테스트용 프레임 빌드가 끝나기 전에 시작해 파일이 없었다. 테스트 프레임 생성 후 앱 1개, 5개, 10개를 사용하는 세 경우 모두 각각 300초 측정과 판정을 통과했다.
- FAIL. 게시 CLI로 실행한 `node scripts/check-platform-connection.mjs`의 일반 개발자 OIDC 로그인이 완료되지 않았다. Core, 공개 설치 안내와 CLI 0.28.1의 버전·게시본 일치, 세 출처와 미인증 HTTP MCP 검사까지 통과했다. 초기 개발자 계정이 로그인 서버에서 비활성 상태임을 읽기 전용으로 확인했다. [설치 절차](../SETUP.md)에 따라 비활성 상태를 유지하고 재시도하지 않았다. 검사 세션 정리 오류는 없었다.
- NOT_RUN. 해당 실서버 일반 계정을 사용하는 로그인 이후의 CLI 기기 승인·MCP 연결과 일반 사용자 브라우저 검사는 위 사유로 실행하지 않았다. 다른 사용자의 계정이나 권한을 바꾸지 않았다. 실제 업무 앱 승격과 마이그레이션은 이번 자료실 변경 범위에 없다. macOS Safari 실기기 검사는 수행하지 않았다. WebKit은 Linux Playwright 엔진에서 확인했다.

## 기록과 복구

- 최초 반영 기록은 `/srv/miy-prod/evidence/portal-lessons-0e0d057-20261219T115927Z`에 있다. 새 서버 바이너리의 SHA-256은 `d3142918a7ca2ea66bcdf8fdd09969401d172ab9077228f2b691f687e928d128`, 웹 색인은 `d8fb9ebac15050af404c0e3acabc91ad58ee5e21a08db9dc8180c3f382190452`이다. 목차 개정 1의 SHA-256은 `1df6640cfad54a209eb965bf8492fc8713c8591985be0f7e2a0677ccf3ef2f41`이다.
- 목차만 되돌릴 때는 현재 개정과 해시를 확인한 뒤 비공개 `portal-materials/guide.json`만 다른 곳에 보관한다. 처음 추가한 목차이므로 파일이 없으면 기존 원본 자료실이 열린다. 카탈로그와 객체는 [최초 등록](portal-materials-2026-12-19.md) 당시와 같다. 복구 시 기록 디렉터리의 목차를 0600으로 원자 교체할 수 있다.
- 키보드 이동 보완 기록은 `/srv/miy-prod/evidence/portal-lessons-keys-faec391-20261219T121739Z`에 별도로 보관한다. 웹 `faec391`에서 기존 서버와 목차를 유지했다. 웹 색인의 SHA-256은 `f53744feaa4f0a31258048889709aabb28d67e554fac6986e59e4b296cce834d`이다. 교체 전 파일 154개를 별도 경로에 복원해 검증했다. 후보 파일 108개가 검사본과 일치했고 자산 4개를 추가했다.
- 전체 복구가 승인되면 후속 배포 여부를 먼저 확인한다. 웹 반영은 최신 기록부터 역순으로 각 기록 디렉터리의 `ui-rollout.py rollback --release-dir <기록 디렉터리> --live /projects/miy-v2/prod/web/platform/dist`를 실행 계정으로 수행한다. 최초 반영 기록의 `core-backup/hashes.json`으로 기존 `core-backup/miy-server`를 검증하고 서버 실행 파일을 같은 디렉터리에서 원자 교체한다. 두 서비스를 재시작한 뒤 세 출처 상태와 관리자 접근을 검사한다. 이 변경에는 DB 복원이 필요 없다.
