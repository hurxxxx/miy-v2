# 프로젝트·업무 공통 기능 예제

이 예제는 공용 UI와 SDK로 프로젝트, 업무, 공유 권한과 첨부를 연결한다. 프로젝트와 업무의 관계, 개별 자원에 대한 권한은 앱 DB에서 관리한다. 예제 0.1.1을 확인한 개발 후보는 **CLI 0.36.0, 번들 0.24.0, Rust SDK 0.13.0, 공용 UI 2.1.2**다. [격리 시험 조건](../../docs/releases/enterprise-e2e-2026-12-28-remediation.md)에서 실제 사용한 연결 경로와 복원 범위를 확인할 수 있다.

## 새 프로젝트에 적용하기

MIY에 로그인하고 저장소 밖의 **빈 상위 폴더**에서 실행한다. `EXAMPLE`은 이 문서가 있는 폴더의 절대 경로다. 아래 명령은 새로 만든 `common-work`의 샘플 코드와 manifest를 교체한다. 기존 업무 앱이나 이미 적용한 SQL을 덮어쓰지 않는다.

```bash
set -e
: "${EXAMPLE:?examples/common-work 경로를 지정하세요}"
miy app init common-work --id common-work --name "프로젝트와 업무"
cp "$EXAMPLE/manifest.json" common-work/
cp -R "$EXAMPLE/src/." common-work/src/
cp -R "$EXAMPLE/web/src/." common-work/web/src/
cp "$EXAMPLE/migrations/0002_work.sql" "$EXAMPLE/migrations/0003_acl.sql" common-work/migrations/
cd common-work
./.miy-tools/miy component sync
./.miy-tools/miy component check
./.miy-tools/miy app check
```

생성한 SDK, 초기 SQL, 의존성과 컴포넌트 잠금 파일은 유지한다. 이 예제는 직접 선언한 Axum 라우터를 쓰며 manifest에 `apiContract`가 없다. 전체 검사 11개에 OpenAPI 생성 결과 대조는 포함되지 않는다. 새 앱에서 OpenAPI 생성과 타입 검증이 필요하면 생성한 프로젝트의 API 구조를 유지하고 업무 핸들러만 옮긴다.

등록과 배포는 [앱 개발 안내](../../docs/RUNNING.md)를 따른다. 개발 환경에서 디렉터리를 읽고 첨부를 사용하려면 관리자가 해당 설치의 `platform:directory:read`, `platform:files:read`, `platform:files:write`를 승인해야 한다. 앱 사용 권한과 자원 공유는 각각 부여한다.

## 권한과 복구

구성원 목록을 불러오지 못하고 `acl_directory_unavailable`(503)이 표시되면 앱 컨테이너에서 [업무 포털에 연결할 수 있는지](../../docs/SETUP.md) 확인한다. 연결을 복구한 뒤 다시 불러와 프로젝트와 업무가 남아 있는지 확인한다. 기존 앱을 재설치하거나 DB를 초기화할 필요는 없다.

프레임 호스트와 앱 모듈이 동일한 SDK를 각각 로드하면 오류 클래스의 생성자가 달라질 수 있다. `runtime.api`와 `runtime.fileApi`의 예외는 `@miy/sdk`의 `isApiError(error)`로 확인한 뒤 `kind`, `status`, `code`로 구분한다. 403은 권한 안내를 표시하고 작성 중인 값을 보존한다. 모호한 쓰기 오류는 결과를 확인하기 전까지 다시 제출하지 않는다.

소유자는 생성 시 정해지고 공유를 관리한다. 편집자는 업무·첨부를 변경하며 조회자는 읽기·다운로드만 한다. 앱은 모든 handler에서 현재 ACL을 확인하고, 목록은 ACL SQL로 먼저 필터링한다. 플랫폼 관리자도 앱 소유자로 취급하지 않는다. 업무 상태 규칙은 앱이 추가한다.

공유 변경은 revision과 requestId를 사용한다. 파일은 예약 의도를 앱 DB에 기록한 다음 Core에 예약하고, bytes 전송→앱 참조 커밋→Core attach 순서로 처리한다. 모르는 결과는 원래 ID로 조회한다. 프로젝트·업무 생성을 조회했을 때 서버에 만들어진 것이 없다고 확인되면 같은 ID로 다시 보내거나 요청을 취소할 수 있다. 같은 ID를 쓰므로 뒤늦게 도착한 첫 요청은 중복 생성 대신 충돌로 끝난다. 요청 ID는 공용 UI의 `requestId`로 만든다(HTTP 주소의 프레임에는 `crypto.randomUUID`가 없다). 참조가 커밋된 파일은 Core에 ready로 남아 있어도 취소하지 않는다. `FileTransferPanel`은 실제로 측정하지 않은 바이트 진행률을 표시하지 않는다. 세션 복구에는 사용자·설치·자원별 요청 ID와 표시 metadata만 저장하며 토큰과 파일 bytes는 넣지 않는다.

API metadata는 `/projects/{id}/files`, 바이너리는 앱 `/api/files/projects/{id}/{file}/content`를 사용한다. UI는 `runtime.fileApi`로 소유 앱만 호출한다. 10MiB 이하의 작은 첨부와 raster 미리보기가 범위이며 대형 CAD·재개 업로드·익명 공유는 지원하지 않는다.

`python3 scripts/check-common-work.py`는 저장소 루트에서 임시 앱·PostgreSQL·서명된 identity로 실제 업무 HTTP handler를 확인한다. Core directory/Storage는 이 앱 검사에서 로컬 fixture이고, 실제 Core 권한·저장 실증은 `scripts/runtime-regression/run.py`, SDK ACL SQL 실증은 `scripts/test-sdk-acl.py`가 담당한다. 브라우저는 공용 UI 검사 안의 대표 앱 fixture를 사용한다. 이 검사를 실제 OIDC·배포 프레임 전체 인수나 운영 반영으로 확대하지 않는다.

전체 구현 상태는 [PLAN](../../docs/PLAN.md), 권한·저장 계약은 [CORE-PERMISSIONS](../../docs/CORE-PERMISSIONS.md), 명령·결과는 [CHECKS](../../docs/CHECKS.md)와 [검증 기록](../../docs/releases/common-components-2026-11-14-validation.json), [리뷰 후속 기록](../../docs/releases/common-components-2026-11-15-review-fixes.json)을 따른다.
