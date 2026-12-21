# 시스템 관리자의 포털 앱 조회 검증

2026-12-20 UTC 착수 · [사용 순서](../RUNNING.md#시스템-관리자로-앱-자료-확인하기) · [권한 계약](../CORE-PERMISSIONS.md#관리자-조회) · [코어 구현](../../crates/miy/src/inspection.rs)

운영 승격을 마친 앱이 정상 실행 중이어도 사용 대상에 포함되지 않은 관리자의 포털에서 보이지 않았다. 일반 업무 권한으로 앱을 실행하면 화면을 여는 순간에도 읽음 상태나 작업 이력이 달라질 수 있다. 그래서 포털에서 실행 권한과 자료 조회 권한을 분리했다. 기존 설치의 자료와 저장 완료 파일을 확인할 수 있고 시스템 관리자가 본인에게 사용 권한을 추가할 필요가 없다.

## 조회 범위

| 경로 | 확인할 동작 |
| --- | --- |
| 시스템 관리자 본인이 로그인한 포털 | 현재 환경의 앱 목록·분류·고정에 반영한다. 일반 사용 권한이 없으면 관리자 조회로 들어간다. 있으면 업무 화면과 관리자 조회를 선택한다. |
| 사용자 전환·위임·CLI·앱 프레임·일반 사용자·배포 담당자 | 관리자 조회를 제공하지 않는다. 콘솔은 각 포털로 연결하며 대상 포털에서 다시 검사한다. |
| 업무 데이터 | 앱 설치·릴리스와 해당 DB의 실제 이름·계정을 검증한다. 표 목록과 일반 표는 실행 역할로 읽는다. 일반적인 행 보안이 적용된 표는 해당 설치에서 보유한 표 소유자 역할로 읽는다. 강제 정책, 실행 역할에 SELECT가 없는 표, 뷰, 제외 주석과 보호 항목은 직접 요청해도 열리지 않는다. |
| 파일과 감사 | 완료 파일은 같은 설치와 같은 출처에서만 전송한다. 서버가 현재 권한을 재확인하고 감사 기록을 확정한 뒤 응답한다. 조회 본문, 검색어와 파일명은 감사 대상 문자열에 포함하지 않는다. |

관리자 조회에는 수정·승인·삭제, 임의 SQL 입력, 원본 DB 접속과 사용자 전환이 없다. 목록은 한 번에 25개를 요청하고 긴 본문과 바이트는 나눠 읽는다. JSON 문서 전체를 검사할 수 없는 크기이거나 지원하지 않는 자료형이면 값을 생략한다. 일반 업무 앱의 내부 권한과 기존 개발 미리보기는 유지된다. 실제 업무 자료·식별자·인증 정보는 이 기록에 남기지 않는다.

## 개발·격리 검사 이력

실제 서비스 상태와 격리한 임시 작업 디렉터리를 썼다. Cargo와 pnpm은 실행 계정으로 구동했다. 다음은 시도 순서와 재검사 범위다.

| 결과 | 실행 항목과 관찰 |
| --- | --- |
| PASS | 변경 전 `cargo test --locked -p miy --no-run`과 기존 정책 단위 검사 10개. |
| FAIL → PASS | 첫 코어 단위 검사에서 응답 스키마와 브라우저 경로 검사 2개가 실패했다. `MIY_WRITE_API_SCHEMA=1 cargo test --locked -p miy api_contract::tests::committed_schema_matches_the_types`, `node scripts/api-types.mjs`로 계약을 갱신하고 조회 POST와 파일 GET의 정책을 검사했다. `python3 scripts/check-api-compat.py`에서 게시 계약 69개 타입의 호환성을 확인했다. |
| PASS | `bash scripts/check-static.sh rust`로 포맷·기본 및 클라이언트 전용 Clippy와 단위 검사를 실행했다. 첫 전체 통과 후 실제 설치의 행 단위 정책을 반영해 별도 재검사했다. |
| PASS | `python3 scripts/test-inspection.py`에서 실제 PostgreSQL과 HTTP, 시험용 인증 응답으로 동일 앱의 두 환경을 구분했다. 권한·세션·릴리스 변경, 대기 중 권한 회수, 열 숨김과 검색, JSON 보호, 따옴표가 있는 이름, 65,537자 본문, 파일 범위와 감사 실패를 확인했다. |
| FAIL → PASS | 행 단위 정책을 추가한 시험에서 Rust 문자열을 이동한 뒤 다시 참조해 컴파일에 실패했다. 바인딩을 수정하고 별도 트랜잭션 시작 함수에 맞게 `check-write-decisions.py`의 읽기 전용 항목을 갱신했다. 재검사에서 일반 사용자는 조회 전후 각각 1행, 관리자는 2행을 읽었다. 강제 정책 적용 후 같은 표에 대한 직접 요청도 거부했다. |
| PASS | `python3 scripts/check-development-database.py`로 개발 DB 로그인과 데이터 경계를 확인했다. |
| FAIL → PASS | `python3 scripts/check-server-builds.py --legacy-cli …`에 처음 지정한 0.29.0은 이 시험이 요구하는 버전과 달랐다. 기존 게시 파일의 해시를 확인하고 0.25.0으로 재실행하니 개발 정보 조회에서 400으로 실패했다. 변경 전 소스와 진단용 사본에서 같은 오류를 재현했다. 비어 있던 시험 릴리스에 유효한 manifest를 채워 17개 검사 묶음을 통과했다. 실제 업무 이미지 빌드는 이 검사에 포함되지 않는다. |
| FAIL → PASS | 기존 웹 검사 출력 경로의 소유자가 달라 Vite 빌드가 실패했다. 전용 사본과 `pnpm install --offline --frozen-lockfile`을 사용했다. 첫 스크립트 검사 사본에는 Git 메타데이터가 없어 문서 검사가 실패했다. 로컬 객체를 하드링크하지 않는 별도 복제본으로 재검사했다. |
| FAIL → PASS | 운영 승격 화면에서 권한 설명이 완료 후에만 보였다. 검토 단계에서도 표시하고 `bash scripts/check-static.sh web`의 80 + 235 + 23 + 35 + 1개를 통과했다. 이 실행은 5분씩 걸리는 성능 측정 3개를 생략했다. HTTP 시험은 기존 서비스와 포트가 겹쳐 임시 사본에서 전용 브리지 주소와 포트로 바꿨다. |
| PASS | Chromium에서 [관리자 조회](../../tests/inspection.spec.ts)와 [승격 검토](../../tests/production-releases.spec.ts)를 확인했다. 별도 axe-core 4.11.0 자동 검사에서 전체 앱·목록·상세·파일·업무 전환의 밝은 테마와 어두운 테마 10장면에 해당 규칙 위반이 발견되지 않았다. 수동 보조공학 인수를 포함하지 않는다. |
| FAIL (중단) → 재실행 | 키보드와 스타일 보완 후 첫 `MIY_MEASURE_TAB_COST=1 bash scripts/check-static.sh web` 실행이 플랫폼 시험 중 종료 코드 143으로 중단됐다. 해당 사본의 미리보기 프로세스를 정리하고 전체를 다시 시작했다. |
| FAIL → PASS | `python3 scripts/runtime-regression/run.py`의 첫 시험에서 제한적인 파일 생성 모드로 작성한 시험 이미지가 시작되지 않았다. 외부 접근이 차단된 임시 작업 디렉터리에서 이미지 파일에 기본 읽기 모드를 사용해 다시 실행했다. 이 검사는 자체 임시 PostgreSQL과 합성 앱에만 연결되며 기존 Compose 설치를 사용하지 않는다. 168개 관찰과 정리 검사를 통과했다. |
| PASS | CLI 전용 빌드로 `check-cli-output.py`, `check-cli-install.py`, `check-cli-build.py`, `check-cli-recovery.py`와 `node scripts/check-cli-guidance.mjs`를 실행했다. 0.29.0 프로젝트를 대상으로 SDK를 유지한 채 안내 파일과 프로젝트 MCP 지침 갱신을 확인했다. |

## 행 단위 정책 보완 후

- PASS. `bash scripts/check-static.sh rust`에서 기본 빌드 329 + 5개, 클라이언트 빌드 193 + 5개가 통과했다. 각 빌드의 명시적 별도 실행 대상은 각각 11개와 2개다. `python3 scripts/test-inspection.py`도 다시 통과했다.
- PASS. 개인 CLI의 출력·설치·빌드·복구·MCP·지침 갱신을 다시 검사했다. `cargo build --locked --release -p miy`로 서버를 빌드했다.
- PASS. `python3 scripts/check-doc-links.py`로 272개 문서의 상대 링크 1,865개를 확인했다. `scripts/check-static.sh scripts`에서 아래의 서버 설정 검사만 제외하고 모든 명령을 통과했다.

## 2026-12-21 UTC 배포와 실측

코어·워커, 포털·개발 포털·관리 콘솔과 개인 CLI의 소스는 `6ad7e4c20a69925e4a7e09dc5c33ea7053e309b0`이다. [게시 파일별 해시와 검사 결과](miy-works-0.29.1-2026-12-21.json)에 빌드 출처, 이전 버전 복구 자료의 위치와 각 검사의 범위를 기록했다. 실제 업무 자료는 기록하지 않았다.

| 결과 | 검사와 확인한 범위 |
| --- | --- |
| FAIL (중단) → PASS | 중단됐던 `MIY_MEASURE_TAB_COST=1 bash scripts/check-static.sh web`의 전체 재실행을 마쳤다. 80 + 238 + 23 + 35 + 1개로 총 377개가 통과했다. 앱 탭을 1개, 5개, 10개 열어 둔 상태로 각각 300초를 측정했다. |
| PASS | 행 보안 변경 후 `python3 scripts/runtime-regression/run.py`의 168개 관찰과 임시 자원 정리를 확인했다. `python3 scripts/check-development-database.py`와 `python3 scripts/check-server-builds.py --legacy-cli …`의 개발 DB 검사와 서버 빌드 회귀 검사 17개 묶음도 통과했다. |
| PASS | [네이티브 CLI 빌드](https://github.com/hurxxxx/miy-v2/actions/runs/50697763997)와 [Windows 설치기 빌드](https://github.com/hurxxxx/miy-v2/actions/runs/50699796366)의 소스와 산출물 해시를 대조했다. Windows Server 2022의 설치기 검사 24개가 통과했다. CLI와 설치기를 각각 두 번 준비해 같은 게시 파일을 재사용하는지도 확인했다. |
| PASS | `systemctl start miy-prod-online-backup.service`로 생성한 변경 전 백업의 코어 DB를 별도로 복원해 68개 표를 대조했다. 차이는 0건이었다. 다른 DB 덤프 48개는 복원 목록을 검사했다. 코어와 CLI 원본, 다운로드 인덱스, 웹 파일을 보존하고 별도 사본에서 복구 절차를 시험했다. |
| PASS | 진행 중인 작업이 없는 상태에서 `miy-prod-serve`와 `miy-prod-worker`를 재시작하고 정적 웹을 교체했다. 00:19:39 UTC에 적용을 기록했다. 두 프로세스의 실행 파일과 빌드 해시가 일치했다. `GET /api/health`는 정상이고 schema 47을 유지했다. 세 HTTPS 출처에서 각각 117개 파일의 해시와 총 22개 추가 화면 경로를 확인했다. |
| PASS | `python3 scripts/check-cli-downloads.py --origin https://portal.miy.works --expected-commit 6ad7e4c20a69925e4a7e09dc5c33ea7053e309b0`으로 CLI 5종과 터널 이미지 2종을 검증했다. Windows EXE·ZIP·체크섬과 PowerShell 안내도 대조했다. 포털의 설치 스크립트로 Linux에서 신규 설치, 0.29.0에서 갱신, 반복 설치와 PATH를 확인했다. |
| PASS | 실서버의 개인 CLI에 남아 있던 이전 버전 알림 캐시를 갱신하고 `miy --version`과 포털의 0.29.1을 대조했다. 임시 기존 프로젝트에서 `miy app setup`을 실행한 뒤 Codex·Claude Code 안내와 프로젝트 MCP의 `miy://guides/workflow`가 1.6.12를 사용하며 관리자 조회 도구를 제공하지 않는 것을 확인했다. 웹 Codex 전용 CLI 0.28.1은 그대로다. |
| PASS | 게시 이후 `python3 scripts/check-api-compat.py --refresh 0.29.1 6ad7e4c20a69925e4a7e09dc5c33ea7053e309b0`으로 게시 계약을 갱신했다. `check-api-compat.py`의 타입 69개, `check-cli-version.py --candidate`, `node scripts/api-types.mjs --check`, `test-cli-version.py` 8개, `test-api-compat.py` 12개, `check-write-decisions.py`와 `check-doc-links.py`가 통과했다. 최종 문서를 포함한 사본에서 호스트와 맞지 않는 서버 설정 검사 1개를 제외하고 `check-static.sh scripts`를 다시 통과했다. 272개 문서의 상대 링크 1,869개가 유효했다. |

### 관리자 본인 세션으로 확인한 결과

- PASS. 배포 전 Chromium으로 로그인해 [운영 전체 앱](https://portal.miy.works/environments/prod/library)에서 실행 중인 6개 중 5개가 보이고 사용 권한이 없는 대상이 빠지는 현상을 재현했다. 배포 후 같은 계정에서 **6개 모두** 보였다. 대상 앱의 이름을 클릭하거나 기존 앱 주소를 열면 조회 전용 화면으로 이동했다. 별도 사용 권한이 있는 앱에서도 방패 버튼으로 들어갈 수 있다.
- FAIL → PASS. 첫 개발 포털 검사는 설치 목록에 남아 있는 제거 이력도 모두 활성 설치라고 가정해 중단됐다. 제거된 16개에 조회 권한이 없고 다른 환경 항목도 없음을 별도로 검증하도록 고쳤다. [개발 전체 앱](https://dev.miy.works/environments/dev/library)에서 실행 중인 **12개 모두** 표시되고 각 타일에 관리자 조회 진입점이 있었다. 일반 업무 화면으로 돌아가는 링크도 확인했다.
- PASS. 실제 포털에서 운영 6개와 개발 12개 전체의 표 목록과 파일 목록을 열었다. 대상 앱은 두 환경에서 각각 14개 표 전체의 첫 페이지와 행 상세를 확인했다. 이 중 각 2개 표에는 소유자에게 강제하지 않는 행 단위 정책이 적용돼 있다. 다른 앱은 표가 있을 때 첫 표의 첫 페이지를 확인했다. 운영 19건, 개발 23건의 표 조회가 모두 성공했다. 모든 행과 파일 내용을 내려받는 검사는 하지 않았다.
- PASS. 관리자 조회에서 업무 앱 프레임 또는 업무 쓰기 요청은 0건이었다. 콘솔에서 대상 포털로 연결하는 링크와 [감사 기록](https://console.miy.works/admin/audit)의 관리자 조회 필터를 확인했다. 실서버에서 확인한 이벤트는 개요·표·행 상세·파일 목록이다. 긴 필드와 실제 다운로드 검사는 합성 자료로 수행했다. 각 포털과 관리 콘솔의 시험 세션은 로그아웃 후 인증이 거부됨을 확인했다.
- PASS. 배포 전후의 계정·그룹·직접 및 유효 권한, 앱 사용 중지 상태, 설치·릴리스·실행 컨테이너, DB 연결과 저장 완료 파일 목록을 대조했다. 변경이 없고 운영 6개, 개발 12개가 정상 상태였다. 관리자 조회 감사 이벤트가 추가됐다.

## 검사 범위 밖

- NOT_RUN. 이 호스트에서 사용할 수 없는 별도 Compose 프로젝트를 전제로 한 `scripts/check-server-config.py`, `stack-ui.sh`와 이전 서버의 코어 교체 도구는 실행하지 않는다. 설정 검사 하나를 제외한 `check-static.sh scripts`의 개별 명령을 임시 사본에서 검사한다.
- NOT_RUN. 실제 업무 앱의 재배포·승격이나 사용자별 권한·계정 변경, 실제 업무 자료 수정·삭제와 실서버 되돌리기는 이번 변경에 포함하지 않는다. 실사용자 PC에서의 Windows·macOS 인수와 GitHub 정식 릴리스도 별개다.
