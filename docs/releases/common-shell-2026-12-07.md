# 공식 앱에 독립적인 포털 복구와 앱 메뉴 검증

2026-12-07 소스 후보. 기준 커밋은 `5dd870e`이다. 공용 UI 2.1.0, CLI 0.28.0, SDK 번들 0.18.0을 검증한다. 기존 설치 앱은 각자의 메뉴와 컴포넌트 잠금을 유지한다.

| 검사 | 결과와 범위 |
| --- | --- |
| `git fetch origin main`과 `git rev-list --left-right --count HEAD...origin/main` | PASS. 로컬 기준과 추적 브랜치의 차이는 0/0이다. |
| `node scripts/build-ui-component.mjs --write`, `--check` | PASS. UI 2.1.0의 배포 후보 파일 57개가 유지보수 소스와 일치했다. |
| `cargo build --locked --bin miy`, `check-bundle-portability.py check` | PASS. CLI에 포함된 템플릿 파일 64개와 Git 체크아웃의 보호 파일·SQL·컴포넌트 57개를 확인했다. |
| 이전 번들에서 `miy app upgrade` | PASS. 기준 커밋의 보호 파일과 0.17.2 잠금으로 구성한 임시 프로젝트가 0.18.0으로 전환됐다. 앱이 직접 수정한 AppRoot의 바이트가 보존됐다. |
| 새 앱의 `miy app init`, `component sync`, `component check` | PASS. 앱이 loopback HTTP 레지스트리에서 UI 2.1.0을 받아 설치했다. 원본과 57개 파일 해시가 일치했다. |
| 새 앱의 `pnpm install --offline --frozen-lockfile`, `pnpm install --frozen-lockfile` | 첫 오프라인 설치 FAIL(로컬 캐시 누락), 잠금 파일을 사용한 일반 설치 PASS. |
| 새 앱의 `pnpm typecheck`, `pnpm build`, `pnpm build:preview`, Chromium | PASS. 데스크톱 메뉴·뒤로 가기, 모바일 항목 선택·닫기·메뉴 버튼으로 포커스 복귀를 확인했다. 미리보기 인증 문맥과 ping은 임시 서버를 사용했다. |
| 공용 UI Playwright | 개발 중 데스크톱 갤러리의 중첩 main과 미리보기 포인터 이탈 시나리오 FAIL. 수정 후 79건 PASS. 테스트는 설치 앱을 요구하지 않는다. |
| `scripts/check-static.sh rust` | 첫 실행은 프레임 소스의 rustfmt에서 FAIL. 포맷 적용 후 PASS. 최종 소스에서 기본 기능의 miy 테스트 275건, CLI 전용 구성 154건이 통과했다. |
| `python3 scripts/runtime-regression/run.py` | PASS. 일회용 PostgreSQL·Docker·Core 구성에서 10개 묶음 165건, 그중 프레임 19건을 통과했다. 실제 시작 문서의 marker와 같은 출처에서 자격증명 없이 읽은 `no-store` 응답이 일치했고 교차 출처 요청은 404였다. 종료 후 격리 자원 정리도 성공했다. |
| S12 Playwright 집중 검사 | 빈 설치에서 입력 보호·주소 유지, 포털/프레임 초기 진입 실패, 숨은 탭·패널의 입력, 원격 manifest 중단·404, 같은 빌드의 동적 CSS를 Chromium 7건으로 확인했다. |
| Vite 복구 플러그인 | 동일한 정적 HTML에서 빌드 식별자가 재현되고, CSS 자산만 다른 인덱스에서 식별자가 달라짐을 확인했다. |
| 전체 웹 재검증 도중의 UI 실패 | Dialog 바깥 클릭, 피드백 갤러리 표시와 읽기 전용 공유 화면에 타임아웃 3건이 발생했다. 세 사례를 각각 2회 반복하자 Dialog 1회만 다시 실패했다. 포인터 좌표를 실제 오버레이에 지정해 클릭 가능 상태부터 확인하도록 시험을 수정했고 Dialog 15회 반복 PASS. |
| `scripts/check-static.sh web` 및 구성별 재실행 | 1차 전체 PASS. 후속 수정본의 전체 실행은 위 UI 실패 뒤, 재실행에서 CLI 설치 화면의 Windows 명령 표시 5초 타임아웃 1건으로 FAIL. 최종 소스에서 전체 구성별 검사를 다시 확인했다. 공용 UI 79건, 포털·프레임 159건, CLI 17건, 출처 경계 27건, HTTP/IP 1건 PASS(합계 283). 5분간 유휴 자원을 측정하는 선택 검사 3건은 `MIY_MEASURE_TAB_COST` 미설정으로 NOT_RUN. 타입 검사와 별도 출력 경로의 빌드도 PASS. |
| `scripts/check-static.sh scripts` | PASS. UI 등록부, API·문서·설치 스크립트 및 격리 프록시 검사 포함. 작성 중 링크 검사 3건 FAIL 뒤 결과 문서 추가 후 PASS. |

앱 간 공개 인터페이스는 후속 설계다. 두 조직 제작 앱을 통한 실제 호출·전달·철회 인수는 구현 단계에 실행한다. [제안과 인수표](../DEVELOPMENT.md#조직-제작-앱-간-공개-인터페이스-후속-설계)

운영 배포·CLI 및 UI 게시·실서버 브라우저·Windows/macOS 실기 검사는 이번 소스 변경 범위 밖으로 `NOT_RUN`이다.
