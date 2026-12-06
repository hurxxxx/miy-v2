# miy.works 내 dev 빌드·배포 목록 정리 배포

2026-12-06 23:18 UTC에 `4905c640c4f9a8c10f176e5e290074b8a2a61352`의 코어·워커와 플랫폼 웹을 배포했다. 코어는 0.27.0, PostgreSQL schema는 47 그대로이며 migration·CLI·SDK 게시물·웹 Codex는 바꾸지 않았다. 코어 교체에 따른 중지는 0.5초였다. 직전 코어 소스 `25395ac`와 이 커밋 사이에서 코어에 영향을 주는 변경은 이 작업뿐이다.

- 콘솔의 **내가 관리하는 앱**은 본인이 요청한 dev 빌드·배포를 최대 30건까지 카드로 앱 목록 위에 펼쳤다. 확인 시점의 30건은 모두 끝난 성공 작업이었고, 1440×900에서 이 영역이 914px를 차지해 앱이 첫 화면에 보이지 않았다.
- 이제 대기·진행 중인 작업과, 최근 7일 안에 실패한 뒤 같은 앱의 새 빌드·배포로 대체되지 않은 작업만 먼저 보여 준다. 나머지는 **완료 이력 보기**로 접고 한 줄 목록으로 표시한다.
- 작업 목록 API(`GET /api/v1/dev/jobs`)에 요청·종료 시각, 결과 버전, 오류 코드를 추가했다. 성공한 작업에는 내부 단계 코드를 표시하지 않고, 작업 ID는 앞 8자리만 보여 주며 누르면 전체 ID를 복사한다.

## 검사 결과

| 검사 | 결과 |
| --- | --- |
| `check-static.sh rust` | PASS. fmt, 기본·`--no-default-features` Clippy와 workspace 테스트. |
| `python3 scripts/check-server-builds.py` | PASS. 일회용 PostgreSQL에서 작업 목록의 새 필드와 대기 작업 취소를 확인했다. |
| `check-static.sh web` | typecheck, 공용 UI 78개, 포털 152개(선택 실행 3개 제외), CLI 안내 17개, 출처 경계 27개 PASS. 마지막 `http-ui.config.ts`는 FAIL: 고정 포트 18149를 이 호스트의 Codex 실행기가 사용하고 있어 미리보기 서버가 시작되지 않았다. |
| `http-ip.spec.ts` 재실행 | PASS. 설정 사본의 포트만 18159로 바꿔 같은 시험 1개를 실행했다. 사본은 실행 후 삭제했다. |
| `check-i18n.mjs`, `check-hardcoded-colors.mjs`, `check-doc-links.py`, `check-api-compat.py`, `api-types.mjs --check` | PASS |
| 배포 후보 | 웹 후보 102개 파일이 브라우저 검사에 쓴 빌드와 바이트 단위로 같았다. 코어는 커밋한 소스에서 `cargo build --release --locked`로 만들었다. |
| 공개 HTTPS·실행 상태 | PASS. 포털 3개 출처의 `/api/health`, 진입 문서와 자산 101개의 SHA-256, 코어·워커 실행 파일 해시를 확인했다. 랜딩과 Codex 진입 문서는 그대로다. |
| 실제 콘솔 | PASS. `console.miy.works`에 관리자로 로그인해 확인했다. 작업 영역 높이는 데스크톱 914px→68px, 모바일(390px) 3264px→93px이고, 데스크톱에서 테스트 환경 설치가 486px에서 시작한다. 이력 30건을 펼쳐 버전·시각 표시와 전체 ID 복사를 확인했고 운영 영역 화면에는 이 영역이 없다. 브라우저 오류 0건. |

NOT_RUN: 격리 런타임 전체 회귀(`scripts/runtime-regression/run.py`)와 `check-static.sh scripts` 전체는 실행하지 않았다. 이 변경은 목록 조회 응답에 필드를 더할 뿐 배포·권한·위임 경로를 바꾸지 않는다. CLI 변경이 없어 macOS·Windows CLI 릴리스 후보 검사도 실행하지 않았다. 운영 자료에 진행 중이거나 실패한 작업이 없어 그 표시는 모의 API 브라우저 시험으로만 확인했다. schema와 데이터를 바꾸지 않아 변경 전 DB 백업은 만들지 않았다.

## 복구

호스트 비공개 배포 기록은 `/srv/miy-prod/evidence/dev-jobs-list.raLpm9MN`에 있다. 이전 코어 실행 파일과 진입 문서, 양쪽 해시를 보존했다. 복구는 코어·워커를 다시 시작하고, 추가한 정적 자산 5개는 남긴다.

```bash
python3 -B /srv/miy-prod/evidence/dev-jobs-list.raLpm9MN/deploy.py rollback
```
