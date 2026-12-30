# 홈 요약과 통합 검색에서 제거된 설치 제외

2026-12-30 10:54:24 UTC에 서울 코어와 워커를 변경했다. [서버 운영 안내](../SERVER-OPERATIONS.md#miyworks-호스트-2026-11-16)에서 현재 설치 상태를 확인할 수 있다.

## 변경과 반영

공식 메신저의 개발·운영 런타임을 제거하고 회사 사용을 중지했다. 공식 PLM은 설치 이력이 없는 상태에서 회사 사용을 중지했다. 공식 등록과 복구 원장은 유지했다. 실행 중인 공식 앱은 개발 6개와 운영 3개다.

개발 포털에서 관리자로 로그인해 확인했을 때 앱 목록과 최근 앱에는 메신저가 없었다. 홈 카드와 통합 검색 API에는 메신저가 빈 `unavailable` 항목으로 한 건씩 남아 있었다. 개발 미리보기 권한으로 조회할 수 있는 설치 중에서 이미 제거된 설치도 호출 대상에 포함했기 때문이다. 업무 포털에는 해당 항목이 없었다.

[홈 카드](../../crates/miy/src/home.rs)와 [검색](../../crates/miy/src/search.rs)은 설치 수 제한을 적용하기 전에 `runtime_status='removed'`인 설치를 제외한다. 중지된 설치의 `unavailable` 표시는 유지한다. [플랫폼 호출 권한](../CORE-PERMISSIONS.md)과 앱별 승인 내역은 그대로다.

| 항목 | 반영 상태 |
| --- | --- |
| 코어·워커 | 0.36.0, `602e19b7132b221e45773393dd73c765128d65f2`, schema 59 |
| 실행 파일 SHA-256 | `63cc5ea688ef5cfe05dc7e9a993df6b3a3b38623e9970445aeeb9ffd837231e4` |
| 포털 웹·개인 CLI·웹 Codex 전용 CLI | [12월 29일 게시본](miy-works-cli-official-0.36.0-2026-12-29.md) 유지 |
| 프레임·로그인 테마 | `c30d7d6` 유지 |

## 검증

- `bash scripts/check-static.sh rust`가 통과했다. 기본 구성 369건과 CLI 전용 구성 217건, 각 구성의 웹 Codex 검사 6건이 통과했다. `cargo test --release --locked -p miy --bin miy`에서는 369건이 통과했다. 각 구성의 중복 검사는 합산하지 않았다.
- `python3 ops/miy-works/test_database_archive.py -v`에서 격리 PostgreSQL을 이용한 보관·삭제·복원, 같은 키의 별도 등록 보존, 과거 명세 가져오기 3건이 통과했다.
- `python3 scripts/runtime-regression/run.py`로 격리 환경에서 169개 항목을 검증했다. [포털 경계 검사](../../crates/miy/src/browser_boundary_regression.rs)에는 사용 권한이 남아 있어도 제거된 설치의 카드와 검색 그룹을 반환하지 않는 사례를 추가했다. 테스트용 컨테이너, 네트워크와 이미지를 회수했고 기존 컨테이너의 ID와 실행 시작 시각이 같았다.
- 교체 전 코어 DB 73개 표의 복원본에서 새 실행 파일로 migration을 검증했다. schema 59를 유지했다. 운영 DB에는 migration을 실행하지 않았다. 서비스 중지·파일 교체·시작·검증 실패 시 복구 절차는 외부 명령을 대체한 모의 시험으로 확인했다.
- 배포 후 세 출처의 건강 상태와 실행 파일 해시를 대조했다. 포털 로그인 후 앱 목록·최근 앱·홈 카드·통합 검색에서 제거된 설치가 모두 제외됐으며 이전 설치에서 프레임 실행도 거부됐다. 릴리스와 파일, 승인 상태 및 남은 앱의 데이터를 대조했다. 서비스 교체 전 검사에서 실제 사용에 따른 두 DB의 변경을 감지해 첫 시도는 교체 전에 중단했다. 두 DB를 새로 백업해 격리 복원한 뒤 교체 직전과 직후를 비교했다. 자동으로 연장되는 협업 연결의 만료 시각을 제외한 데이터가 일치했다. 교체 시작부터 코어·워커 실행 파일과 건강 상태 확인까지 1.17초가 걸렸다.
- `node scripts/check-platform-connection.mjs --profile development`에서 게시 CLI와 서버 연결 18단계, MCP 프로세스·브라우저·세션 정리 7단계가 통과했다. CLI 입력 파일, API 74개 타입 호환성, 문서 링크도 확인했다.
- 새 CLI·웹 게시와 Windows 설치기 실기 검사는 이번 서버 조회 변경 범위에 없어 실행하지 않았다.

## 복구

직전 서버 파일은 `/srv/miy-backups/platform/app-cleanup-20261230T1005Z/miy-server.previous`에 보관했다. 이전 SHA-256은 `0d4701a103d8bcff947aa0e1e471c19e8c9b2d8d75b4ce1f90a89e4c1a4ae5ad`이다. 서버 운영자는 `/srv/miy-prod/evidence/app-cleanup-20261230T1005Z/RECOVERY.md`에서 대상과 해시, 진행 중인 작업, 이후 변경을 먼저 확인한다. 서버 파일 복구와 삭제된 앱의 복구는 각각 수행한다. 개별 앱 복구는 [서버 운영 안내](../SERVER-OPERATIONS.md)의 보관 원장을 따른다.
