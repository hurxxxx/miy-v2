# miy.works 웹 Codex 준비 검사 진단·복구 배포

2026-12-06 11:30 UTC에 소스 `355e914`의 웹 Codex 콘솔을 `codex.miy.works`에 배포했다. 준비 검사(프로젝트 CLI·MCP 확인) 실패를 분류해 자동 복구, Codex 수정 요청, 운영자 알림, 오류 신고로 연결한다. 동작은 [웹 Codex 개발 콘솔](../CODEX-CONSOLE.md#준비-검사-오류의-진단과-복구)에 있다. 코어·워커·플랫폼 UI·게시 CLI는 바꾸지 않았다.

| 대상 | 배포 결과 |
| --- | --- |
| 실행기 모듈 | `runtime.py` `cd8534bf…`, `delivery.py` `66f11a24…`, `sandbox.py` `99bee6aa…`, 새 모듈 `readiness.py` `4b300408…`. `hosted.py`는 그대로다. |
| 정적 UI | `index.html` `b42221b4…`와 참조 자산. 공개 주소의 진입 문서와 참조 자산 2개가 배포 해시와 일치했다. |
| 게이트웨이·웹 전용 CLI | 소스가 `6df0298`과 같아 설치돼 있던 바이너리를 그대로 stage했다. 게이트웨이 `2608e99e…`, CLI 0.27.0 `6ad09ab9…`, SDK 0.17.2. |
| 콘솔 DB | 실행기가 시작하며 `room.check_result` 열과 `room_check` 표·색인을 추가했다. 기존 작업공간 3개는 `idle` 그대로이고 `integrity_check`는 `ok`다. |

## 실행한 명령과 결과

| 검사 | 결과 |
| --- | --- |
| `PYTHONDONTWRITEBYTECODE=1 python3 -m unittest discover -s ops/codex-console` (`miy` 계정) | PASS. 79개 중 78개 통과, 1개 건너뜀(전용 Docker fixture가 필요한 기존 프리뷰 검사). 새 진단·복구 검사 20개 포함. |
| `pnpm --filter @miy/codex-console build` (`miy` 계정) 후 `node ops/codex-console/check-browser.mjs --fixtures-only` | PASS. 시나리오 11개. 분류별 조치 버튼·수정 요청·신고·운영 알림 시나리오 포함. |
| `check-project-mcp.py` (`miy-codex` 계정, 실제 App Server) | PASS. 기존 5개와 "프로젝트 MCP 서버가 시작되지 않으면 일반 턴은 막히고 수정 턴은 플랫폼 CLI로 권한을 대조하며, 회수된 위임은 그 경로에서도 거부" 1개. 배포 전·후 각 1회. |
| `update_installed.py stage` → `preflight` | PASS. 파일 218개, 실행 중 대화 0, 프리뷰 0. preflight는 후보 모듈과 CLI로 위 MCP 검사를 다시 통과했다. |
| `install.sh <프로필> apply <stage> <rollback>` | PASS. `state: applied`, 익명 콘솔 401, 인증 없는 프리뷰 403, 웹 200. |
| 설치 파일 대조 | PASS. 218개 모두 stage의 SHA-256과 일치. `miy-codex-web`·`miy-codex-runtime`·`miy-codex-owner.socket`·`nginx` active. |
| `check-release-isolation.py --gateway … --service …` | PASS. 본인 작업공간·프리뷰 200, 상대 404. |
| 공개 주소 브라우저 검사(`MIY_CODEX_TEST_ORIGIN`·`MIY_CODEX_TEST_IDENTITY_ORIGIN` 지정) | PASS. 로그인 진입 포함 12개. |
| 운영 실행기 확인 | PASS. 시작 직후 로그 `console host check: ok -`. 실행기 소켓의 `home` 응답에 `host.state: ok`. 실패한 검사가 없는 작업공간의 `reportCheck`와 수정 요청은 409로 거부되고 상태를 남기지 않았다. |
| 롤백 자료 | PASS. 갱신기의 롤백 검증 통과, 이전 파일 12개의 해시 일치, `console.db`·`browser.db` 스냅샷을 별도 사본으로 열어 `integrity_check` `ok`. |
| 실제 사용자 브라우저에서 운영 작업공간의 검사 실패·수정 요청 턴 | NOT_RUN. 사용자 로그인과 실제 작업공간·모델 사용이 필요하다. 같은 바이트의 코드를 단위·실제 App Server 검사로 확인했다. |
| 운영 포털로 실제 오류 신고 접수 | NOT_RUN. 운영 고장 신고 목록에 시험 기록이 남는다. 신고 본문 구성과 CLI 호출은 단위 검사, `miy report send --dry-run`은 이 호스트에서 확인했다. |
| GitHub Actions | `fcb1f90` push로 시작된 실행 중 Web and scripts [47657858520](https://github.com/hurxxxx/miy-v2/actions/runs/47657858520)은 PASS. CLI foundation 47657858514와 Isolated runtime regression 47657858493은 사용자 결정으로 완료 전에 취소해 NOT_RUN이다. 같은 날 push 자동 실행 workflow를 삭제했다. |

## 배포 중 고친 점

배포 전 실제 설치를 대상으로 호스트 점검을 미리 실행했을 때, 실행기 계정이 볼 수 없는 Rust 도구 디렉터리를 파일 경로로 확인해 `tools` 실패로 오판했다. 서비스는 `ProtectHome`으로 홈을 가리고 도구는 컨테이너 엔진이 마운트한다. 점검을 작업공간과 같은 마운트의 실행 컨테이너에서 도구를 확인하는 방식으로 바꿨다. 빈 도구 디렉터리는 `tools`, 없는 디렉터리는 `runner_start`로 잡히는 것을 같은 호스트에서 확인한 뒤 배포했다.

## 복구

롤백 자료와 검사 로그는 `/srv/miy-prod/evidence/codex-readiness-355e914-ZPTIyliF`에 있다. 되돌릴 때는 `ops/codex-console/install.sh /etc/miy-codex/site-profile.json rollback <그 경로>/rollback`을 실행한다. 추가된 열과 표는 이전 실행기와 호환되므로 그대로 둔다.

서버 Codex 계정의 access token은 배포 시점에 약 85시간 남아 있었다. 만료 24시간 전부터 콘솔 홈에 운영 알림이 표시된다.
