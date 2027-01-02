# 포털 화면 개편: 홈, 앱 만들기, 로그인, CLI 승인, 배포 검토 (2027-01-02)

소개 영상을 찍으면서 처음 쓰는 사람이 막히는 화면 다섯 곳을 고쳤다. 설명 문장을 줄이고 제목·값·버튼만 남겼다. 소스 구현과 격리 검증까지 끝냈고 miy.works에는 아직 반영하지 않았다.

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

## 반영 순서

새 포털 웹은 `/api/v1/me/making`이 없어도 동작하며 연결 상태와 내가 만든 앱만 보이지 않는다. 코어, 포털 웹, 로그인 테마를 함께 반영하면 된다. 게시된 CLI·SDK 번들은 바뀌지 않는다.

## 검사

macOS(Apple silicon)에서 실행했다.

| 검사 | 결과 |
| --- | --- |
| `cargo fmt --check`, `cargo clippy --workspace --all-targets --locked -- -D warnings` | PASS |
| `cargo test --workspace --locked` | PASS 375, 제외 13. 뒤에 추가한 `a_makers_own_record_is_read_only_on_the_business_portal`은 `browser_boundary` 검사 8개로 따로 확인 |
| 포털 `tsc --noEmit`, i18n, 색상, 명암비(52쌍), 토큰, 쓰기 판정, 문서 링크 | PASS |
| `scripts/runtime-regression/ui.config.ts` | 380 PASS, 1 FAIL. 아래 참고 |
| `tests/surface-boundaries.config.ts` | PASS 40 |
| `tests/cli-experience.config.ts` | PASS 46 |
| `scripts/runtime-regression/server-ui.config.ts`(실제 코어와 일회용 PostgreSQL) | PASS 13 |
| `scripts/runtime-regression/http-ui.config.ts` · `packages/ui` | PASS 1 · PASS 65 |
| `scripts/test-site-brand.py`, `--existing`(실제 Keycloak·PostgreSQL·Nginx) | PASS. 새 설치와 기존 설치의 테마 적용, 로그인, 로그아웃 |

- FAIL 1건은 `tests/runtime-health.spec.ts`의 기기 승인 시험이다. 승인 화면의 서버 주소가 콘솔 주소 대신 CLI가 쓰는 포털 주소로 바뀌었는데 시험이 예전 주소를 찾았다. 시험을 고친 뒤 이 파일 35개는 개발 서버에서 PASS했다. 전체 381개를 다시 돌리지는 않았다.
- `surface-boundaries`의 첫 실행은 다른 미리보기 서버가 포트를 쓰고 있어 FAIL했고, 서버를 끄고 다시 실행해 PASS했다.
- `test-site-brand.py`의 앞선 실행은 이 맥에 Nginx가 없고 기본 Python이 3.9라서 FAIL했다. Python 3.14와 `nginx:1.28-alpine` 컨테이너로 대신 실행해 PASS했다. 컨테이너에 맞춰 생성된 Nginx 설정의 listen·upstream 주소만 바꿨으므로 호스트에 설치한 Nginx 검사는 아니다.
- 반영 준비 중에 로그인 테마 파일이 브라우저에 30일 동안 남는 것을 확인했다. 주소에 내용별 버전(`?v=`)을 붙이고 맞는지 보는 `packages/site-brand/tests/theme.test.mjs`를 추가했다. `packages/site-brand` 시험 6개와 `test-site-brand.py`, `--existing`을 다시 실행해 PASS했다.

NOT_RUN

- `tests/app-frames.spec.ts`, `tests/stack-ui.spec.ts`, `scripts/check-account-links.mjs`: 앱 프레임과 실제 로그인 서버를 갖춘 전체 스택이 필요하다. 바뀐 로그인 순서에 맞춰 코드만 고쳤다.
- Windows 브라우저와 화면 낭독기, miy.works 반영 뒤 확인.
