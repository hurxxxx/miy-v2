# 코딩 에이전트 실습과 탭 제목 반영 기록

2026-12-20 08시 58분 KST에 서울의 [업무 포털](https://portal.miy.works/materials)·관리 콘솔·개발 포털과 [웹 Codex](https://codex.miy.works/) 정적 화면을 교체했다. 소스는 프롬프트 과정 `18665b2`와 탭 제목 `e674ae5`다. 두 화면 모두 `e674ae5`에서 빌드했다. 별도 작업 중인 관리자 승격 화면은 포함하지 않았다.

## 사용자 흐름

- [첫 앱 만들기](../PORTAL-MATERIALS.md)의 기본 과정은 사용자 PC의 Codex와 Claude Code를 지원한다. 도구를 고르고 다섯 단계의 요청문을 복사한다. 사용자는 브라우저 승인과 프로젝트 신뢰, 구현 결과, 로컬 저장, 개발 배포 후 같은 데이터가 보이는지 직접 확인한다.
- [통합 설치](https://portal.miy.works/cli/install#agent-setup)와 [공통 요청문](../../web/platform/src/lib/agent-setup.ts)을 사용한다. 공개 설치 안내의 1~3절에 따라 에이전트가 필요할 때 기기 승인을 시작하도록 요청한다. 개인 인증이 있으면 재사용하고 앱 키에 맞는 개인용 등록까지 확인한다. 선택한 도구 이름은 연결을 입증하지 않는다.
- [개인용 프로젝트와 배포 읽기](../../crates/miy/src/materials/tutorial.rs)는 기존 서버를 그대로 사용한다. 정상 실행 중인 개발 배포의 등록 ID, 릴리스 ID, 커밋과 버전을 확인하고 개발 앱을 직접 연 뒤 마지막 요청문을 복사한다. 이 요청문은 운영 신청서 초안만 답변으로 받는다. 실제 신청 접수나 승격은 수행하지 않는다.
- [기존 수동 과정](https://portal.miy.works/materials?mode=manual)의 진행 기록과 [참고 자료 294건](https://portal.miy.works/materials?mode=all)을 유지했다. 관리자 권한을 확인한다.
- 탭 제목은 서버가 선택한 서비스와 현재 화면을 표시한다. 기본 서비스명은 MIY Portal, MIY Console, MIY Dev, MIY Codex다. 설치별 브랜드를 지정하면 MIY 위치에 반영한다. 웹 Codex는 대화나 파일 이름을 넣지 않는다.

## 검증

| 명령 또는 절차 | 결과 |
| --- | --- |
| `pnpm install --offline --frozen-lockfile`, `pnpm typecheck`, `node scripts/check-i18n.mjs`, `python3 scripts/check-cli-version.py` | PASS. 고정 의존성으로 타입, 번역 키, 게시 버전을 확인했다. |
| `pnpm exec playwright test --config scripts/runtime-regression/ui.config.ts portal-materials.spec.ts` | PASS. 기존 화면 11건과 프롬프트 3건. 모의 API로 정상 흐름, 브라우저 저장 거부, 단계 복귀, 권한 상실, 세션 만료, 등록 불일치, 배포 실패와 릴리스 변경을 검사했다. |
| `bash scripts/check-static.sh web` | PASS. 공용 UI 80건, 플랫폼 191건, 통합 설치 23건, 출처 경계 35건, HTTP 1건으로 총 330건. 호스트의 기존 18149 포트 사용을 유지하고, 임시 검사 작업본의 HTTP 시험만 브리지 18549 포트에서 실행했다. 검사 후 두 설정 파일이 원본과 일치했다. |
| `MIY_MEASURE_TAB_COST=1 pnpm exec playwright test --config scripts/runtime-regression/ui.config.ts panels.spec.ts --grep 'idle cost with' --fully-parallel --workers=3` | PASS. 기본 실행에서 건너뛴 3건을 별도로 확인했다. 1·5·10개의 모의 앱 프레임이 각각 5분 동안 유지됐다. 설치 목록 조회는 각각 100회였다. |
| 브라우저 추가 확인 | PASS. Chromium에서 1280×800, 1366×768과 영어 다크 모드 1440×900을 확인했다. 같은 웹 빌드에서 Playwright Firefox와 WebKit으로 각각 4건을 확인했다. WebKit은 Linux 빌드다. |
| `pnpm --filter @miy/codex-console build`, `node ops/codex-console/check-browser.mjs --fixtures-only`, `node ops/codex-console/check-browser.mjs` | PASS. 모의 상호작용 13건과 공개 로그인 진입 1건. 마지막 검사는 공개 콘솔과 IdP 주소를 지정했다. |
| 배포 파일과 공개 HTTPS | PASS. 포털 3개 출처별로 파일 108개씩 일치했다. 비로그인 실습·자료 목록은 업무 포털 401, 관리·개발 403이었다. Codex는 새 파일 5개를 추가하고 기존 파일을 보존했다. 이전 진입 파일 참조를 포함한 자산 363개와 미리보기 문서, 접근 제한을 확인했다. 두 웹 빌드는 각각 두 번 생성한 모든 파일이 일치했다. |
| 배포 후 Chromium 브라우저 | PASS. 공개 출처 4곳의 제목과 설치 안내, 실제 관리자 로그인, Codex·Claude Code 클립보드 일치, 수동 진도 분리, 자료 목록, 동일 계정의 개인 앱 등록, 닫힌 미리보기의 진행 제한을 확인했다. [기존 실습](portal-first-app-2026-12-19.md)에서 확인한 개발 배포로 이어서 진행했다. 새 탭의 앱 제목과 저장된 무선 마우스 신청 한 건과 수량 2, 개발 릴리스가 포함된 초안 요청문, 이전 릴리스의 복사 차단을 확인하고 시험 브라우저 세션을 종료했다. |

## 정적 확인

다음 명령은 최종 웹 소스와 이번 변경 문서만 포함한 작업본에서 PASS였다. 문서 링크 1,802개, 공용 UI 파일 57개, API 타입 69개, 테마 대비 항목 42개를 포함한다.

```bash
python3 scripts/check-doc-links.py
python3 scripts/test-portal-materials.py
python3 scripts/test-online-cli-install.py
python3 scripts/check-write-decisions.py
python3 scripts/test-write-decisions.py
node scripts/api-types.mjs --check
node scripts/build-ui-component.mjs --check
node scripts/test-sdk-transport.mjs
node scripts/check-token-copies.mjs
node scripts/check-i18n.mjs
node scripts/check-token-contrast.mjs
node scripts/check-hardcoded-colors.mjs
python3 scripts/check-api-compat.py
python3 scripts/test-api-compat.py
node --check ops/codex-console/check-browser.mjs
git diff --cached --check
```

## 첫 실패와 재검사

- FAIL 후 PASS. 공통 요청문에서 새 번역 키를 찾지 못해 번역 네임스페이스를 명시하고 다시 검사했다.
- FAIL 후 PASS. 탭 시험이 같은 URL에서 문서 이동 없이 서버 종류만 바꿨다. 각 출처를 새 문서에서 열도록 고친 뒤 대상 시험과 전체 검사를 통과했다.
- FAIL 후 PASS. 임시 WebKit 실행기가 별도 경로에 푼 시스템 라이브러리를 찾지 못했다. 임시 실행기의 라이브러리 경로만 보완해 Firefox·WebKit 8건을 다시 통과했다.
- FAIL 후 PASS. 후보 정적 파일을 브라우저에 연결한 사전 시험에서 SSO 리디렉션이 기존 공개 HTML을 사용해 개발 앱 이름 검사가 두 번 실패했다. 내려받은 HTML의 모듈을 구분해 후보를 다시 열었다. 배포 후에는 파일이나 응답을 대체하지 않고 같은 로그인·개발 앱 경로가 통과했다.

## 확인 범위

NOT_RUN. 이번 변경에서는 Codex·Claude Code 모델에 직접 프롬프트를 보내 앱을 새로 만들거나 추가 배포하지 않았다. 실제 도구의 프로젝트 MCP 인식과 로컬 저장·개발 배포는 [기존 실습 결과](portal-first-app-2026-12-19.md)에 있다. 이번 실제 브라우저 검사는 기존 개인 인증과 정상 개발 배포를 재사용했다. 새 요청문의 모델별 실행 결과, 네이티브 Windows·macOS 인수, 변경하지 않은 Rust·데이터베이스 재시험은 포함하지 않았다. 서울 서버의 Compose 사용 범위를 지키기 위해 기본 Compose 설정 검사를 포함하는 전체 스크립트 묶음은 제외하고 위 개별 검사를 실행했다. 운영 앱 변경, 정식 CLI 릴리스와 외부 신청은 실행하지 않았다.

## 복구

호스트 전용 근거는 `/srv/miy-prod/evidence/portal-console-agent-e674ae5-20261219T235215Z`에 있다. 정적 화면만 교체했고 Core, worker, 웹 Codex 게이트웨이, CLI, 데이터와 인증 설정은 유지했다. 플랫폼 파일 175개와 웹 Codex 파일 414개를 백업했다. 각 사본에서 적용과 복구를 검증했다.

| 대상 | 변경 전 진입 문서 SHA-256 | 변경 후 진입 문서 SHA-256 |
| --- | --- | --- |
| 플랫폼 | `f65df42b1183e60a6c5dccf42a6233e54841683ec3eba560a5b9851a6e677faf` | `9bf6ae97474ed818ddee38d7cffc501eac6fa73c64fdca4009c55188592ed3c6` |
| 웹 Codex | `e06f26c30248dbc75d5107a89ec2b8e766500d4930d0764c2a747656114d7599` | `536b68319b7166d239c39e6ac952dbf92c03f040227f284ce7e4d04aca9a4112` |

복구할 때는 현재 진입 문서가 이 배포와 일치하는지 먼저 확인한다. 서울 서버의 배포 기록에 있는 `RECOVERY.md`에 화면별 복구 절차가 있다. 새 버전의 탭이 참조하는 기존 정적 자산을 보존한다.
