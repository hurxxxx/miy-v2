# miy.works 앱 UUID와 개발 작업공간 검증

2026-12-01 개발 작업본에서 확인했다. 운영 재고 앱의 작업공간·인증·데이터는 수정하지 않았다.

| 검사 | 결과 | 확인한 동작 |
| --- | --- | --- |
| `python3 scripts/check-server-builds.py` | PASS | 격리 PostgreSQL과 실제 HTTP 코어에서 기존 승인 및 링크 이관, 두 사용자의 동명 앱 동시 등록, 서로 다른 DB와 lease, 읽기 전용 계획 자격, 명시적 재등록과 이전 요청 거부를 확인했다. 릴리스 전환 후에도 권한이 선택한 대상 UUID를 가리켰다. |
| `pnpm exec playwright test --config scripts/runtime-regression/ui.config.ts tests/console-features.spec.ts` | PASS | 모의 API를 사용하는 Chromium 검사 14개. 같은 이름의 두 앱 중 선택한 소유자의 UUID만 승인을 위해 전송했다. |
| `tests/platform-shell.spec.ts`의 기존 북마크 검사 | PASS | Chromium에서 같은 키를 가진 두 앱을 조회했다. 기존 깊은 링크가 원래 UUID와 쿼리·프래그먼트를 보존했고, 원본이 목록에서 사라지면 새 동명 앱으로 연결되지 않았다. |
| `cargo test --locked --workspace` | PASS | 별도 CLI 설정에서 Rust 테스트 274개가 통과했다. 전용 fixture가 필요한 9개는 기본 실행에서 제외되며 아래에 별도 실행한 범위를 기록한다. |
| `scripts/check-cli-build.py` 및 `scripts/check-cli-output.py` | PASS | Linux 0.26.0 실행 파일로 루프백 서버를 사용한 시나리오 각각 17개. 실제 프로젝트 MCP, UUID 바인딩, 다른 소유자의 빌드 거절과 잃어버린 로컬 영수증 복구를 확인했다. |
| `cargo test --no-default-features -p miy` | PASS | CLI 전용 Rust 검사 153개가 통과했다. SDK 0.17.1 프로젝트에서 보호 파일 확인, 소스 고정 및 명시적 0.17.2 업그레이드도 별도로 확인했다. |
| `python3 scripts/check-development-database.py` | PASS | 일회용 PostgreSQL과 실제 브라우저로 개발 DB 터널, 권한 회수, 프리뷰 소유자·부모 CLI 세션·lease 확인을 검증했다. |
| `node scripts/api-types.mjs --check` 및 `python3 scripts/test-api-compat.py` | PASS | Rust 스키마와 생성된 SDK 타입이 일치했고 호환성 검사기 테스트 12개가 통과했다. |
| `pnpm --filter @miy/platform exec tsc --noEmit` 및 격리 출력 디렉터리의 Vite 빌드 | PASS | 플랫폼 UI 타입 검사와 번들 생성을 확인했다. |
| `python3 ops/miy-works/test_database_archive.py -v` | PASS | 일회용 PostgreSQL에 아카이브 생성, 해시와 시험 복원, 실물 삭제, 원장 기반 복원, 별도 앱으로의 재연결 방지 및 같은 키의 다른 앱 보존을 확인했다. |
| 웹 Codex 호스티드 프리뷰 | PASS | 실제 격리 Docker 샌드박스에서 방 전용 Unix 소켓과 네이티브 HTTP 리스너를 연결했다. 게이트웨이 파일 다운로드·WebSocket, 소유자 로그인과 세션 회수, Codex 브라우저 시나리오 9개, 독립 Nginx 구성 문법을 검사했다. |
| SDK 0.17.1 기존 체크아웃 | PASS | 기존 CLI 0.25.0으로 만든 테스트 프로젝트를 HTTPS·UUID 프리뷰용으로 빌드했고 보호 소스의 원래 해시가 유지됐다. |
| 과거 DB 보관 명세 읽기 대조 | PASS | 운영의 현재 등록 자원 10개를 확인했고, 과거 두 명세의 덤프 9개 모두 실물 DB와 소유 관계를 대조했다. 현재 코어 자원과 충돌은 없었다. |
| 운영 배포, 이전 보관본 가져오기, 실제 사용자 구독을 통한 인수, macOS·Windows 설치기 게시 | NOT_RUN | 개발 작업본과 격리 환경을 검증했다. 실행 중인 코어, 다운로드 설치기, 웹 배포본과 운영 DB 원장은 이번 검증의 대상에 포함하지 않았다. |

검사 과정에서 새 CLI 명령의 검색 정책, 생성된 스키마, 기존 등록 테스트의 전역 키 가정, 개발 DB 상태의 직렬화, 정적 웹 fallback과 UUID API의 공존을 수정했다. 공식 앱 시험 데이터에는 검사 대상과 동일한 이름·역할의 일회용 실물 DB를 준비했다. 로컬 CLI 출력 검사는 별도의 빈 설정 디렉터리에서 실행했다. 아카이브 가져오기와 복구 절차는 [서버 운영 안내](../SERVER-OPERATIONS.md#miyworks-앱-데이터베이스-보관과-삭제)를 따른다.
