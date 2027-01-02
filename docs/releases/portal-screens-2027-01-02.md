# 포털 화면 개편: 홈, 앱 만들기, 로그인, CLI 승인, 배포 검토 (2027-01-02)

소개 영상을 찍으면서 처음 쓰는 사람이 막히는 화면 다섯 곳을 고쳤다. 설명 문장을 줄이고 제목·값·버튼만 남겼다. 격리 검증을 마치고 2027-01-02 10:30 UTC(19:30 KST)에 [miy.works에 반영](#miyworks-반영)했다.

## 바꾼 것

| 화면 | 전 | 후 |
| --- | --- | --- |
| 업무 홈 | 아이콘만 있는 메뉴, 날짜·바로가기·최근 앱·안내가 섞인 본문 | 이름이 있는 메뉴. **내 앱**, 앱을 만드는 순서, **내가 만든 앱**의 진행 상태 |
| 앱 만들기(`/cli/install`) | 긴 설치 문서가 첫 화면 | 네 단계로 연결하고, 승인하면 화면이 스스로 ‘연결됨’으로 바뀐다. 기존 문서는 **설치 문서**로 옮겼다 |
| 로그인 | 포털 로그인 화면에서 한 번 더 눌러야 로그인 서버로 이동 | 세션이 없으면 로그인 서버의 입력 화면을 바로 연다. 테마도 포털과 맞췄다 |
| CLI 승인 | 포털 메뉴 안의 긴 설명 | 승인만 다루는 화면. 서버·계정·도구 이름과 확인 안내는 그대로다 |
| 배포 검토 | 식별자와 검사 목록이 먼저 보임 | 신청 내용, 확인 결과, 배포하면 달라지는 것 순서. 사용할 그룹을 같은 화면에서 고른다 |

업무공간 이동과 튜토리얼은 계정 메뉴로 옮겼다. 앱 런처는 앱을 연 화면에만 있고 포털 화면에서는 **전체 앱**을 쓴다.

## 서버와 권한

- `GET /api/v1/me/making`을 추가했다. 운영 업무 포털의 브라우저 세션에만 본인이 등록한 앱과 유효한 CLI 연결 여부를 알려 준다. 다른 출처, CLI 토큰과 위임은 거부한다. DB schema는 바뀌지 않는다.
- 배포할 때 고른 그룹의 운영 사용 권한은 기존 `PUT /api/v1/group-grants`로 준다. 권한은 배포 확인값(digest)에 들어 있으므로 권한을 먼저 주고 상태를 다시 읽는다. 늘어난 것이 고른 그룹뿐이고 나머지가 그대로일 때만 새 확인값으로 배포를 요청한다. 권한 부여가 실패하거나 다른 내용이 바뀌면 배포하지 않는다. 그때까지 준 그룹 권한은 남는다.
- 미확인 검사가 있으면 화면에서 따로 선택해야 배포할 수 있다. 서버의 판정은 그대로다.

## 검사

macOS(Apple silicon)에서 실행했다.

| 검사 | 결과 |
| --- | --- |
| `cargo fmt --check`, `cargo clippy --workspace --all-targets --locked -- -D warnings` | PASS |
| `cargo test --workspace --locked` | PASS 375, 제외 13. 뒤에 추가한 `a_makers_own_record_is_read_only_on_the_business_portal`은 `browser_boundary` 검사 8개로 따로 확인 |
| 포털 `tsc --noEmit`, i18n, 색상, 명암비(52쌍), 토큰, 쓰기 판정, 문서 링크 | PASS |
| `scripts/runtime-regression/ui.config.ts` | 첫 실행 380 PASS, 1 FAIL. 시험을 고치고 전체를 다시 실행해 PASS 381 |
| `tests/surface-boundaries.config.ts` | PASS 40 |
| `tests/cli-experience.config.ts` | PASS 46 |
| `scripts/runtime-regression/server-ui.config.ts`(실제 코어와 일회용 PostgreSQL) | PASS 13 |
| `scripts/runtime-regression/http-ui.config.ts` · `packages/ui` | PASS 1 · PASS 65 |
| `scripts/test-site-brand.py`, `--existing`(실제 Keycloak·PostgreSQL·Nginx) | PASS. 새 설치와 기존 설치의 테마 적용, 로그인, 로그아웃 |

- FAIL 1건은 `tests/runtime-health.spec.ts`의 기기 승인 시험이다. 승인 화면의 서버 주소가 콘솔 주소 대신 CLI가 쓰는 포털 주소로 바뀌었는데 시험이 예전 주소를 찾았다. 시험을 고치고 전체 381개를 다시 실행해 PASS했다.
- `surface-boundaries`의 첫 실행은 다른 미리보기 서버가 포트를 쓰고 있어 FAIL했고, 서버를 끄고 다시 실행해 PASS했다.
- `test-site-brand.py`의 앞선 실행은 이 맥에 Nginx가 없고 기본 Python이 3.9라서 FAIL했다. Python 3.14와 `nginx:1.28-alpine` 컨테이너로 대신 실행해 PASS했다. 컨테이너에 맞춰 생성된 Nginx 설정의 listen·upstream 주소만 바꿨으므로 호스트에 설치한 Nginx 검사는 아니다.
- 반영 준비 중에 로그인 테마 파일이 브라우저에 30일 동안 남는 것을 확인했다. 주소에 내용별 버전(`?v=`)을 붙이고 맞는지 보는 `packages/site-brand/tests/theme.test.mjs`를 추가했다. `packages/site-brand` 시험 6개와 `test-site-brand.py`, `--existing`을 다시 실행해 PASS했다.

NOT_RUN

- `tests/app-frames.spec.ts`, `tests/stack-ui.spec.ts`, `scripts/check-account-links.mjs`: 앱 프레임과 실제 로그인 서버를 갖춘 전체 스택이 필요하다. 바뀐 로그인 순서에 맞춰 코드만 고쳤다.
- Linux에서의 Rust 시험, Windows 브라우저와 화면 낭독기.

## miy.works 반영

코어·워커, 포털 웹, 로그인 테마를 소스 `962454c`로 바꿨다. 버전은 0.37.0, DB는 schema 60 그대로다. CLI, 설치기, 앱 프레임, 공식 앱과 설정은 바꾸지 않았다.

| 항목 | 결과 |
| --- | --- |
| 포털 빌드 | PASS. 서버에서 만든 파일 113개가 시험에 쓴 빌드와 바이트까지 같다. 새 파일 12개를 추가하고 `index.html`을 교체했다 |
| 전환 시간 | 코어·워커 0.88초, 로그인 서버 6.67초 |
| 상태 | PASS. 세 포털, 로그인 서버, 실행 중인 앱 13개. 설치·권한·사용자·CLI 세션은 반영 전과 같다 |
| 공개 파일 | PASS. 포털 파일 113개, 로그인 테마, 에이전트 안내(`agent-setup`). 설치 스크립트와 릴리스 노트는 반영 전과 같다 |
| `GET /api/v1/me/making` | PASS. 로그인하지 않은 요청은 401 |
| 로그인·앱 만들기 화면 | PASS. Chromium에서 PC, 휴대폰, 어두운 화면. 로그인은 영어도 확인 |
| 로그인한 뒤의 화면 | PASS. 관리자 계정으로 홈, 앱 만들기, 배포 목록과 배포 검토 2건, CLI 승인 화면을 열어 봤다. 배포와 승인은 누르지 않았다 |
| 실제 배포, 그룹 권한 주기, 관리자가 아닌 계정의 화면, 운영 되돌리기 | NOT_RUN |

- 로그인 테마는 첫 반영에서 FAIL했다. 파일은 바뀌었지만 Keycloak이 컨테이너에 압축해 둔 이전 사본(`data/tmp/kc-gzip-cache`)을 재시작 뒤에도 브라우저에 보냈다. 반영 확인이 압축하지 않은 파일만 받아 이를 놓쳤고, 실제 화면을 열어 발견했다. 10:32 UTC에 사본을 새로 만들게 한 뒤 PASS했다. 그사이 로그인 화면을 연 것은 확인용 접속뿐이다. 반영 도구는 브라우저와 같은 압축 응답을 대조하고, 전환과 되돌리기에서 이전 사본을 치운다.
- DB를 바꾸지 않아 DB 백업은 새로 만들지 않았다.

**되돌리기.** 이전 서버·포털·테마 404개 파일은 `/srv/miy-backups/platform/screens-20270102T1026Z`에 있다. `/srv/miy-prod/evidence/screens-20270102T1026Z`의 `RECOVERY.md`를 읽고 `python3 -B rollout.py rollback`을 실행한다. 이후 서버나 포털을 다시 바꿨다면 이 도구는 멈춘다. 지금은 [뒤에 반영한 포털](#운영-화면을-본-뒤-고친-것)을 먼저 되돌려야 한다.

## 운영 화면을 본 뒤 고친 것

실제 계정과 앱으로 열어 보니 시험 데이터에서 드러나지 않던 점이 있어 포털 웹만 고치고 2027-01-02 10:53 UTC(19:53 KST)에 소스 `da4499e`로 반영했다.

- 배포 검토의 제목 아래에 소유자 이름만 표시한다. 이름 뒤에 계정의 UUID가 함께 나왔다.
- 테스트 앱과 운영 앱 버튼을 한 줄에 모은다. 관리자에게는 자료 조회 링크가 함께 보여 운영 앱만 아랫줄로 밀렸다.
- 이미 연결한 사람의 요청문 미리 보기를 ‘새 앱을 만들고 싶어’로 시작한다. 복사하는 내용은 그대로다.

타입 검사, i18n·색상·토큰 검사와 `ui.config.ts` 382개, `cli-experience.config.ts` 46개가 PASS했다. 고친 세 곳을 보는 시험을 추가했다.

서버에서 만든 파일 113개는 시험에 쓴 빌드와 바이트까지 같다. 새 파일 8개를 추가하고 `index.html`을 교체했으며 서비스는 재시작하지 않았다. 세 포털의 공개 파일을 대조하고, 관리자 계정으로 고친 세 곳을 실제 화면에서 확인했다. 운영 되돌리기는 NOT_RUN이다.

**되돌리기.** `/srv/miy-prod/evidence/portal-fix-20270102T1053Z`에서 `python3 -B portal.py rollback`을 실행한다. 이전 포털 파일은 `/srv/miy-backups/platform/portal-fix-20270102T1053Z`에 있다.

## 배포 확인 창의 계정 번호

운영 배포 확인 창의 ‘만든 사람’에도 이름 뒤에 계정의 UUID가 나와 이름만 표시한다. 같은 이름이 있을 때 구분할 수 있도록 UUID는 ‘기술 정보’에 둔다. 포털 웹만 2027-01-02 11:22 UTC(20:22 KST)에 소스 `6e16089`로 반영했다.

타입 검사, i18n·색상 검사와 `ui.config.ts`의 시험 382개가 PASS했다. 서버에서 만든 파일 113개는 시험에 쓴 빌드와 바이트까지 같다. 새 파일 7개를 추가하고 `index.html`을 교체했으며 서비스는 재시작하지 않았다. 운영 되돌리기는 NOT_RUN이다.

같은 날 운영 화면에서 시연용 앱의 새 버전을 실제로 배포했다. 배포 검토에서 그룹을 고르고 미확인 항목을 확인한 뒤 배포했고, 확인 창에 이름만 나오는 것과 배포 뒤 그룹의 사용 권한을 확인했다. 직원 계정으로 CLI 승인, 업무 홈, 앱 실행도 확인했다. 휴대폰 실기기는 NOT_RUN이다.

**되돌리기.** `/srv/miy-prod/evidence/portal-fix-20270102T1122Z`에서 `python3 -B portal.py rollback`을 실행한다. 이전 포털 파일은 `/srv/miy-backups/platform/portal-fix-20270102T1122Z`에 있다. 그보다 더 되돌리려면 이것을 먼저 실행하고 `portal-fix-20270102T1053Z`를 실행한다.
