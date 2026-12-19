# 업무 포털 관리자 자료실 적용 기록

2026-12-19 18시 50분 KST에 [관리자 자료실](https://portal.miy.works/materials)을 miy.works 업무 포털에 반영했다. 소스는 `37b4e22`다. Core와 worker 0.28.1, schema 47을 유지했다. 실제 앱 배포, 사용자 권한 변경, 데이터베이스 마이그레이션, CLI·SDK·Codex 게시물 교체는 없었다. 별도 개발 중인 콘솔 승격 UI는 제외했다.

## 열람과 수집 범위

- 상단 **자료실**, 명령 검색, 앱 안의 계정 메뉴에서 열 수 있다. 상세 주소로 접속하면 로그인 후 해당 자료로 돌아온다. 목록에서 한글 초성·주제·형식을 검색하고 카드와 목록을 전환한다.
- [운영 배포 체험](https://portal.miy.works/materials/promotion-demo), [앱 100개와 넓은 화면](https://portal.miy.works/materials/portal-v2), [처음 만든 포털 시안](https://portal.miy.works/materials/portal-prototype)은 예시 데이터를 쓰는 오프라인 HTML이다. 첫 체험의 완료 표시는 실제 업무 앱의 승격 이력이 아니다.
- 301개 파일에서 동일 바이트 7개를 합쳐 총 294건을 수록했다. HTML 3개, 이미지 181장, PDF 5개 30쪽, Markdown 24개, TXT 2개, CSV 5개, JSON 74개다. 검증 자료에는 개편 이전 화면과 제안 시안, 지난 기술 기록도 포함한다. 현재 구현 상태와 구분하도록 주제와 관찰 조건을 표시했다.
- 원본과 미리보기 327개 객체는 `/srv/miy-prod/portal-materials`에서 제공한다. 원본을 정적 웹 디렉터리에 넣지 않았다. 매 요청에서 활성 관리자 권한을 확인하고 SHA-256을 검증한다. 다른 브라우저 용도와 CLI, 위임, 미리보기 세션은 거부한다. [권한 계약](../CORE-PERMISSIONS.md#확정-권한-행렬)과 [운영자 안내](../PORTAL-MATERIALS.md)를 참고한다.
- 기존 `/mnt/data`의 원본 67개는 대응하는 자료의 해시와 원래 이름의 복구본을 대조한 뒤 중복 사본만 정리했다. 압축본 3개와 체크섬 1개는 별도 보관했다. 압축본의 실행 로그와 체크섬은 열람 대상에서 제외했다. SSH 접속 기록과 CLI 설치 파일 6개는 원래 위치에 두었다. 문서 저장소와 과거 반영 기록의 원본은 유지했다.

## 검사 결과

| 검사 | 결과 |
| --- | --- |
| `cargo build --locked --release -p miy --bin miy`, `bash scripts/check-static.sh rust` | PASS. 포맷과 양쪽 기능 구성의 Clippy, 테스트 517건 통과. 기본 무시 12건은 이 수치에서 제외했다. |
| `pnpm install --lockfile-only --frozen-lockfile --offline --ignore-scripts`, `bash scripts/check-static.sh web` | PASS. 게시할 소스만 별도 출력 디렉터리에서 검사했다. 공용 UI 80, 포털 181, CLI 경험 23, 출처 경계 35, HTTP 1건 통과. HTTP 검사용 포트 18149가 사용 중이라 임시 검사본만 내부 인터페이스의 18549를 썼다. 별도 `MIY_MEASURE_TAB_COST=1`로 기본 제외된 유휴 탭 3건도 각각 300초 이상 실행해 PASS. |
| `node scripts/check-i18n.mjs`, `node scripts/check-hardcoded-colors.mjs`, `python3 scripts/test-portal-materials.py` | PASS. 준비 도구는 명시한 원본만 포함하며 중복, 잘못된 페이지·표지, 경로 이탈, 링크, 과대 파일, 기존 출력 덮어쓰기를 거부했다. |
| `scripts/check-static.sh`의 호스트에서 가능한 scripts 검사 | PASS. 스크립트 문법, API 호환, 토큰, CLI, 정책·정리 도구 등 Python 테스트 310건과 Node 검사. NOT_RUN. `scripts/check-server-config.py`는 이 설치에서 금지한 이전 검증 대상과 프록시 설정을 사용하므로 제외했다. 전체 scripts 명령의 통과로 집계하지 않았다. |
| `python3 scripts/runtime-regression/run.py` | PASS. 임시 테스트 데이터와 HTTP 리스너를 쓰는 저장소 회귀 168건 통과, 실패 0, 수량 불일치 0, 정리 종료 코드 0. 브라우저 경계 20건에 새 자료실 검사를 포함했다. 관리자 조회, 일반 사용자, 같은 세션에서 강등된 관리자, dev·콘솔, CLI, 비로그인 요청을 대조했다. 실제 사용자로 전환하지 않았다. |
| `pnpm exec playwright test`로 [전용 검사](../../tests/portal-materials.spec.ts) 실행 | PASS. 모의 세션에서 Chromium·Firefox·WebKit 각 5건. 세 엔진에서 실제 체험 3개를 열어 배포 완료와 초기화, 앱 100개·40개 탐색을 확인했다. WebKit은 Linux Playwright 엔진이다. macOS Safari 실기기는 NOT_RUN. |
| `python3 scripts/prepare-portal-materials.py`로 재구성, 해시 대조 | PASS. 294건을 다시 구성해 목록과 객체 전부가 일치했다. PDF 30쪽을 이미지로 렌더링했고 보고서와 화면을 검사한 후 목록을 확정했다. |
| `ui-rollout.py build / inspect / apply`의 서울 설치용 경로 사본 | PASS. 기존 색인과 정적 파일 134개, 서비스 바이너리를 보관하고 확인했다. 후보 108개가 브라우저 회귀 검사본과 모두 일치했다. 이전 탭용 자산을 유지하고 새 자산 12개를 추가한 뒤 색인을 교체했다. |
| HTTPS와 세션 | PASS. 세 출처에서 상태 응답과 공개 정적 파일 각 108개의 일치 여부를 확인했다. 업무 포털 비로그인 401, 로그인한 콘솔과 개발 포털 403. 관리자로 원본 294건, 표지 189건, PDF 30쪽을 받아 513건 전부의 해시, 형식과 캐시 차단을 대조했다. |
| 실제 포털 Chromium | PASS. 로그인 전 체험 주소로 진입해 SSO 후 복귀했다. 키보드 검색, 형식·주제 필터, 목록과 위치 복귀, PDF 이동·확대·넓게 보기, 보고서·표 검색과 다운로드를 확인했다. 자료 294건과 PDF 30쪽을 차례로 열었고 시연 중 프레임 외부 요청, 정적 파일 오류, 페이지 예외는 0건이었다. 1024·1280·1366·1440·1920px에서 가로 넘침이 없었다. 테스트 세션은 각각 로그아웃했다. |

## 실패와 재검사

- FAIL. 초기 문구 검사에서 동적으로 조합한 키와 기본 네임스페이스가 잘못 인식됐다. 네임스페이스와 키 표기를 고쳐 양 언어 검사 PASS.
- FAIL. 웹 검사 첫 실행은 공용 UI 검사 후 프로세스가 종료됐다. 남은 임시 미리보기만 종료하고 독립 프로세스로 다시 실행해 PASS. 초기 WebKit 실행은 임시 공유 라이브러리 경로 누락으로 실행 전 중단됐다. 임시 브라우저의 경로를 보완하고 같은 10건을 재실행해 PASS.
- FAIL. 서버 경계 시나리오 추가 직후 일부 검사에 기존 기대값 19가 남아 있었다. 이전 실행에서 자료실의 권한 검사는 통과했지만 경계 집계와 도구 자체 검사가 실패했다. 또 기존 재활성화 테스트 계정이 IdP의 UUID 형식과 달라 400을 받았고, 인증 검사 10건 중 잠금 중 기기 로그인 검사를 집계에 포함하지 않았다. 경계 수량을 20으로 통일하고 테스트용 ID와 인증 집계를 바로잡았다. 실제 사용자·인증 규칙은 변경하지 않았다. 검사 스크립트와 격리 회귀를 모두 다시 실행해 PASS.
- 미리보기 자동화 초안은 모듈 경로와 체험 링크 선택자를 수정했다. 완료는 고정 지연 후의 목록 상태 대신 체험의 완료 문구가 표시될 때까지 기다려 판정했다. 미리보기와 실제 포털에서 성공했다.

## 반영 및 복구

반영 기록은 `/srv/miy-prod/evidence/portal-materials-37b4e22-20261219T094520Z`에 있다. Core·worker의 교체 전후 해시, 두 실행 프로세스 확인, 웹 색인과 파일별 해시, 인증·열람 결과, 실행별 검사 요약을 보관한다. 자료 원본과 테스트 계정 정보는 Git에 포함하지 않는다.

- Core·worker 바이너리 SHA-256은 `5599e5168975d3a6379bea7440c72c5d463e6d91dfdb3d0a0159493905b37619`이다. 웹 색인은 `b64dce4faecbf9593f34c2a0d775889d0bbd4367898c64f3211296f332db6153`이다.
- 승인된 복구 시 기록 디렉터리의 `ui-rollout.py rollback --release-dir <기록 디렉터리> --live /projects/miy-v2/prod/web/platform/dist`를 실행 계정으로 수행한다. 이후 `core-backup/hashes.json`과 `core-backup/miy-server`를 대조하고 기존 바이너리를 같은 디렉터리에서 원자적으로 교체한 뒤 `miy-prod-serve`와 `miy-prod-worker`를 재시작한다. 이 반영 이후 다른 버전이 설치됐으면 해당 버전의 기록을 먼저 확인한다. DB 복원은 필요 없다.
- 자료집 최초 등록이므로 이전 카탈로그는 없다. 비공개 자료는 기록 디렉터리의 `prepared/selection.json`과 명명된 객체로 재구성할 수 있다. 기존 파일명의 대응 관계는 `original-records.json`, 원래 압축본은 `original-packs`에 보관했다. 원본과 카탈로그 객체는 하드링크를 공유하므로 내용을 직접 덮어쓰지 않는다.
