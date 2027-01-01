# 문서 지도

- 정리일: 2026-12-30

먼저 PLAN의 [완료 요약](PLAN.md#완료한-작업)·[일부 구현](PLAN.md#일부-구현된-작업)·[남은 구현 순서](PLAN.md#다음-우선-작업)·[검증과 반영 대기](PLAN.md#검증과-반영-대기)를 확인한다. 제품 범위가 필요하면 [PRD](PRD.md)를 읽는다. 작업에 해당하는 아래 담당 문서만 추가로 읽는다. 플랫폼 개발 규칙은 [AGENTS.md](../AGENTS.md)를 따른다.

## 현재 기준

[CLI 0.37.0 설치·갱신](RUNNING.md#cli-업데이트와-mcp-갱신) · [업무 데이터 연결](BUSINESS-DATA.md) · [제거된 설치를 홈 카드·검색에서 제외](releases/miy-works-removed-installations-2026-12-30.md) · [플랫폼·CLI 0.37.0 배포와 검증](releases/miy-works-0.37.0-2027-01-02.md) · [CLI 0.37.0 게시 파일](releases/miy-works-0.37.0-2027-01-02.json) · [공식 앱 배포와 검증](releases/miy-works-cli-official-0.36.0-2026-12-29.md) · [Windows 설치](WINDOWS-ACCEPTANCE.md)

[마이크·카메라 사용](RUNNING.md#앱에서-마이크와-카메라-사용하기) · [관리자 실행·녹음 검증](releases/miy-works-portal-access-2026-12-22.md)

[OpenCode·Kilo·Cline 추가 검증](releases/miy-works-harness-2026-12-15.md)에서 실제 앱 개발, 운영 승격, 설치별 데이터 분리와 권한 회수 결과를 확인한다. [기존 인수 기록](releases/miy-works-platform-acceptance-2026-12-15.md)은 Codex·Claude Code·Pi·Hermes와 관리자 웹 Codex 시연을 다룬다.

| 질문·작업 | 담당 문서 | 이 문서가 관리하는 것 |
| --- | --- | --- |
| 무엇을 만들며 어디까지 제공하나 | [PRD](PRD.md) | 제품 요구·확정 원칙·제외/후속 범위 |
| 무엇을 끝냈고 다음에 무엇을 하나 | [PLAN](PLAN.md) | 전체 상태·유일한 작업 순서·남은 결정 |
| 변경 후 무엇을 검사하나 | [CHECKS](CHECKS.md) | 영역별 최소 명령·실행 환경·판정 범위 |
| 다른 앱과 데이터를 어떻게 공유하나 | [앱과 에이전트의 업무 데이터 연결](BUSINESS-DATA.md) | 제공·소비 앱의 책임, 권한과 단계별 지원 범위 |
| 포털·콘솔·로그인 경계 | [APP-BOUNDARIES](APP-BOUNDARIES.md) | 세 출처·세션·보안 범위·BV 인수 |
| 업무 앱 화면과 브리지 | [APP-FRAMES](APP-FRAMES.md) | 설치별 출처·프레임 인증·브리지·배치·FV 인수 |
| 관리자 콘솔에서 승인·계정 관리·운영 배포는 어떻게 하나 | [업무별 메뉴 찾기](RUNNING.md#관리자-콘솔에서-작업-찾기) · [운영 배포](RUNNING.md#관리-콘솔에서-업무-앱을-운영에-배포하기) | 개요와 작업 검색, 환경별 권한 검토, 검증 기록과 운영 승격, [배포 전후 검증](releases/miy-works-admin-console-2026-12-20.md) |
| 업무 포털 관리자 튜토리얼 | [PORTAL-MATERIALS](PORTAL-MATERIALS.md) | Codex·Claude Code 프롬프트와 수동 설정, 개발 배포 검증과 운영 신청서 초안, 참고 자료 찾기·교체 |
| 앱 접근·위임·공통 업무 ACL | [CORE-PERMISSIONS](CORE-PERMISSIONS.md) | 권한 행렬·현재 집행·앱 소유 ACL과 작은 첨부 계약 |
| 계정 발급·비밀번호 변경과 분실 | [ACCOUNTS](ACCOUNTS.md) | 초대·재설정 링크, 본인 비밀번호 변경, 로그인 서버 연동과 로그인 보호 |
| 공용 UI·SDK를 앱에 연결하는 방법 | [UI provider 안내](../packages/ui/README.md), [SDK 계약](../templates/rust-react/docs/CONTRACT.md), [대표 앱](../examples/common-work/README.md) | 선택기·공유·파일 provider, 앱 소유 ACL과 새 migration 사용법 |
| 앱·릴리스·데이터 개발 계약 | [DEVELOPMENT](DEVELOPMENT.md) | 앱 구현 계약과 명시적으로 구분한 장기 설계 |
| 포털·공용 UI·앱의 기능 범위는 무엇인가 | [공통 기능 목록](COMMON-FEATURE-SCOPE.md) | 작업 번호별 기능과 인수 기준 |
| 범용 기능을 어떤 앱·단계로 만들고 디자인을 어떻게 통일하나 | [COMMON-FEATURES-PLAN](COMMON-FEATURES-PLAN.md) | 범용 기능의 소유자·단계(D0·P1·M1~M13)·기본/공식 앱 범위·지금 없는 기반·파일 저장 방식, 통일 디자인 기준, 확정 결정과 함께 고칠 정본 목록. 순서와 상태는 PLAN |
| 사용자 검증에서 나온 공통 컴포넌트 후보 | [PLATFORM-COMPONENT-CANDIDATES](PLATFORM-COMPONENT-CANDIDATES.md) | 파일 전송 UI·파일 저장소·이름 기반 공유 대상 선택의 후보와 인수 기준. 착수 단계는 범용 기능 계획 M10 |
| miy v1에서 참고할 계약과 기존 적용 ID | [V1-ADOPTION](V1-ADOPTION.md) | V1 ID·채택/제외·권한/운영 교훈·UI 책임·부분 구현. 현재 이전 구현 이식 대상과 과거 UI-1~5 이력을 구분 |
| 자원·복구·새 서버의 완료 조건 | [CORE-HARDENING](CORE-HARDENING.md), [CAPACITY](CAPACITY.md) | 코어 안정화/종합 인수와 자원 예산·개별 제한 |
| 내장 AI 설계 | [AI](AI.md) | 공통 연결·Hermes·사용자별 세션·도구 승인. 개발 에이전트 인수와 구분 |
| 기술 선택 | [STACK](STACK.md) | 현재 선택과 선택 근거, 아직 구현되지 않은 기술 구분 |
| 사이트 브랜딩 | [에이전트 안내](../branding/AGENTS.md) · [설치 연결](SETUP.md#사이트-브랜딩) | 사이트별 폴더·로고·탭·로그인 화면·색상·미리보기·복원 |
| 빈 서버의 최초 설치와 최소 운영 | [SETUP](SETUP.md) | OS·DB/IdP·계정·TLS·Core/worker·웹/프레임·첫 앱·재접속·수동 백업/갱신의 순서 |
| 주소 선택·변경과 클라이언트 영향 | [SERVER-ADDRESSES](SERVER-ADDRESSES.md) | 도메인/IP·포트 설정, 세 화면의 역할, 후보 생성·기존 프레임 이전·재로그인 |
| CLI·로컬 개발·앱 배포 사용법 | [RUNNING](RUNNING.md) | CLI 설치·업데이트와 프로젝트 MCP 갱신, 네이티브 개발·DB 보존·원격 빌드·승격 |
| CLI 고장 신고·인증 저장소 진단 | [SUPPORT-REPORTS](SUPPORT-REPORTS.md) | 비로그인 접수, 로컬 재전송, 관리자 처리와 안전한 오류 정보 |
| 실제 서버와 반영·복구 | [SERVER-OPERATIONS](SERVER-OPERATIONS.md) | 주소·배포 소스·schema·실제 설정·반영 도구 |
| CLI 후보·게시·패키징 | [CLI-RELEASE](CLI-RELEASE.md) | 소스와 게시 버전·후보 검사·배포물·릴리스 절차 |
| Windows 설치·갱신·제거 인수 | [WINDOWS-ACCEPTANCE](WINDOWS-ACCEPTANCE.md) | 현재 후보·설치기 계약·사용자 수행 절차·NOT_RUN 범위 |

[인증·세션과 코딩 에이전트 운영 검토](reviews/AGENT-OPERATIONS-2026-12-25.md)에는 현행 측정 결과, 유사 플랫폼 비교, 권한 위임과 자동화 제안이 있다. 제안은 확정된 제품 계약과 구분한다.

이전 리뷰의 미해결 항목과 후속 인수 기준은 [PLAN의 이전 리뷰 후속 작업](PLAN.md#이전-리뷰-후속-작업)에서 찾는다.

아키텍처 도식의 위치는 [architecture 안내](architecture/README.md), 외부 사례·선택 근거는 [조사 자료](reference/RESEARCH.md)에서 찾는다. 참고 자료의 제안을 구현 완료나 새로운 작업 순서로 해석하지 않는다.

## 과거 기록과 증거

- [archive 목록](archive/README.md): 완료된 계획, 이전 CLI·Windows·독립 AI 인수, 기본 UI 이식, 누적 결과와 이전 도식.
- [releases](releases/): 실행별 소스·환경·명령·PASS/FAIL/NOT_RUN, 배포·복원 기록과 당시 도구 사본.
- 이전 리뷰 원문: [코어 준비](reviews/CORE-PLATFORM-READINESS-2026-11-13.md), [범용 기능 2차](reviews/COMMON-FEATURES-SECOND-REVIEW-2026-11-22.md), [범용 기능 전체](reviews/COMMON-FEATURES-FULL-REVIEW-2026-11-22.md), [최근 3일](reviews/RECENT-WORK-REVIEW-2026-11-23.md).

이전 경로를 가리키는 JSON의 source/file/hash 값은 실행 당시 출처이므로 그대로 둔다. 문서의 새 위치는 archive 목록과 [정리 기록](releases/docs-cleanup-2026-11-13.json)에서 찾는다. 구 문서의 실패·미실행 결과는 새 문서 정리나 후속 PASS로 지우지 않는다.

2026-11-14의 완료/잔여 통합·현재 상태 정정·운영 이력 분리는 [문서 통합 기록](releases/docs-consolidation-2026-11-14.json)에 있다. 업무 개발 지침·게시 컴포넌트·예제는 해당 버전의 계약으로 보존했다.

호스트별 적용 이력은 [서버 운영 안내](SERVER-OPERATIONS.md)에서 배포 기록으로 연결한다. 기능의 현재 상태와 남은 인수는 [PLAN](PLAN.md#검증과-반영-대기)에서 찾는다.

## 문서 작성 규칙

- 한 주제의 규범은 위 담당 문서 한 곳에 둔다. 새 변경은 그 문서를 갱신하고 다른 곳에는 필요한 연결만 남긴다.
- 상태·순서는 PLAN, 실제 서버 상태는 SERVER-OPERATIONS, CLI 게시 상태는 CLI-RELEASE가 관리한다. 설계·조사 완료, 일부 기반 구현, 실제 구현 중, 환경별 인수 대기를 구분한다. 문서 머리말마다 배포 버전·주소·이력을 복제하지 않는다.
- 빈 서버 설치 명령은 SETUP, 앱 개발 명령은 RUNNING, 검사 명령은 CHECKS, 실행 결과는 releases에 쓴다. 계획 문서를 날짜별 진행 로그로 늘리지 않는다.
- 구현·격리 검증·개발 서버 반영·CLI 게시·사용자 실기를 구분한다. 실행하지 않으면 NOT_RUN, 실행 후 실패는 FAIL이며 이전 PASS를 확대하지 않는다.
- 과거 문서는 archive로 옮기고 의미·증거는 보존한다. 관련 상대 링크·앵커를 함께 고치며, 리다이렉트 전용 문서를 새 정본처럼 늘리지 않는다.
- 게시 SDK·템플릿·컴포넌트 바이트와 적용된 migration은 문서 정리를 이유로 바꾸지 않는다. 비밀값은 어떤 문서·증거에도 넣지 않는다.
