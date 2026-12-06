# miy.works 포털 바로가기·Codex 오류 신고와 준비 검사 배포

2026-12-06 15:02 UTC에 `0892d1d111f20a2a9ad70032e2637ded745351f6`의 플랫폼 웹과 웹 Codex를 배포했다. 업무·관리·dev 포털은 같은 정적 배포본을 제공한다. 코어와 워커는 계속 실행했으며, 설치된 개인·웹 CLI 0.27.0, SDK 0.17.2, PostgreSQL schema 47을 확인했다.

- 설치 목록 조회에 실패하면 바로가기 편집·저장·기본값 복원을 막는다. 목록에 보이지 않는 기존 바로가기는 다른 항목을 정렬하거나 저장해도 보존한다.
- Codex 사용자가 신고 버튼을 누르면 오류 상세에 포함된 비공개 파일명·소스 일부·사용자 식별자도 이 사이트 지원 담당자에게 전달될 수 있다. 전송 전에 이를 알리고 알려진 자격증명 형태는 가린다. 실행기가 응답을 받지 못했을 때는 로컬에 저장한 같은 신고 번호와 본문으로 다시 전송한다.
- 작업공간의 로컬 자격증명이 사라지면 개인 승인과 대상 앱 권한을 확인해 위임을 재발급한다. 번들 잠금 파일이 손상되면 프로젝트 수정 요청을 제공하고 해당 앱의 dev 권한을 별도로 확인한다. 호스트 점검은 포털의 CLI 계약과 위임 기능을 확인한다.

## 검사 결과

| 검사 | 결과 |
| --- | --- |
| `pnpm typecheck`, `node scripts/check-i18n.mjs`, 두 웹의 Vite production 빌드 | PASS. 커밋 후 다시 빌드한 두 후보의 파일 내용이 각각 검사한 배포본과 일치했다. |
| `pnpm exec playwright test --config scripts/runtime-regression/ui.config.ts` 및 `tests/surface-boundaries.config.ts` | PASS. 포털 152개, 출처 경계 26개. NOT_RUN은 선택 실행하는 5분간의 프레임 자원 측정 3개다. |
| `MIY_HOSTED_CONTAINER_TEST=1 python3 -m unittest discover -s ops/codex-console` | PASS. Docker 프리뷰 릴레이를 포함한 84개. 최초 Docker 실행에서 가상 프로젝트의 번들 버전 `test`가 거부되어 게시 형식의 값으로 고친 뒤 재실행했다. |
| 게시 CLI와 임시 HTTP 서버를 이용한 오류 신고 | PASS. 접수 직후 첫 연결을 끊고 실행기를 재시작했다. 두 요청의 UUID와 바이트가 같았고, 세 번째 클릭은 기존 번호를 반환했다. 합성 비공개 파일명은 보존하고 시험용 자격증명은 가렸다. |
| `check-project-mcp.py`, Codex `stage`·`preflight`·`apply` | PASS. 실제 App Server와 격리된 포털에서 위임·회수·동시 작업공간·수정 권한을 확인했다. 손상된 번들로 일반 턴은 실패하고 수정 턴은 해당 dev 권한을 확인했다. 배포 전 사용 중인 대화·프리뷰·로그인 모두 0건. |
| `check-browser.mjs`, `check-release-isolation.py` | PASS. 공개 Codex 로그인 화면과 모의 브라우저 시나리오 11개. 최초 신고 안내 검사는 화면이 표시되기 전에 실행돼 실패했고, 표시를 기다리도록 고친 후 통과했다. 설치된 게이트웨이에서 본인 작업공간·프리뷰 200, 다른 사용자 404. |
| 공개 HTTPS·실행 상태·복구 파일 | PASS. 포털 3개 출처에서 각각 진입 문서와 자산 102개 파일의 SHA-256 및 `/api/health`를 확인했다. 포털 진입 문서 `7c22f812…`. Codex 설치 파일 218개와 공개 정적 파일 208개가 배포 후보와 일치했다. Codex 진입 문서 `b574a785…`, 익명 홈 API 401, 인증 없는 프리뷰 403, 호스트 점검 `ok`. 코어·워커·Codex 서비스·Nginx 활성 및 콘솔과 브라우저의 운영 DB·백업 모두 SQLite 무결성 검사 통과. 기존 롤백 기록 5개의 저장 파일 해시와 이전 형식의 격리 복원도 확인했다. |

실제 사용자 자료로 운영 신고를 제출하거나 유료 모델 턴을 실행하는 검사는 NOT_RUN이다. 신고 전송은 같은 게시 CLI로 격리 서버에서, 권한 비교는 실제 App Server의 프로젝트 MCP에서 검증했다. Rust 바이너리 변경이 없어 플랫폼 전체 Rust 회귀와 macOS·Windows CLI 릴리스 후보 검사는 NOT_RUN이다.

## 복구

호스트 비공개 배포 기록은 `/srv/miy-prod/evidence/review-fixes-0892d1d-o6sLR9K5`에 있다. 포털의 이전 진입 문서·해시와 양쪽 버전의 정적 자산을 보존했다. Codex 롤백은 갱신 후 생성된 작업공간과 대화를 유지한다. miy.works 호스트의 개발 작업본에서 복구할 대상의 명령을 실행한다.

```bash
record=/srv/miy-prod/evidence/review-fixes-0892d1d-o6sLR9K5

# 플랫폼 웹
python3 -B "$record/portal.py" rollback

# 웹 Codex
bash ops/codex-console/install.sh /etc/miy-codex/site-profile.json rollback "$record/rollback"
```
