# CLI 브라우저 로그인 구현과 검증

[사용 방법](../RUNNING.md#cli-로그인) · [보안 설계와 남는 위험](../APP-BOUNDARIES.md#cli-로그인-승인) · [검사 지도](../CHECKS.md)

`miy auth login`의 기본 방식을 기기 코드에서 브라우저 승인과 로컬 주소 수신으로 바꿨다. 기준 소스는 `73e5002`이고 core schema는 60이 된다. 아래 결과는 구현 커밋 `61827af`의 격리 검증이다. 이후 [Windows 실행 수정](windows-runtime-2027-01-02.md)과 합쳐 다시 검사하고 [0.37.0으로 배포했다](miy-works-0.37.0-2027-01-02.md). 이 표의 FAIL 두 건과 schema 60 복원 연습은 그 기록에서 통과했다.

## 바뀐 사용자 단계

| 전 | 후 |
| --- | --- |
| `miy auth login` 실행 | 같음 |
| 주소를 열고 로그인 | 기본 브라우저가 열리고 로그인 |
| 터미널의 코드를 승인 화면에 입력 | 없음. 서버·계정·도구 이름 확인 |
| 승인 | 승인 |
| 에이전트에게 승인했다고 알림 | 없음. 명령이 스스로 끝남 |
| 에이전트가 `miy auth wait` 실행 | 없음 |

SSH, 컨테이너, WSL, 화면 없는 Linux, 막힌 샌드박스와 이 기능이 없는 서버에서는 기존 기기 코드를 쓴다.

## 남이 만든 링크를 승인한 경우

0.5 이전의 한 번 클릭 승인은 요청을 시작한 쪽에 자격증명을 주어 제거했다. 새 방식이 그 문제를 되살리지 않는지 세 층에서 확인했다.

| 층 | 관찰 |
| --- | --- |
| 서버([회귀](../../crates/miy/src/auth_sessions_regression/browser.rs)) | 시작한 쪽이 아는 모든 값으로 교환을 시도해도 `invalid_grant`. 상태·승인 결과·계정도 조회할 수 없고 세션은 0개다. 코드를 가로채도 verifier가 없으면 실패하고 승인은 폐기된다. |
| 실제 CLI·Core·브라우저([server-ui](../../tests/server-ui.spec.ts)) | 링크를 받은 사람이 승인해 서버 상태가 `approved`가 돼도 보낸 쪽 CLI는 계속 기다린다. 코드는 승인한 브라우저의 로컬 주소로만 갔고 승인한 계정의 CLI 세션은 없다. |
| CLI([출력 검사](../../scripts/check-cli-output.py)) | 다른 요청의 `state`, 다른 Host와 경로로 온 결과는 거부하고 계속 기다린다. |

시험이 실제로 실패하는지도 확인했다. 서버의 verifier 비교를 임시로 없애자 "남이 만든 링크" 시험이 `expected HTTP 400, received HTTP 200`으로 실패했다. 원본을 복구했다.

## 검사 결과

macOS(Apple Silicon)와 Docker Desktop에서 실행했다.

| 검사 | 결과 |
| --- | --- |
| `cargo clippy`, `cargo test` 기본 빌드 | PASS · 375개와 6개 |
| `cargo clippy`, `cargo test` `--no-default-features` | PASS · 219개와 6개 |
| `scripts/runtime-regression/run.py` | 관찰 173개 PASS, 정리 비교 FAIL. auth 14개 중 4개가 새 시험이다. 시험 자원은 모두 지워졌다. 시험과 무관한 기존 컨테이너가 이 Mac에서 재시작을 반복하고, 동시에 띄운 `stack-ui`를 먼저 내려 실행 전후 컨테이너 비교가 달라졌다 |
| `check-cli-output.py` | PASS · 32개. 승인, 거절, 만료, Ctrl-C, 잘못된 state·Host, 교환 실패, 기기 코드 전환 |
| `check-cli-install.py`, `check-cli-recovery.py`, `check-cli-reports.py`, `check-cli-build.py` | PASS |
| `check-cli-guidance.mjs` | PASS · 이전 CLI와 이전 번들을 쓰는 갱신 검사 2개는 비교할 실행 파일이 없어 SKIP |
| 브라우저 `cli-experience`, `cli-install` | PASS · 42개 |
| 브라우저 `surface-boundaries` | PASS · 38개 |
| 브라우저 `server-ui` | PASS · 12개. 실제 CLI의 승인·거절과 남이 만든 링크 포함 |
| 브라우저 `ui.config.ts` | PASS · 374개 |
| 공용 UI | PASS · 65개 |
| `check-static.sh scripts`의 개별 검사 | `check-server-config.py`를 제외하고 PASS |
| `check-server-config.py` | FAIL · macOS 기본 LibreSSL 3.3.6에서 사설 CA 단계가 중단된다. 변경 전 `73e5002`에서도 같은 지점에서 실패한다 |
| 실제 기본 브라우저 실행 | PASS · macOS에서 CLI가 Chrome으로 승인 주소를 열었다. 승인은 같은 컴퓨터의 다른 브라우저에서 했고 명령이 스스로 끝났다 |
| Keycloak 계정으로 전체 스택 | PASS · `stack-ui.sh up`의 일회용 스택에서 설치된 Chrome 159로 승인과 거절. CLI 세션의 `verified_at`이 콘솔 로그인 시각과 같고 `doctor --for operate`가 통과했다 |
| HTTPS 페이지에서 로컬 주소로 이동 | PASS · Chrome 159와 Chromium 156. Safari와 Firefox는 NOT_RUN |
| Windows 11의 CLI·브라우저·방화벽 | NOT_RUN · 이 Mac에서 실행할 수 없다. [인수 항목](../WINDOWS-ACCEPTANCE.md) |
| 실제 SSH, 컨테이너, WSL, 샌드박스 | NOT_RUN · 환경 변수와 실행 실패를 흉내 낸 검사만 했다 |
| 앱 프레임 전체 스택(`app-frames.spec.ts`) | NOT_RUN · 로그인 호출에 `--device-code`만 추가했다 |
| schema 60의 실제 DB 백업·복원 리허설 | NOT_RUN · 운영 반영 때 [서버 운영 안내](../SERVER-OPERATIONS.md)에 따라 실행한다 |

### 실행 중 실패와 재실행

- `run.py` 1차는 시스템 Python 3.9에 필요한 기능이 없어 시험 전에 끝났다. Python 3.14로 다시 실행했다.
- 2차는 새 회귀가 실패했다. 콘솔 세션 없는 요청을 서버가 403으로 거부했는데 시험은 401만 허용했다. 시험을 고쳤고 서버 동작은 바꾸지 않았다.
- 3차는 173개를 통과했으나 정리 단계가 끝나지 않았다. 실행 중인 작업 폴더를 다른 명령으로 읽은 탓이다. 안내서의 `cleanup.py`로 다시 정리했다. 이후 `cli_login.rs`의 clippy 경고를 고쳐 최종 소스로 4차를 실행했다.
- `check-write-decisions.py`는 새 로그인 함수가 목록에 없어 실패했다. 기기 코드 함수와 같은 사유(`identity`)로 등록했다.
- `cli_install` 단위 시험은 공개 안내의 명령 순서에 `auth wait`가 있어야 했다. 기본 절차에서 빠졌으므로 기대값을 고쳤다.

## 남은 일

- 다음 SDK 번들에서 템플릿의 로그인 안내 갱신. 게시된 번들 0.24.0의 관리 파일이라 이번에는 바꾸지 않았다. 템플릿의 `docs/CLI.md`는 비대화형 로그인이 `pending`을 반환한다고 적고 있다.
