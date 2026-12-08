# 현재 플랫폼 서버 운영·연결 안내

## miy.works 호스트 (2026-11-16)

2026-12-07 서울 이전을 완료했다. 공개 트래픽과 데이터 쓰기는 서울 `miy-seoul`(`85.155.177.239`) 한 곳에서 처리한다. 싱가포르의 서비스와 HTTP·HTTPS 전달은 종료했다. 서버 관리에는 `ssh root@85.155.177.239`를 사용한다. [이전 완료 기록](releases/miy-works-seoul-cutover-2026-12-07.md)

`dwdcc.kr` 사내 호스트(현재 `portal.dwdcc.kr`, 이전 `v2.dwdcc.kr`)와 별도로 설치한 서버다. 지금은 플랫폼 한 벌을 실행하고, 실제 업무 운영 전에 플랫폼 자체의 dev를 분리하기로 했다. 아래 앱 개발 포털은 현재 플랫폼 내부의 앱 dev 환경이다. 이 호스트의 관리 작업에는 아래 서비스명과 경로를 사용한다.

| 항목 | 서울 서버 구성 |
| --- | --- |
| 서버 | `85.155.177.239`, Ubuntu 26.04.1 LTS, 3 vCPU, 약 12GiB RAM |
| 배포 소스 | 서울 Core·worker와 앱 프레임 `90496d8`, schema 47. 플랫폼 웹은 [탐색 메뉴 배포 기록](releases/miy-works-portal-rail-2026-12-08.json)의 `19fa35b`를 반영했다. 개인·웹 Codex CLI 0.28.0, SDK 번들 0.18.0, 공용 UI 2.1.0. 웹 Codex 실행기·화면 `0892d1d`, 앱 카탈로그 `5ade603`. [배포·복구 기록](releases/miy-works-0.28.0-2026-12-07.json) |
| 업무 포털 | `https://portal.miy.works` |
| 랜딩 | `https://miy.works`. 독립 저장소는 `/projects/miy-v2/miy-landing`이고 Nginx는 `/var/www/miy.works/current`에서 정적 파일을 제공한다. |
| 관리·CLI 승인·IdP | `https://console.miy.works` |
| 웹 Codex 개발 콘솔 | [codex.miy.works](https://codex.miy.works) · [접근·배포·복구 절차](CODEX-CONSOLE.md) |
| 내부 앱 개발 포털 | `https://dev.miy.works` |
| 설치별 앱 프레임 | `https://app-<32자리 키>.miy.works` |
| 서비스·계정 | `miy-prod-serve`, `miy-prod-worker`, OS 사용자 `miy` |
| 상태·바이너리 | `/srv/miy-prod`(0700), `/srv/miy-prod/bin/miy-server` |
| 통합 설치·HTTP MCP | [코딩 에이전트 연결](https://portal.miy.works/cli/install), [CLI 명령 문서](https://portal.miy.works/cli/install#cli-reference), [MCP 설치와 연결](https://portal.miy.works/cli/install#mcp-setup). HTTP MCP 주소는 `https://portal.miy.works/mcp`다. 포털 반영 기록은 `/srv/miy-prod/evidence/setup-guide.ePd3fCWb/portal-final.json`에 있다. |
| 에이전트 앱 개발 안내 | [코딩 에이전트가 읽는 공개 원문](https://portal.miy.works/api/v1/cli/agent-setup), [버전별 변경·적용 안내 JSON](https://portal.miy.works/api/v1/cli/release-notes), [Codex·Claude Code의 개별 앱 dev 게시 검증](releases/miy-works-agent-guide-2026-11-25.md) |
| 사용자 CLI | `/home/miy/.local/bin/miy` 0.28.0. `default` context → 업무 포털 |
| 계정 발급 | 공개 `/signup`에서 신청하고 콘솔 `/admin/users`의 **회원가입 신청**에서 승인·거절한다. 관리자가 일회용 링크를 직접 전달한다. 기존 초대·비밀번호 재설정도 같은 화면에서 제공한다. 로그인 서버 관리 호출은 loopback 18181, 서비스 클라이언트 `miy-accounts` |
| 백업 | 매일 03:30 KST 무중단 백업 1개, 수동 변경 전 무중단 백업 1개. 전체 중지 백업은 별도 복원 검증 후 교체 |
| DB·Keycloak | `miy-prod-postgres-1`, `miy-prod-keycloak-1`; loopback 15432, 18181 |
| Core 내부 포트 | 업무 18080, 콘솔 18081, 앱 개발 18082, 프레임 18083; 모두 loopback |
| Compose | `miy-prod-compose` wrapper; 프로젝트 `miy-prod`, 볼륨 `miy-prod_pgdata`, 네트워크 `miy-prod-app-runtime` |
| Nginx | `/etc/nginx/conf.d/miy-prod.conf`, 정적 파일은 `/projects/miy-v2/prod/web/platform/dist` |
| TLS | Let's Encrypt `*.miy.works`, `/etc/letsencrypt/live/miy.works/`, 만료 2027-02-14 |
| 개발·빌드 작업본 | `/projects/miy-v2/dev`. 별도 플랫폼 DB·서비스 없이 코드를 개발하고 배포물을 빌드한다 |

2026-12-08에 업무 포털·dev 포털·콘솔의 자동 로그인 확인을 반영했다. 실제 브라우저에서 처음 한 번 로그인한 뒤 세 주소의 보호된 페이지를 각각 새 탭으로 열어 로그인 양식 없이 원래 페이지에 도착하는 것을 확인했다. 비로그인 방문, 로그인 후 원래 화면 복귀, 로그아웃도 확인했다. 배포 해시·복구점·검증 결과는 `/srv/miy-prod/evidence/browser-sso.u0kjnYOc/deployment.json`에 있다.

2026-12-03 20:52 KST에 계정 비밀번호 최소 길이를 8자로 변경했다. 운영 코어의 초대·재설정 경로와 Keycloak `miy` realm에 적용했고, 운영 초대 API의 7자 거절과 새 일반 사용자의 포털 로그인을 확인했다. 복원 검증한 코어·로그인 DB 백업, 이전 실행 파일, 운영 확인 결과의 위치는 `/srv/miy-prod/evidence/account-password-minimum-f24xsi3q`에 기록했다.

업무 포털 첫 화면은 로그인한 계정의 업무공간을 조회한다. 직원은 운영 앱 목록으로 바로 들어가고, 테스트 앱 사용·앱 관리·Codex 접근 권한이 있으면 시작 화면이 열린다. 시작 화면은 최근 사용한 앱과 각 공간의 용도·주소를 보여 준다. 플랫폼 관리자는 콘솔의 사용자 관리로, 앱 관리자는 담당 환경의 관리 화면으로 이동한다. 개발 앱 사용 판정에는 그룹·전체 공개와 회사의 앱 중지 설정을 포함한다. 포털은 웹 Codex의 허용 목록과 등록된 데모 계정을 게이트웨이에 확인한다. 이 호스트에서 `miy-prod-serve`의 `MIY_CODEX_ORIGIN`은 `https://codex.miy.works`이며, 두 서비스의 `MIY_CODEX_LAUNCHER_PORT=18149`는 루프백 전용이다. 비공개 테스트 참가자에게는 업무 포털 주소를 안내한다.

사내 개인 CLI 0.27은 앱 첫 등록에서 개인용·공용을 묻는다. 콘솔의 dev 관리 화면이나 `miy job cancel JOB_ID`에서 내가 요청한 대기 중 dev 작업을 취소할 수 있다. HTTP MCP의 `cancel_dev_job`, `preview_dev_removal`, `remove_dev_deployment`도 현재 사용자 개발 권한을 확인한다. 배포를 내리면 dev DB를 유지한다.

사내 개인 CLI 0.25에서는 [CLI 개발 앱 등록](https://console.miy.works/cli/apps/new)에서 manifest ID와 이름에 개인용·공용을 선택한다. 같은 계정에서 `miy app register` 후 서버 빌드와 dev 배포를 진행한다. 웹 Codex는 새 작업공간에서 범위를 선택한다. HTTP MCP는 `register_dev_app`, `preview_dev_deployment`, `deploy_dev_build`, `get_dev_deployment`를 제공한다. 공용 dev 사용은 로그인한 활성 사용자에게 부여되며 실행 링크는 dev 포털의 앱 UUID를 사용한다.

2026-12-03 14:35 KST에 포털 실시간 알림 구독을 복구할 때 읽지 않은 개수를 다시 조회하는 코어와 워커를 배포했다. 운영에서 두 프로세스의 실행 파일 해시와 업무·관리·개발 포털의 상태 응답을 확인했다. 이전 바이너리와 배포 기록은 `/srv/miy-prod/evidence/portal-notifications-23ph7b9_`에 있다. 알림 구독 재연결은 [같은 커밋의 격리 PostgreSQL 검사](https://github.com/hurxxxx/miy-v2/actions/runs/46992588915)에서 검증했다.

2026-12-02 19:15 KST에 공식 앱 설치·업데이트 콘솔을 반영했다. SDK 0.17.2로 빌드한 공식 앱 7개의 테스트 릴리스를 인수하고 기존 운영 설치 4개를 갱신했다. 사이트별 버전·권한·복구점은 [공식 앱 반영 기록](releases/miy-works-official-apps-2026-12-02.md)에 있다.

2026-12-02 18:07 KST에 [PR #6](https://github.com/hurxxxx/miy-v2/pull/6)의 공식 앱 카탈로그와 환경별 설치 안내를 운영에 배포했다. PR 검사 7개가 통과했다. 운영 콘솔에서 API 응답을 대체한 브라우저 시나리오 5개를 실행했고, 업무·관리·개발 포털에서 실제 진입 문서와 자산 해시 및 상태 응답을 확인했다. 이력·이전 바이너리·웹 복구본은 `/srv/miy-prod/evidence/pr6-official-apps.K67MLyNV`, 복원 검증한 변경 전 백업은 `/srv/miy-backups/online/20261202T083957Z`에 있다.

2026-12-01에 앱 UUID, 웹 프리뷰 및 DB 보관 원장을 운영에 반영했다. 웹 컨트롤러와 개인 CLI의 인증·배포 경로는 [운영 배포 및 격리 검증](releases/miy-works-codex-isolation-2026-12-01.md)에 기록했다.

2026-12-01 KST부터 활성 사용자는 새 앱을 등록해 본인 앱의 dev 개발 권한을 바로 받는다. 기존 CLI와 Codex 콘솔에 같은 등록 정책을 적용한다. [운영 반영 및 검증 기록](releases/miy-works-self-service-dev-registration-2026-12-01.json)

2026-11-27 KST에 공유 코어·워커와 CLI를 0.25.0으로 올렸다. 버전 확인은 각 포털의 공개 설치 목록을 사용한다. [운영 배포 기록](releases/miy-works-cli-version-notice-2026-11-27-deployment.json)

2026-11-27 KST에 공유 플랫폼 0.24.0과 schema 41을 반영했다. 제보자는 원래 보관한 CLI 접수 기록으로 조치 결과를 조회한다. 백업 복원본과 운영에서 기존 기록을 확인했다. [운영 검증과 복구 기록](releases/miy-works-report-results-2026-11-27-deployment.json)

2026-11-26에 PLM 클라이언트가 보낸 12개 개선 사항을 공유 플랫폼 0.23.0에 반영했다. 운영 포털에서 한글·이모지를 포함한 32,000자 신고의 저장과 후속 신고 묶음을 확인했다. 배포 시점 PLM dev·prod는 0.1.5였다. [검증과 복구 기록](releases/miy-works-client-feedback-2026-11-26-deployment.json)

2026-11-26에 공유 코어와 워커를 schema 39로 올리고, 포털·CLI에서 버전별 릴리스 노트를 게시했다. PLM 0.1.4의 dev는 기존 책임자를 이관했고 prod는 `admin`을 최초 책임자로 지정했다. 본인 수락 경로는 업무 포털의 **PLM → 관리자 설정 → 운영 책임자 수락**이다. 이후 PLM에서 공동 책임자·후임과 품목 관리자를 지정한다. [운영 반영 기록](releases/miy-works-installation-stewards-2026-11-26-deployment.json) · [권한 정책](CORE-PERMISSIONS.md#설치별-앱-운영-책임자-지정과-복구)

`prod` 디렉터리의 Git HEAD와 Nginx가 제공하는 웹 배포물의 소스는 각각 확인한다. 배포 버전과 복구 경로는 아래 반영 기록을 따른다.

`miy.works` 루트와 위 서비스 도메인의 A 레코드는 서울 서버를 가리킨다. Docker는 Ubuntu 26.04용 공식 `resolute` 패키지를 사용한다.

```bash
systemctl status miy-prod-serve miy-prod-worker --no-pager
miy-prod-compose ps
curl --fail --silent --show-error https://portal.miy.works/api/health
curl --fail --silent --show-error https://console.miy.works/api/health
curl --fail --silent --show-error https://dev.miy.works/api/health
```

공통 주소 설정과 이전 절차는 [SERVER-ADDRESSES](SERVER-ADDRESSES.md)를 따른다. 2026-11-16에 위 역할별 주소로 실제 전환했다. `prod.miy.works`·`prod-console.miy.works`·`prod-dev.miy.works`의 첫 화면과 `/cli/install`은 각 새 주소로 302 안내하고, 옛 API·인증 경로는 410으로 종료한다. 프레임은 새 `app-<키>` 주소를 사용한다. 이 호스트에서는 `--service-prefix miy-prod`, `MIY_DATABASE_CONTAINER=miy-prod-postgres-1`과 기존 Compose wrapper를 사용한다. 현재 주소 입력은 `/srv/miy-prod/addresses.json`에 저장했다. 파일 변경 뒤 `bootstrap.py --state-dir /srv/miy-prod --addresses-file /srv/miy-prod/addresses.json --check`로 먼저 검사하고 후보 생성·이전 절차를 따른다. 파일 편집만으로 실행 중인 서비스가 바뀌지는 않는다.

상태 파일을 다루는 명령에는 `MIY_STATE_DIR=/srv/miy-prod`, 앱 DB 관리에는 `MIY_DATABASE_CONTAINER=miy-prod-postgres-1`을 지정한다. systemd drop-in에 DB 이름과 도구 PATH가 고정되어 있다. 기본 Compose 명령이나 이전 호스트 전용 `core-rollout.py`를 사용하지 않는다. 소스/설정 재생성 시 이 명시적 DB 이름과 Compose override를 유지한다.

Cargo·pnpm은 OS 사용자 `miy`로 실행한다. 검증 웹 빌드는 별도 outDir를 지정한다. 실제 화면을 바꾸려면 기존 정적 파일·서버 바이너리를 먼저 보관하고 사용자에게 요청받은 반영 범위에서 교체·재시작한다. 초기 설치는 빈 DB였으며 기존 서버의 데이터·계정·릴리스를 복사하지 않았다.

최초 설치 검사에서 `pilot-69697002` 앱을 서버 빌드·앱 dev 배포·HTTPS 프레임까지 확인한 뒤 중지했다. DB·앱 기록은 보존했다. 예시 계정 `developer`·`alice`·`bob`은 Core와 Keycloak 양쪽에서 비활성화했다.

주소 변경은 `/srv/miy-backups/prod-20261116T052653Z`의 전체 백업을 별도 PostgreSQL에 복원하고 프레임 이전 SQL을 리허설한 뒤 수행했다. 기존 프레임 주소는 예약을 남기고 연결만 해제했다. 당시 실행 중이던 `pilot-69697002`의 dev 설치는 같은 서버 빌드 이미지로 컨테이너를 재생성해 `MIY_CORE_ORIGIN`도 새 포털로 변경했으며, 설치·릴리스·DB ID와 스키마는 유지했다. Keycloak의 realm·사용자 subject·활성 상태·클라이언트 내부 ID와 비밀도 보존했다. 실제 OIDC·CLI device 승인·MCP OAuth/도구 호출·프레임 실행 검사는 [주소 전환 기록](releases/miy-works-address-move-2026-11-16.json)에 있다.

2026-11-24에 파일럿 인수 앱 3개의 dev 설치와 User test codex·claude의 dev·prod 설치를 제거하고 카탈로그 등록을 정리했다. 보존된 앱 DB 7개의 덤프와 첨부파일 4개의 복구본은 `/srv/miy-backups/retired-apps/20261124T070846Z`에 있다.

2026-11-25에 설치 검증용 `guide-codex-1125`와 `guide-claude-1125`의 dev 설치·카탈로그 등록·전용 런타임을 제거했다. 앱 DB 역할의 로그인을 차단했다. 복원을 검증한 DB 덤프, 소스, 릴리스 산출물과 이미지 보관 위치는 `/srv/miy-backups/retired-apps/20261125T064344Z`다.

서버 사용자 `miy`의 CLI `default` context는 새 포털로 변경했다. 외부 개발 PC는 자동 변경되지 않으므로 새 context를 등록하고 재로그인한다. 프로젝트 stdio MCP는 로컬 CLI context를 확인하고, 직접 HTTP MCP 연결은 새 URL로 재인증한다. 브라우저도 새 주소에서 다시 로그인한다.

```bash
miy context add portal --url https://portal.miy.works
miy --context portal auth login
```

첫 플랫폼 관리자는 `admin`이다. 초기 비밀번호는 비공개 `/srv/miy-prod/credentials.json`의 `admin` 항목, 내부 Keycloak 관리 비밀번호는 `identity_admin` 항목에만 보관한다. 값을 문서·대화·Git에 복사하지 않는다. 계정 관리 절차는 SETUP.md §8을 따르되 상태 경로와 내부 주소는 이 설치 값을 사용한다.

**무중단 백업.** `miy-prod-online-backup.timer`가 매일 18:30 UTC(03:30 KST, 최대 10분 지연)에 `miy-prod-online-backup-daily.service`를 실행한다. 변경 전 복구점은 `systemctl start miy-prod-online-backup.service` 또는 root의 `/usr/local/sbin/miy-prod-online-backup`으로 만든다. 두 종류는 같은 잠금을 사용하고 각각 최신 성공본 1개를 보관한다. 일일 백업을 실행해도 변경 전 복구점은 유지된다. 정책 전환 전에 만든 세대에는 종전의 14일 만료 기준을 적용한다. 백업에는 Core·로그인·앱 DB, 역할, 비공개 설정·키·서버 바이너리·프레임 런타임·앱 파일이 들어간다. Core DB를 격리 PostgreSQL에 복원해 테이블별 행 수를 확인한다. 새 세대를 게시한 뒤 남길 백업의 체크섬과 복원 결과를 확인하고 이전 세대를 정리한다. 운영자가 특정 시점을 고정하려면 해당 세대 디렉터리에 root 전용 `.keep` 파일을 둔다. 새 비공개 상태 아카이브는 `state.tar.zst`이며 `tar -tf state.tar.zst`로 확인한다. 기존 백업의 파일명은 `state.tar`다. 백업 경로는 `/srv/miy-backups/online/<UTC시각>`이며 root만 접근한다. 타이머 결과는 `journalctl -u miy-prod-online-backup-daily.service`로 확인한다. 같은 호스트의 복구점이므로 장비 장애 대비에는 외부 사본이 필요하다.

**빌드 캐시.** `miy-prod-storage-retention.timer`가 매시간 기본 Docker 빌더에서 6시간 동안 사용하지 않은 캐시를 정리한다. 여유 공간이 30GiB 미만이면 사용 가능한 모든 미사용 빌드 캐시가 대상이다. 같은 작업이 `miy` 계정으로 공식 앱 7개 작업본의 완료된 설치 임시 파일과 24시간 지난 Cargo 디버그 의존성 캐시를 정리한다. CLI 설치 잠금·복구 저널과 Cargo 빌드 잠금을 확인한다. 완료된 설치의 백업에 들어 있는 CLI 바이너리끼리는 실제 바이트·소유자·모드·확장 속성이 같을 때 하드링크로 공간을 공유한다. 영수증과 원본 설정 파일은 각 경로에 보관한다. 즉시 실행은 `systemctl start miy-prod-storage-retention.service`, 결과 확인은 `journalctl -u miy-prod-storage-retention.service`를 사용한다. 호스트에서 사용하는 스크립트와 unit 원본은 [miy.works 운영 파일](../ops/miy-works/)에 있다.

릴리스 검증용 빌드 디렉터리와 패키지 추출본은 임시 경로에 두고 검증이 끝나면 지운다. 배포 기록에는 버전·커밋·해시·검증 결과와 복구에 필요한 파일을 남긴다. 이미 게시한 불변 CLI 패키지는 커밋별 다운로드 경로를 기록해 다시 복사하는 공간을 줄인다.

`miy-prod-backup`의 복구 대기는 `server.json`의 현재 콘솔 주소를 읽는다. 백업은 앱을 CLI로 중지하고 개발 세션·작업·파일 업로드를 정리한 뒤 root에서 `miy-prod-backup`으로 만든다. 이 도구는 실행 중 앱/작업이 있으면 거부하고, Nginx·Core·worker·DB/IdP를 잠시 중지해 DB 볼륨·상태·정적 웹·이미지·소스·서비스 설정·TLS를 `/srv/miy-backups/prod-<UTC시각>`에 보관한 뒤 서비스를 다시 기동하고 격리 복원 검사를 자동 실행한다. 다른 운영자와 사용자의 변경도 먼저 중지한다.

중지 백업의 재개는 `--no-recreate`로 기존 DB 컨테이너를 그대로 다시 시작한다. DB 컨테이너가 재생성되면 설치별 네트워크(`miy-runtime-<설치 ID>`) 연결이 사라져 앱이 DB 이름을 찾지 못한다(2026-11-20 관찰). worker가 5초마다 실행 대상 앱의 네트워크에 DB를 다시 연결하고(`database_network_reattached` 로그), 앱 시작·재시작도 시작 전에 연결을 확인한다. 실행 중인 앱은 재시작 없이 다시 DB에 닿는다.

`miy-prod-verify-backup /srv/miy-backups/prod-<UTC시각>`은 해시를 확인하고 새 임시 볼륨·네트워크 없는 컨테이너에서 DB 사본을 열어 주요 개수를 비교한다. 성공하면 임시 DB 자원을 정리하고 검증된 최신 전체 백업 1개를 유지한다. 이 회전에 편입된 전체 백업만 대상이며, 정책 도입 전 주소 이전 복구본과 폐기 앱 복구 자료는 별도 보관한다. 실패 시 이전 검증본과 조사용 임시 자원을 보존한다. 이 검사와 같은 호스트의 백업만으로 별도 호스트 전체 복원·장비 장애 대비를 완료했다고 보지 않는다. 백업에는 비밀이 포함되므로 외부 보관은 암호화해서 수행한다.

TLS는 DNS TXT 수동 검증으로 발급했다. **DNS API 연동이 없으므로 자동 갱신되지 않는다.** 만료 전에 root로 아래 명령을 실행하고 표시된 새 TXT 값을 Spaceship에 등록한다. 기존 TXT 값을 재사용하지 않는다. DNS-01 갱신을 자동화하려면 별도 DNS API 인증 구성이 필요하다. 성공한 갱신 후 deploy hook이 `nginx -t`와 reload를 실행한다.

```bash
certbot certonly --manual --preferred-challenges dns --cert-name miy.works -d '*.miy.works'
nginx -t && systemctl reload nginx
```

설치·검증 결과는 `/srv/miy-prod/evidence`와 이 저장소의 `docs/releases/miy-works-setup-2026-11-16.json`에 기록한다. 2026-11-16에 CLI 0.11.0의 5개 OS/CPU 패키지와 Linux helper 2개를 CI 43865661806에서 검증하여 `/srv/miy-prod/cli-downloads`에 게시했다. [CLI 설치 안내](https://portal.miy.works/cli/install)는 curl/Bash와 PowerShell 한 줄 설치를 제공한다. Core의 `/api/v1/cli/install.sh`·`install.ps1`은 현재 `MIY_ORIGIN`과 immutable 패키지 해시로 생성된다. Core 바이너리와 웹을 함께 반영했고, 이전 바이너리·웹은 `/srv/miy-prod/evidence/online-cli-20261116/before`에 보관했다. DB·계정·주소 설정과 앱 런타임은 변경하지 않았다. 상세 출처·검사·미실행 범위는 [온라인 설치 반영 기록](releases/online-cli-2026-11-16-deployment.json)에 있다. Windows GUI EXE는 이 호스트에 게시하지 않았다.

2026-11-16 후속 반영으로 CLI 0.12.0의 5개 패키지·helper 2개와 Core/worker·관리 화면·schema 24를 게시했다([신고 기능 반영 기록](releases/support-reports-2026-11-16-deployment.json)). 당시 같은 설치 주소에서 0.12.0을 제공했다. 비로그인 신고는 DB에 저장되며 콘솔의 플랫폼 관리 → 고장 신고에서 관리한다. Core DB 백업의 44개 표·510개 행을 별도 PostgreSQL로 복원하고 23→24 migration을 확인했다. 이전 Core·웹·CLI index와 DB 백업은 `/srv/miy-prod/evidence/support-reports-20261116`에 있다. Core와 CLI catalog는 버전이 같아야 하므로 교체·복구 시 함께 반영한다. 이전 DB로 되돌려 신규 신고를 잃지 않도록 additive schema 24·신고 데이터는 보존한다. 계정·주소·기존 앱은 유지했고 공개 설치·신고 접수/처리·OIDC·CLI·MCP·기존 앱 프레임을 확인했다. 실제 Mac 자격증명 저장소 복구는 별도 확인이 남아 있다.

CLI 업데이트 안내 후속으로 Core·worker·웹과 CLI 0.12.1을 같은 소스 `fa0d48d`로 반영했다([반영 기록](releases/cli-updates-2026-11-16-deployment.json)). 당시 한 줄 설치 명령은 0.12.1을 제공했다. `/cli/install`의 기존 CLI 업데이트 절, CLI `describe --topic updates`, stdio MCP `get_cli_help`의 `updates` 주제, 인증된 HTTP MCP `get_cli_update_guide`가 같은 절차를 안내한다. 이전 Core·웹·전역 CLI·catalog는 `/srv/miy-prod/evidence/cli-updates-20261116/before`에 보관했다. schema 24와 SDK 0.11.0을 유지하며 DB migration·주소·계정·앱 런타임 변경은 없다. 복구 시 이전 Core와 CLI catalog를 함께 교체하고 웹 `index.html`을 복원한다.

**2026-11-20 동기화와 계정 발급.** 먼저 GitHub main과 같은 0.13.0으로 맞췄다([반영 기록](releases/miy-works-0.13.0-2026-11-20-deployment.json)). 중지 백업 `/srv/miy-backups/prod-20261120T071517Z`의 별도 복원과 Core DB의 24→25 및 공식 카탈로그 리허설 뒤 Core·worker·웹과 CI가 만든 CLI 0.13.0의 5개 패키지·helper 2개를 함께 반영하고 카탈로그의 네 제품을 등록했다. 한 줄 설치는 0.13.0을 제공한다. 이전 Core·웹·CLI index·전역 CLI는 `/srv/miy-prod/evidence/sync-0130-20261120/before`에 있다.

이어 계정 링크와 로그인 보호를 서버 전용 변경 `86f8c53`로 반영했다([반영 기록](releases/account-links-2026-11-20-deployment.json), [사용 계약](ACCOUNTS.md)). 버전은 0.13.0을 유지하고 게시 CLI는 `f8228e1` 그대로다. schema 26(`account_links`)을 추가했고 `credentials.json`에 서비스 클라이언트 비밀 하나, `runtime.env`에 `MIY_IDENTITY_ADMIN_URL`·`MIY_ACCOUNTS_SECRET`을 더했다. `configure-identity.py`로 기존 realm에 서비스 클라이언트 `miy-accounts`와 `manage-users` 역할, 로그인 잠금·비밀번호 정책(10자 이상)·한국어 로그인 화면, 성·이름 필수 해제를 적용했다. 기존 realm·사용자·클라이언트 ID와 비밀은 그대로다. 이전 Core·웹과 세 설정 파일은 `/srv/miy-prod/evidence/account-links-20261120/before`에 있다. 되돌릴 때는 Core·웹·세 설정 파일을 함께 복원한다. additive schema 26과 로그인 서버의 추가 설정은 남겨도 이전 Core가 동작한다.

**2026-11-21 0.14.0.** Core·worker와 CLI 5종·helper 2종을 `e5ee24f`로 함께 교체했다([반영 기록](releases/miy-works-0.14.0-2026-11-21-deployment.json)). CLI 동시 로그인 갱신 수정과 worker의 DB 네트워크 재연결이 들어 있고 schema·웹은 그대로다. 반영 전 무중단 백업은 `/srv/miy-backups/online/20261121T020314Z`, 이전 Core·CLI index·전역 CLI는 `/srv/miy-prod/evidence/release-0140-20261121/before`에 있다. 되돌릴 때는 Core 실행 파일과 CLI index를 함께 복원한다. 초대로 만든 개발자와 게시 CLI로 새 앱의 서버 빌드·dev 배포·프레임까지 다시 확인했다.

계정 관리의 기본 경로는 이제 콘솔이다. SSH의 Keycloak 내부 절차(SETUP §8)와 `miy-admin-password`는 콘솔을 쓸 수 없을 때의 복구 수단이다. 메일 서버는 연결하지 않았으므로 초대·재설정 주소는 관리자가 직접 전달한다.

**2026-11-21 비밀번호 재설정 복구.** Core·worker·웹 `99f91c1`과 schema 27을 반영했다. 백업 복원본에서 migration을 리허설했고, 실제 Keycloak에서 초대·비밀번호 재설정·이전 SSO 종료를 확인했다. 당시 복구 범위와 검사 결과는 [배포 기록](releases/miy-works-password-reset-recovery-2026-11-21-deployment.json)에 있다.

**2026-11-21 0.15.0·0.16.0.** 릴리스 소스 복구와 오프라인 하네스 안내를 순서대로 반영했다. 0.16.0(`a00f6cc`)은 SDK 0.11.0과 schema 27을 사용했다. 실행 파일·CLI 게시 파일의 복구 위치와 당시 검사 결과는 각 반영 기록에 있다. [0.15.0 반영 기록](releases/miy-works-0.15.0-2026-11-21-deployment.json) · [0.16.0 반영 기록](releases/miy-works-0.16.0-2026-11-21-deployment.json)

**2026-11-22~23 0.17.0.** 백업 복원본에서 schema 27→34와 카탈로그를 리허설한 뒤 공통 기능과 코어·웹·프레임 런타임을 반영했다. CLI 0.17.0·SDK 0.12.0과 공용 UI 2.0.1을 게시했다. 이어서 관리자 콘솔, 포털의 환경 표시, 에이전트 설정 안내를 반영하는 동안 게시 CLI의 소스는 `5fd2a55`로 유지했다. [0.17.0 배포와 후속 반영 기록](releases/miy-works-0.17.0-2026-11-22-deployment.json)

**2026-11-23 0.18.0.** 포털과 프레임 런타임을 먼저 반영했고 Core·worker, CLI 패키지 5종·helper 2종을 같은 출처로 갱신했다. 격리 복원을 확인한 백업과 배포 전 실행 파일·정적 진입 파일의 위치는 [배포 기록](releases/miy-works-0.18.0-2026-11-23-deployment.json)에 있다.

**2026-11-24 0.19.0.** Core·worker와 프레임 런타임에 공동편집용 바이너리 전송을 반영하고, 포털과 CLI를 같은 커밋에서 게시했다. 이어서 Core·worker가 이미지에서 명세·빌드 정보·마이그레이션·UI만 가져오도록 수정해 Node 변환기가 앱 컨테이너 안에서 실행되게 했다. Docs·화이트보드 0.2.0은 각각 dev에서 검증한 이미지로 prod에서 실행한다. 두 환경 모두 앱에 승인한 권한은 `platform:directory:read` 하나다. 포털에서 앱을 열려면 해당 앱의 prod 사용 권한이 필요하다. [배포·복원 기록](releases/miy-works-0.19.0-2026-11-24-deployment.json)

**2026-11-26 설치 권한.** schema 38부터 같은 설치에서 계속 요청하는 권한의 관리자 결정을 다음 릴리스에도 적용한다. PLM dev 프레임의 사용자 검색과 콘솔의 디렉터리 승인 표시를 확인했다. [반영 및 검증 기록](releases/miy-works-installation-consent-2026-11-26.json)

**2026-11-25 0.21.1.** Core·worker와 CLI를 갱신했다. 5개 CLI 패키지와 DB 터널 이미지 2종을 게시하고, 공유 포털의 설치 프로그램과 에이전트 안내문을 확인했다. [0.21.1 반영 기록](releases/miy-works-0.21.1-2026-11-25-deployment.json)

**2026-11-25 0.21.0.** 로컬 앱은 dev 포털에서 로그인한 브라우저 사용자의 신원으로 실행한다. 실제 포털에서 새 로그인·기존 세션 복귀·로그아웃을 확인했다. [0.21.0 반영 기록](releases/miy-works-0.21.0-2026-11-25-deployment.json)

**2026-11-25 0.20.1.** 복원한 운영 DB에서 schema 35→36을 검증한 후 Core·worker와 CLI 다섯 종, 연결 helper 두 종을 게시했다. 실제 서버 빌드가 공간 부족으로 대기한 뒤 같은 빌드 ID로 완료됐다. 이전 검증용 실행 파일의 압축 보관본과 복원 경로는 반영 기록에 있다. [0.20.1 운영 반영 기록](releases/miy-works-0.20.1-2026-11-25-deployment.json)

`app.release-source.v1`을 반영한 서버에서는 `MIY_ARTIFACTS` 아래 `.builds/sources/`를 Core DB와 함께 비공개로 백업한다. Core DB에는 릴리스와 빌드 영수증이 있고 아카이브 바이트는 이 디렉터리에 있다. 복원 후 [릴리스 소스 다운로드](RUNNING.md#릴리스-소스-다운로드와-복구)로 SHA-256을 확인한다. 현재 구현은 성공한 빌드의 소스도 보관한다. 릴리스로 연결되지 않은 아카이브의 자동 만료 정책은 후속 범위다.

---

## dwdcc.kr 사내 호스트 안내

이하의 주소·`.local`·서비스명·복구 절차는 `/projects/miy-v2`의 사내 호스트에 적용한다. 2026-11-17에 `v2` 계열에서 역할별 이름으로 옮겼으며 위 `miy.works` 서버와 별개다.

- 2026-11-18에 사내 서버·포털·CLI를 0.13.0으로 갱신했다. DNS·TLS·IdP는 2026-11-17의 역할별 주소 설정을 사용한다. [0.13.0 배포 기록](releases/dwdcc-0.13.0-2026-11-18-deployment.json) · [역할별 주소 반영](releases/dwdcc-role-addresses-2026-11-17-deployment.json) · [주소 파일 도입](releases/dwdcc-subdomains-2026-11-17-deployment.json)
- 역할: 현재 서버·복구·반영 절차. 전체 완료/진행/잔여와 착수 순서는 [PLAN](PLAN.md), CLI 후보·게시는 [CLI-RELEASE](CLI-RELEASE.md)가 관리한다.

이 프로젝트의 “운영” 주소는 아직 개발 서버다. 운영 반영은 이 서버의 변경분 배포를 뜻하며 제품 개발 완료나 정식 오픈 선언이 아니다. 이 checkout의 `.local`과 `web/platform/dist`는 실제 제공 상태이므로 검증 도구·빌드는 [AGENTS](../AGENTS.md)의 격리 경계를 지킨다.

현재 prod 포털·dev 포털·관리/로그인 콘솔은 같은 IP의 HTTPS 443을 공유하는 별도 호스트명이다. 업무 앱은 설치마다 `https://app-<키>.dwdcc.kr` 프레임에서 실행한다. 포털은 자기 환경 앱만 실행하고 콘솔은 관리·device CLI 승인·Keycloak을 제공한다. 세션 용도·Origin·CSRF를 서버가 확인하며 같은 사이트의 쿠키 간섭·프로세스 분리는 보장하지 않는다. 공개 서버를 사내 신뢰 범위로 자동 인정하지 않는다([경계 설계](APP-BOUNDARIES.md), [앱 프레임](APP-FRAMES.md)).

포털 내부 앱 이동은 같은 탭이고, 포털과 콘솔 간 링크는 새 탭으로 연다. 다른 환경의 포털에 들어온 앱 주소는 해당 환경 주소로 같은 탭에서 이동한다. 구 `https://v2.dwdcc.kr:9443`은 `https://console.dwdcc.kr`의 같은 경로로 바로 301 redirect한다. 나머지 옛 HTTPS `v2`·`v2-console`·`v2-dev`·`v2-app-*` 주소는 플랫폼 API 별칭으로 제공하지 않으며 기본 사이트의 410을 반환한다. 도메인 없는 배치는 [단일 IP·포트 프로필](APP-BOUNDARIES.md#배치-프로필-도메인권장과-포트-분리지원)을 따른다.

이전 날짜별 배포 수치·실패·복구 명령은 [정리 전 전체 운영 안내](archive/results/SERVER-OPERATIONS-2026-11-14.md)와 연결된 실행별 JSON에 보존했다. 아래 현재 상태와 복구 경로를 우선 사용하며 과거 PASS/NOT_RUN을 새 소스로 이월하지 않는다.

## 1. 서버 주소와 실행 구성

| 항목 | 현재 구성 |
| --- | --- |
| 대표 주소 | `https://portal.dwdcc.kr` |
| 업무 웹·API·CLI 설치/다운로드 | prod 포털인 대표 주소, 호스트 Nginx에서 전달 |
| dev 업무 웹·API | `https://dev2.dwdcc.kr`, dev 앱 전용 포털. `dev.dwdcc.kr`의 기존 AI-DO와 별개 |
| 관리·CLI 승인·로그인 | `https://console.dwdcc.kr`, 같은 IP·443의 별도 호스트명(옛 `:9443`은 redirect 전용 사이트) |
| 플랫폼 API/worker | systemd `miy-v2-serve`, `miy-v2-worker` |
| 서버 실행 파일 | `/projects/miy-v2/.local/bin/miy-server` |
| 포털 Core 내부 주소 | `127.0.0.1:18180` |
| 콘솔 Core 내부 주소 | `127.0.0.1:18182` |
| dev 포털 Core 내부 주소 | `127.0.0.1:18183` |
| 프레임 Core·런타임 | `127.0.0.1:18184`, `.local/frame-runtime` |
| 앱 프레임 주소 | `https://app-{key}.dwdcc.kr` |
| IdP | `https://console.dwdcc.kr/identity/realms/miy`(realm `frontendUrl`), 내부 Keycloak `127.0.0.1:18181` |
| Keycloak 자원 | 컨테이너 RAM 2GiB, 추가 swap 0. JVM 초기 힙 1GiB·최대 약 1.4GiB([용량 기준](CAPACITY.md#인증-서버와-회귀-테스트의-현재-메모리-한도)) |
| PostgreSQL | 호스트 loopback `127.0.0.1:15432` |
| 상태·비밀 설정 | `/projects/miy-v2/.local/`, `server.json`, `runtime.env`, `credentials.json` |
| 직접 HTTP MCP | `https://portal.dwdcc.kr/mcp`, IdP OAuth 인증 |
| Nginx 사이트 파일 | `/etc/nginx/sites-available/v2.dwdcc.kr`와 기존 enabled symlink. 파일 이름은 유지하고 내용은 새 주소로 갱신 |

대표 주소는 `MIY_ORIGIN`, dev 포털은 `MIY_DEV_PORTAL_ORIGIN`, 콘솔은 `MIY_CONSOLE_ORIGIN`, 로그인 issuer는 `MIY_ISSUER`로 관리한다. Core의 고정 목적 listener는 `MIY_BIND_ADDR`·`MIY_DEV_PORTAL_BIND_ADDR`·`MIY_CONSOLE_BIND_ADDR`이며 `server.json`의 `origin`·`devPortalOrigin`·`consoleOrigin`과 `bind`·`devPortalBind`·`consoleBind`에 맞춘다. Keycloak은 세 출처의 정확한 callback/logout URI만 허용하고 issuer는 콘솔에 둔다. MCP resource/audience와 CLI context·설치 안내의 서버 주소는 prod 포털을 유지한다. API와 DB의 내부 포트는 사용자 PC의 CLI 설정에 입력하지 않는다. 비밀 설정 파일이나 그 전체 내용을 문서·채팅·Git에 복사하지 않는다.

### dwdcc.kr 주소 설정 정본

공개 주소 입력은 **`/projects/miy-v2/.local/addresses.json`** 한 파일에서 관리한다. 2026-11-17의 역할별 주소 전환에 반영했고 실행 중인 서버의 공개 주소 6개 필드와 일치한다. `appFramePorts`는 도메인 프로필이므로 `null`, `allowHttp`는 `false`다. 이후 설정 후보를 만들 때 [서버 주소 설정](SERVER-ADDRESSES.md)의 `--addresses-file`에 이 파일을 지정한다. Core가 이 파일을 실시간으로 읽지는 않으며 편집 후에는 후보 생성·비교·반영 절차가 필요하다. 일반 bootstrap을 운영 상태에 직접 재실행하지 않는다.

현재 이름은 **`portal.dwdcc.kr`·`console.dwdcc.kr`·`dev2.dwdcc.kr`·`app-{key}.dwdcc.kr`**이다. 기존 AI-DO가 사용하는 `dev.dwdcc.kr`은 유지하고 사용자 선택에 따라 앱 개발 포털을 `dev2`로 정했다. 활성 Nginx 설정 전체의 이름 충돌을 확인한 뒤 전환했다. `miy.works`의 주소·경로·서비스는 이 호스트에 복사하지 않는다.

Gabia 권한 NS 3곳에서 와일드카드 `*.dwdcc.kr`의 A는 `128.1.253.101`로 일치했고, 점검한 호스트에는 AAAA·CNAME이 없었다. TLS SAN은 `*.dwdcc.kr`·`dwdcc.kr`, 만료는 **2027-01-23 22:22:12 UTC**다. 인증서는 `/etc/lego/production/certificates/dwdcc.kr.crt`, 키는 같은 위치의 `.key`이며 비밀값을 출력하지 않는다. 이 확인은 발급/갱신 자동화 검증을 포함하지 않는다.

현 Nginx는 역할별 새 주소로 렌더링·반영했다. 변경 후보 비교는 현재 `server.json`을 새 비공개 폴더로 복사하고 `render-server-config.py --state-dir /projects/miy-v2/.local --settings-dir <후보 폴더>`에 **기존 바이너리·인증서·키·사용자**를 지정한다. 인증서 키의 접근 권한은 유지하고 필요 시 렌더러만 `sudo`로 실행한다. 생성된 systemd 파일을 불필요하게 설치하지 않는다.

주소 전환 전에 **`/projects/miy-v2/.local/address-move-20261117-dev2/backup`**에 10개 DB·설정을 백업하고, 별도 영역에서 164개 표의 복원 확인과 프레임 이전 리허설을 수행했다. 기존 사용자·클라이언트 식별자·비밀을 보존하면서 IdP와 설정을 갱신하고 활성 프레임 출처 5개를 새 패턴으로 옮겼다. 옛 프레임 출처는 재사용하지 않도록 예약을 남겼다. 새 세 출처의 health는 200이다. 브라우저·CLI·앱 연결과 외부 PC 인수는 [전환 기록](releases/dwdcc-role-addresses-2026-11-17-deployment.json)의 실행 범위대로 구분한다.

주소 전환 당시에는 서버·게시 CLI **0.10.0 `9133d70`**·schema **23**과 UI·프레임 바이트를 유지했다. 그 뒤 별도 [0.12.1 버전 반영](releases/dwdcc-0.12.1-2026-11-17-deployment.json)으로 서버·CLI·포털 UI와 schema 24를 갱신했다. 현행 버전은 아래 §3을 따른다. 주소를 되돌릴 때는 위 백업과 전환 기록을 기준으로 **설정·IdP·프레임 매핑·앱의 Core 연결 주소를 함께** 맞춘다. 과거 배포의 바이너리나 Nginx 백업만 복구하면 현재 주소 계약과 어긋날 수 있으므로 이전 rollback 명령을 그대로 실행하지 않는다.

Keycloak 한도는 현재 컨테이너의 Docker 설정과 저장소 `compose.yaml`에 반영했다([적용·검사 기록](releases/resource-usage-2026-11-12-validation.json)). 그 적용에서 코어·UI의 배포 소스와 schema는 바뀌지 않았다. 한도 변경은 사용자가 요청했을 때 해당 인증 컨테이너만 정지 → `docker update --memory 2g --memory-swap 2g` → 시작하며, 전체 Compose 재생성이나 realm 초기화를 하지 않는다. 실제 JVM PID는 cgroup의 Java 프로세스로 찾고 PID 1로 고정하지 않는다. 부족할 경우 정지 후 두 상한을 함께 4GiB로 임시 확대하고 인증·OOM 상태를 확인한다. 이 Docker에서 `docker update --memory 0 --memory-swap 0`은 기존 값을 유지하므로 상한 해제 명령으로 사용하지 않는다.

서버 상태는 다음 읽기 명령으로 확인한다.

```sh
systemctl status miy-v2-serve miy-v2-worker --no-pager
curl --fail --silent --show-error https://portal.dwdcc.kr/api/health
curl --fail --silent --show-error https://console.dwdcc.kr/api/health
curl --fail --silent --show-error https://dev2.dwdcc.kr/api/health
curl --fail --silent --show-error https://portal.dwdcc.kr/api/v1/capabilities
sudo nginx -t
```

사용자 접속·설치 안내에는 위 HTTPS 주소를 사용한다. Docker·두 MIY 서비스는 부팅 시 시작하도록 enabled 상태이며, 실제 PostgreSQL·Keycloak 컨테이너는 모두 `restart: unless-stopped`다. 2026-11-17 재부팅 뒤 기존 컨테이너의 `restart: no` 때문에 DB/IdP가 멈춰 있던 문제를 기존 컨테이너의 정책 변경·시작으로 복구했다([복구 기록](releases/dwdcc-reboot-recovery-2026-11-17.json)). 새 재부팅 검사는 수행하지 않았다. 재생성 시 저장소 `compose.yaml`의 정책과 실제 `docker inspect`를 함께 확인하며, 과거 주소 이전의 `.local/address-move-20261117-dev2/compose-keycloak-override.json`은 `restart: no`를 보존한 실행 이력이므로 현재 override로 재사용하지 않는다. 주소 전환 확인은 [2026-11-17 기록](releases/dwdcc-role-addresses-2026-11-17-deployment.json), 이전 작업본·서비스 확인은 [2026-11-14 기록](releases/worktree-sync-2026-11-14-validation.json)에서 각각 실행 범위를 확인한다.

### 앱 컨테이너의 네트워크

앱 컨테이너에서 밖으로 나가는 통신은 플랫폼이 제한하지 않는다([결정 8](PLAN.md#확정된-결정)). 차단이 필요하면 네트워크·호스트 방화벽에서 한다. 플랫폼 자체의 경계는 이 제한에 의존하지 않는다. Core listener(위 표의 `127.0.0.1` 주소), PostgreSQL 게시 포트와 앱 컨테이너 게시 포트가 모두 loopback에만 열려 있어 앱 컨테이너가 프록시를 거치지 않고 Core에 닿을 수 없다. PostgreSQL은 설치별 Docker 네트워크로 앱에 연결되며 앱은 자기 DB 역할만 받는다.

외곽 방화벽은 호스트 밖으로 나가는 통신만 본다. 앱 컨테이너에서 **같은 호스트의 다른 서비스**(모든 주소로 열린 포트)로 가는 통신은 호스트에서 막아야 한다. 실제 운영 서버는 다음 중 하나를 설치 조건으로 둔다.

- miy 전용 호스트로 두고 다른 서비스를 모든 주소로 열지 않는다.
- 호스트 방화벽에서 Docker bridge 대역이 호스트의 다른 포트로 들어오는 것을 막는다(프록시 443과 설치별 네트워크의 PostgreSQL은 허용).

현재 개발 호스트는 miy와 무관한 서비스 여러 개가 모든 주소로 열려 있고 위 규칙이 없다(2026-11-16 `ss -ltn` 확인). 개발 서버 범위에서 수용한 상태이며 운영 전환 때 위 조건을 적용한다.

## 2. 사용자 PC의 CLI와 MCP

Windows에서는 [설치 화면](https://portal.dwdcc.kr/cli/install)의 설치 파일을 사용하고 서버 주소에 `https://portal.dwdcc.kr`를 입력한다. 다른 OS도 같은 화면이 제공하는 해당 OS/CPU 배포물과 체크섬을 사용한다. 설치한 뒤 새 터미널에서 다음을 실행한다.

```sh
miy --version
miy context show
miy auth login
miy auth status
miy doctor --for operate
```

서버 주소를 등록하지 않았다면 `miy context init`으로 입력한다. 여러 서버를 사용한다면 명시적으로 추가·선택한다.

```sh
miy context add platform --url https://portal.dwdcc.kr
miy context use platform
miy --context platform auth login
```

기존 `v2.dwdcc.kr` context는 개발 PC에서 자동 변경되지 않는다. 위 새 주소로 context를 등록·선택한 뒤 다시 로그인한다. `platform`이 이미 등록되어 있다면 충돌하지 않는 새 이름을 쓰고 프로젝트의 연결도 확인한다. 서버 선택 순서는 `--context` → `MIY_CONTEXT` → 프로젝트 `.miy/context.json` → 전역 활성 context다. 프로젝트에 연결 이름이 있으면 `context use`로 바꾼 전역 기본값보다 우선한다. 프로젝트 설정에 적힌 연결 이름이 해당 PC에도 등록되어 있어야 한다.

Windows 설정 위치는 `%APPDATA%\miy\config.json`, Unix 기본 위치는 `~/.config/miy/config.json`이며 `XDG_CONFIG_HOME`과 `MIY_CONFIG_DIR`로 바꿀 수 있다. 서버 주소·CA 설정과 사용자 로그인 자격증명은 별도로 관리한다. 자격증명을 프로젝트나 AI 설정에 복사하지 않는다.

Codex·Claude의 생성된 프로젝트 MCP는 프로젝트의 `.miy-tools/miy[.exe] mcp`를 로컬 stdio로 실행한다. 이 프로세스가 CLI와 같은 context·사용자 세션으로 플랫폼의 계약·API·컴포넌트를 읽는다. 프로젝트 MCP 설정에 `/mcp` URL을 넣거나 별도의 토큰을 복사할 필요가 없다. 직접 HTTP MCP 연결은 **`https://portal.dwdcc.kr/mcp`**로 바꾸고 OAuth 연결을 다시 설정한다. resource/audience와 issuer(`https://console.dwdcc.kr/identity/realms/miy`)가 모두 바뀌었으므로 외부 클라이언트의 새 URL 발견·재인증이 필요하다. 해당 외부 클라이언트의 실제 전환 검증은 NOT_RUN이다.

## 3. 현재 배포 소스와 이 작업본의 차이

| 대상 | 현재 배포 소스·상태 | 근거 |
| --- | --- | --- |
| 서버·worker, 포털 UI | Core 0.13.0, `f8228e1c583264fab22cc9847d47e614212a5751` | 같은 commit의 필수 CI 3개 통과 후 서버 실행 파일과 포털 entry를 반영했다. [배포 기록](releases/dwdcc-0.13.0-2026-11-18-deployment.json) |
| 게시 CLI·Windows 설치기 | `f8228e1`, CLI 0.13.0 / SDK 번들 0.11.0 / Rust SDK 0.4.0 | CLI 5종과 DB helper 2종을 게시했다. Windows 설치기에는 같은 commit의 CLI가 들어 있다. [CLI 빌드](https://github.com/hurxxxx/miy-v2/actions/runs/44309765293) · [Windows 설치기 빌드](https://github.com/hurxxxx/miy-v2/actions/runs/44312595757) |
| 프레임 런타임 | `9133d700369c43b11abeee1738541e6abda5b4d6`에서 배포한 파일 17개 | `f8228e1`로 빌드한 entry와 자산 16개가 서빙 중인 파일과 바이트 단위로 일치했다. |
| 프록시·주소 | `portal`·`console`·`dev2`·`app-*`; 파일 전송 경로와 콘솔 차단 유지 | [주소 전환 기록](releases/dwdcc-role-addresses-2026-11-17-deployment.json). 버전 갱신에서 설정·IdP·Nginx 변경 없음 |
| 공용 UI 컴포넌트 | `ui` 1.0.1, 1.1.0(새 프로젝트 기본) | 기존 게시 바이트 보존 |
| core DB·공식 앱 카탈로그 | schema 25, 기본 제품 `planner`·`messenger`, 선택 제품 `pms`·`plm` | 실제 백업의 별도 복원본에서 `0025_official_apps.sql`과 카탈로그 동기화를 검증한 뒤 적용했다. 등록한 공식 제품은 4개이며 게시 버전과 공식 앱 설치는 각각 0개다. |

작업본과의 차이(미반영): 소스 카탈로그에 `docs`·`drive`·`whiteboard`·`board`가 추가됐다(2026-11-21). 이 서버 DB에는 동기화하지 않았고(NOT_RUN), 반영할 때 §7의 `--official-app-catalog`와 승인한 SHA-256을 준다. 이 서버의 core DB에는 네 ID와 겹치는 앱·등록 요청·권한이 없다(2026-11-21 읽기 전용 확인). [범용 기능 계획 §2.2](COMMON-FEATURES-PLAN.md#22-기본-제공-앱과-공식-업무-앱)

공식 앱 개발자는 검증된 릴리스 ID로 같은 이미지를 dev에 재배포할 수 있다. prod 승격이 실패하면 DB 상태를 기준으로 마지막 정상 버전을 복구하거나 관리 콘솔에 복구 필요 상태를 표시한다. 사용자는 포털에서 전역 CLI를 갱신한 뒤 각 프로젝트에서 `miy app setup`을 실행하고 에이전트를 다시 시작한다. [공식 앱 설치·갱신](RUNNING.md#공식-앱-공급과-설치) · [CLI 설치 화면](https://portal.dwdcc.kr/cli/install)

배포 전후 기존 앱 DB 8개와 설치 8개의 데이터를 대조했다. 컨테이너 8개 중 실행 5개·중지 3개의 상태가 같았고, 이전 게시 파일 26개의 바이트가 일치했다. 상세 해시와 대조 결과는 [0.13.0 반영 기록](releases/dwdcc-0.13.0-2026-11-18-deployment.json)에 있다.

**0.13.0 복구**에 사용하는 소스는 `.local/release-0130-20261118-source`다. 포털 화면만 되돌릴 때는 다음 명령으로 `.local/release-0130-20261118-ui/production-backup`의 이전 entry를 복구한다.

```sh
python3 .local/release-0130-20261118-source/scripts/ui-rollout.py rollback \
  --release-dir .local/release-0130-20261118-ui
```

코어는 이미 공식 제품 4개를 등록했으므로 0.12.1 실행 파일로의 단독 rollback을 `official_catalog_requires_compatible_core`로 거부한다. 장애 시 `.local/release-0130-20261118-core/deployment.json`과 `rollback/` 자료로 schema·카탈로그·CLI 게시 인덱스를 대조하고, 공식 릴리스 보호 기능을 지원하는 검증된 코어로 복구한다. 24→25 이전으로 데이터 복원이 필요하면 백업 이후 생성·변경된 데이터를 먼저 확인한다. 실제 사내 서버의 버전 rollback은 `NOT_RUN`이다. [코어 배포·복구 절차](#7-배포-도구)

## 4. 공유 개발 로그인과 운영 전환

현재 공개 서버의 **공유 개발 로그인은 꺼져 있다**. `MIY_DEV_LOGIN=0`·`sharedDevelopmentLogin=false`·`developmentLogin=false`이며 일반 OIDC로 로그인한다. 개발 계정을 선택해 관리 권한을 얻는 우회를 콘솔에 제공하지 않는다.

포털·dev 포털·콘솔은 목적별 세션을 사용한다. 브라우저 logout과 독립 CLI credential 회수는 별개이며 의심 device/legacy credential은 콘솔의 개인 CLI 목록에서 각각 회수한다. 기존 realm·사용자 sub·정상 CLI credential을 보존하는 전체 주소 변경은 [SERVER-ADDRESSES](SERVER-ADDRESSES.md#기존-설치의-주소-변경)와 현행 [전환 기록](releases/dwdcc-role-addresses-2026-11-17-deployment.json)을 따른다. 일반 bootstrap·configure-identity를 운영 `.local`에 임의로 다시 실행하지 않는다.

공개 접근 범위와 남은 credential/기기 점검은 [경계 설계](APP-BOUNDARIES.md#전환-전-임시-운영)와 [PLAN의 검증·결정 대기](PLAN.md#검증과-반영-대기)에서 추적한다. 일반 OIDC 성공이나 공유 개발 로그인 비활성화만으로 이 위험 검토를 완료 처리하지 않는다.

### 사용자 추가

실제 사용자는 두 단계로 추가한다. Core는 로그인 서버의 계정을 만들거나 읽지 않는다.

1. 로그인 서버: 서버 내부 Keycloak Admin API로 realm `miy`에 계정을 만들고 첫 로그인 때 바꿀 임시 암호를 정한다. [SETUP §8](SETUP.md#8-기동-확인과-첫-로그인)은 UUID 조회·암호 재설정·로그인 계정 중지도 다룬다. 생성한 UUID가 Core가 받는 subject이며 토큰·암호는 출력하지 않는다. 공개 프록시는 Keycloak master 관리 화면/API를 차단하므로 콘솔 `/identity`의 관리 화면을 안내하지 않는다.
2. Core: 관리자가 콘솔 **플랫폼 관리 → 사용자 계정**에서 그 ID와 표시 이름을 등록한다(`POST /api/v1/users`). 필요하면 `앱 개발 허용`·`관리자 지정`을 따로 바꾼다. 앱 사용·개발·배포 권한은 기존 권한 화면이나 `miy grant set`으로 부여한다.

등록하지 않은 계정의 로그인은 403이다. 사용을 막을 때는 로그인 서버가 아니라 Core의 `사용 중지`가 기준이다(세션·CLI·대기 작업 차단). 감사에는 `user.registered`·`user.admin.*`·`user.developer.*`·`user.renamed`가 남는다.

## 5. 실제 연결 확인

2026-11-18 사내 서버에서 포털·dev 포털·콘솔의 health, 공개 CLI 5종·DB helper 2종·Windows 설치기 EXE의 해시, 격리 경로에서 온라인 설치와 재설치를 확인했다. 게시 CLI로 OIDC 로그인·CLI·stdio MCP 연결 검사 22개가 통과했고 정리 실패는 0건이었다. 기존 앱 프레임은 prod 2개·dev 2개가 열렸다. [0.13.0 반영 인수](releases/dwdcc-0.13.0-2026-11-18-deployment.json)

Windows 설치기는 Windows Server CI에서 24개 검사를 통과했다. Windows 11 사용자 실기와 빈 서버 VM 인수는 사용자 검증 대기다. 신고 처리·HTTP MCP 업데이트 안내의 사내 인수는 0.12.1 기록에, 새 앱 생성·서버 빌드·dev 배포는 0.10.0 파일럿 기록에 있다. [Windows 인수 절차](WINDOWS-ACCEPTANCE.md) · [0.12.1 인수](releases/dwdcc-0.12.1-2026-11-17-deployment.json) · [0.10.0 파일럿](releases/pilot-0.10.0-2026-11-15-deployment.json)

검증할 CLI의 공개 checksum/provenance와 [CLI 릴리스](CLI-RELEASE.md)의 게시 출처를 먼저 대조하고 절대 경로를 전달한다. `pnpm` 의존성과 Chrome이 필요하며 출력 디렉터리는 새 경로여야 한다.

```sh
node scripts/check-platform-connection.mjs \
  --origin https://portal.dwdcc.kr \
  --cli /absolute/path/to/verified/miy \
  --credentials-file /projects/miy-v2/.local/credentials.json \
  --output /projects/miy-v2/.local/evidence/new-platform-connection-run
```

이 검사기는 비밀번호·쿠키·device code·토큰·원본 응답을 출력하지 않는다. 별도의 private CLI 설정과 브라우저 프로필로 실제 일반 OIDC 로그인을 한 번 시도하며, 프로젝트 파일은 출력 디렉터리에만 생성한다. 앱 등록·권한 변경·배포는 요청하지 않는다. 종료 시 자신이 만든 CLI·각 목적의 웹 세션만 로그아웃하고 MCP·브라우저 프로세스를 종료한다. 계정 전체 IdP 세션은 철회하지 않는다. 결과의 확인 항목·정리 실패와 소스·실행 환경을 기록하고 이전 실행의 개수를 새 검사 결과로 사용하지 않는다.

전체 다운로드만 확인하려면 아래 `CLI_CANDIDATE_40_HEX_COMMIT`을 릴리스 기록에서 확인한 현행 게시 소스로 바꾼다. 서버 자신의 안내만 믿지 않고 검증된 CI 후보의 출처와 대조한다.

```sh
python3 scripts/check-cli-downloads.py --origin https://portal.dwdcc.kr \
  --expected-commit CLI_CANDIDATE_40_HEX_COMMIT
```

`check-mcp.mjs`는 로컬 검증 계정의 전체 세션을 철회하므로 일반 플랫폼 연결 확인에 사용하지 않는다.

새 앱을 실제로 만들어 배포까지 확인할 때는 `check-pilot-flow.mjs`를 쓴다. 관리자·개발자가 일반 OIDC로 콘솔에 로그인해 CLI를 device 승인하고, 게시 CLI로 `app init` → `component sync` → 등록 → 관리자 승인 → 서버 빌드 → dev 배포 → dev 포털의 앱 프레임 표시까지 수행한다. **서버를 바꾼다:** 실행마다 `pilot-*` 앱 하나(등록·dev develop 권한·dev DB·릴리스·컨테이너)가 생기고, 정상 종료 때 앱을 중지한다(`--keep-running true`로 유지). 후속 검사기 v2는 배포 응답 유실 시 작업을 재제출하지 않고 appId/dev의 접수된 작업을 조회한다. 작업 종료를 확인한 뒤 중지를 요청하고, 끝내 상태를 확인할 수 없거나 중지하지 못하면 `cleanupFailures`를 기록해 실패로 끝낸다. 앱 행과 DB는 남는다. 검사 결과 v2의 `passes`는 고정 단계 `name`과 별도 `details`를 사용한다. 이 보완 검사기의 실서버 실행은 아직 `NOT_RUN`이며 위 8항목은 기존 v1 실행이다. `--publish-component DIR`을 주면 관리자가 그 공용 컴포넌트 버전을 먼저 게시한다.

```sh
node scripts/check-pilot-flow.mjs --origin https://portal.dwdcc.kr \
  --cli /absolute/path/to/verified/miy \
  --credentials-file /projects/miy-v2/.local/credentials.json \
  --output /projects/miy-v2/.local/evidence/new-pilot-flow-run
```

예시 계정 `developer`를 쓰지 않는 서버는 콘솔의 초대 링크로 `새 앱 등록 신청`을 허용한 개발자를 만들고 `--developer-username <그 아이디>`를 지정한다. 자격증명 파일의 `developer` 키에는 그 계정의 비밀번호를 넣는다. 이 방식이 베타 개발자가 실제로 거치는 경로와 같다.

`check-server-development-flow.mjs --run`은 앱 프레임 도입 전의 계약(포털 쿠키로 앱 업무 API 호출)으로 작성된 이전 전체 인수 도구이며 현행 서버에 맞게 갱신하지 않았다. Windows·macOS 사용자 PC, 직접 HTTP MCP 인증, 업무 앱 작성/승격·DB 보존은 해당 범위의 별도 인수로 기록한다.

## 6. 변경 전 최소 백업과 복원 확인

core DB를 바꾸는 반영(migration, 권한·그룹 데이터 변경) 전에는 그 범위를 백업하고, 별도 영역에 복원해 확인한다. 이는 [완료한 최소 데이터 보호](PLAN.md#완료한-작업) 범위이며, 역할·앱 DB·파일·키까지 포함하는 전체 백업 제품(코어 4차)과 구분한다.

```sh
python3 scripts/core-backup.py create --out .local/backups/core-$(date -u +%Y%m%dT%H%M%SZ)
python3 scripts/core-backup.py verify .local/backups/core-<시각> --migrate-with <반영할 서버 바이너리>
python3 scripts/check-db-connections.py
```

- `create`: 운영 `miy_core`를 서비스 중지 없이 읽기만 한다. 덤프와 테이블별 행 수를 같은 REPEATABLE READ 스냅샷에서 얻어 `manifest.json`에 기록한다. 덤프와 manifest는 0600, 폴더는 0700이다.
- `verify`: 라벨을 붙인 일회용 PostgreSQL(tmpfs)에 복원해 migration 버전과 모든 테이블 행 수를 대조한다. `--migrate-with`를 주면 반영할 바이너리의 core migration을 복원본에 먼저 적용해 리허설한다. 같은 명령에 `--official-app-catalog <파일>`을 추가하면 migration 전후의 기존 앱 레코드를 비교한 뒤 그 바이너리로 선택한 카탈로그를 가져와 제품·버전·일반 앱 보존을 확인한다. 소유 라벨과 전체 컨테이너 ID가 일치할 때만 지우고, 성공한 목록 조회로 부재를 확인해야 정리 완료로 보고한다. Docker 연결·조회 오류나 삭제 실패는 `FAIL`이며 `cleanupError`를 남긴다.
- 서비스를 멈춘 상태의 일관된 덤프가 필요한 실제 반영은 §7의 `core-rollout.py apply`가 코어를 멈춘 뒤 다시 백업하고, 별도 복원·migration 확인을 통과해야 설치한다.

`check-db-connections.py`는 공유 PostgreSQL의 최악의 연결 수(코어 풀·병렬 관리 연결·Keycloak 풀·설치 역할 한도·활성 개발 세션)를 사용 가능 연결과 비교한다. 현재 계산은 관리 연결 4개를 포함하며 [연결 예산](CAPACITY.md#연결-예산-현재-구현-2026-11-04)을 따른다. 이전 연결 예산 FAIL과 이후 반영·재검증은 [보관 이력](archive/results/SERVER-OPERATIONS-2026-11-14.md)에 남긴다.

새 코어는 앱 배포뿐 아니라 worker 시작 때도 기존 설치 역할 한도(runtime 6, migration 2)를 맞춘다. 코어가 생성하는 `miy_r_`·`miy_m_`와 32자리 소문자 16진수 ID 형식만 허용한다. 시작 시 적용이 실패하면 경고를 기록하고 다음 worker 시작 또는 해당 앱 배포 때 다시 적용한다. compose는 PostgreSQL `max_connections=400`, Keycloak `KC_DB_POOL_MAX_SIZE=10`을 설정한다(2026-11-22 소스 변경, 이전 200). 소스 변경만으로 기존 운영 설정이나 역할 한도가 바뀌지 않으므로 운영 반영 후 예산을 다시 측정한다. 이 서버의 PostgreSQL은 아직 200이다. 배포 도구(`core-rollout.py`)의 기대값 기본도 400이 되었으므로, 다음 코어 반영 때는 PostgreSQL 설정 변경과 재시작을 먼저 하거나 `--max-connections 200`을 명시한다([범용 기능 계획 M2](COMMON-FEATURES-PLAN.md#m2-플랫폼앱-연결과-알림)).

## 7. 배포 도구

같은 schema의 일반 서버·UI 반영은 저장소에서 계속 관리하는 두 도구로 한다. 2026-11-07의 schema19→20·설정·issuer 전환은 검증한 전용 조정 도구로 수행했으며 [배포 기록](releases/internal-minimum-security-2026-11-07-deployment.json)을 따른다. 현재 `core-rollout.py`에는 `WIDEN_ONLY`에 고정한 migration의 한 단계 확장 예외가 구현되어 있다. 임의 migration·설정·issuer를 한꺼번에 전환하는 일반 도구는 미구현이다. 반영할 commit의 별도 clean checkout에 있는 사본을 실행하며, `scripts/test-core-ops.py`가 같은 파일의 실패 경계를 모의 시험한다. 배포별 증거 디렉터리의 이전 도구(`core-0.7.0-linux`, `core-0.7.0-7d3c66a-linux`, `core-review-20261104-linux`)는 실행 당시 기록이므로 고치거나 다시 쓰지 않는다.

**서버 `scripts/core-rollout.py`**

- **범위:** 기본은 core migration 집합이 운영 DB와 같은 소스의 서버 바이너리 교체다. 다른 schema는 `migration_rollout_not_supported`·`source_schema_older_than_live`로 거부한다. `--widen-migration <번호>`는 [도구의 승인 목록](../scripts/core-rollout.py)에 있는 SQL 해시와 일치하고 현재 schema보다 정확히 한 단계 높을 때만 허용한다. 적용 전 실제 덤프를 별도 DB에 복원해 migration을 검사한다. rollback은 확장된 schema와 업무 데이터를 보존하며, 아래 호환성 검사를 통과한 이전 바이너리를 복구한다. 임의 migration이나 DB 하향 복구를 지원하는 기능은 아니다. PostgreSQL 연결 한도와 Keycloak 풀은 기대값(기본 200·10)과 같은지 확인만 하고 바꾸지 않는다. 일반 migration·설정 전환은 별도 구현·검증 과제다.
- **반영 전 검사:** 도구는 GitHub 실행 결과를 확인하지 않는다. push 자동 실행 workflow가 없으므로, 반영할 commit에서 [변경별 검사 지도](CHECKS.md)의 운영 반영 행에 있는 검사를 직접 실행하고 결과를 배포 기록에 남긴다. 공식 앱 보호는 실제 PostgreSQL을 쓰는 `check-server-builds.py`·`check-development-database.py`로, CLI 빌드 접수·복구는 `check-cli-build.py`로 검사한다.
- **`inspect`(기본):** 바꾸지 않고 `apply`의 사전 확인만 한다. 소스 commit·clean 상태, 실행 중인 도구와 소스 사본의 일치, 후보 해시·버전, 설치 파일과 serve·worker 실제 실행 파일의 해시, schema, 연결 설정·예산, health·게시 CLI 안내, 대기 작업 0, 앱 컨테이너를 확인한다. 공개 주소는 설치된 `.local/server.json`의 검증된 `origin`에서 읽는다. 실제 PostgreSQL·Keycloak이 실행 중이며 재시작 정책이 `unless-stopped`인지도 확인하고, 서비스의 `Id`·`Slice`·cgroup 경로와 cgroup v2의 읽기 가능 여부를 중지 전에 점검한다.
- **`apply`:** 같은 확인 후 코어를 멈추고 프로세스가 없음을 확인한 뒤 대기 작업을 다시 확인한다. 새 덤프를 일회용 PostgreSQL에 복원해 행 수와 후보의 migration(기본은 변경 없음, 위 확장 예외는 고정된 한 단계)을 확인해야 설치한다. 시작 후 health·게시 CLI 안내·실행 파일 해시·schema·주요 레코드 해시·앱 컨테이너·연결 예산을 확인한다.
- **실패 처리:** 후보 시작 전 실패도 실제 중지 및 이전 바이너리의 공식 제품 보호 검사를 통과해야 이전 바이너리를 다시 설치하고 코어를 시작한다(`ROLLED_BACK`). 중지 확인에 실패하면 `ROLLBACK_FAILED`로 수동 판단을 남기며, 잔류 프로세스를 강제 종료하거나 서비스를 시작하지 않는다. 시작 후 실패는 새로 받은 쓰기를 덮어쓰지 않도록 코어를 멈춘다(`POST_START_FAILED`). 운영자가 판단한 뒤 호환되는 이전 바이너리는 `rollback`으로 다시 설치·시작할 수 있다. 보관한 바이너리 해시가 다르거나 설치 파일이 이 반영의 것이 아니면 시작하지 않는다. 시작 직후 사용자의 정상 쓰기도 레코드 해시 비교를 실패시킬 수 있으므로 이용이 적은 시간에 반영한다.
- **`rollback` 유휴 검사:** 실행 중일 수 있는 서비스(`active`·`activating` 등)가 하나라도 있으면 중지 전에 대기·실행 작업을 검사한다. serve가 실패하고 worker만 살아 있는 경우도 포함하며, 중지 직후 다시 검사한다. 후자의 검사에서 작업이 발견되면 바이너리를 교체하지 않고 코어를 중지 상태로 남겨 수동 판단한다. 모든 서비스가 `inactive` 또는 `failed`여도 아래 PID·cgroup 검사로 실제 프로세스가 없음을 먼저 확인해야 유휴 검사를 생략할 수 있다. 이 경우에만 운영자가 평가한 복구 경로로 취급해 남은 작업을 이전 바이너리가 이어받는다.
- **중지 확인:** `systemctl stop` 뒤 모든 서비스가 `inactive` 또는 `failed`이고, `MainPID`·`ControlPID`가 모두 0이며 서비스 cgroup에 프로세스가 없음을 확인한다. `cgroup.events`의 `populated=0`은 하위 cgroup까지 포함한다. 확인 후 `failed`로 남은 unit만 `systemctl reset-failed`로 정리하고, 모든 서비스의 `inactive`와 PID·cgroup을 다시 확인한다. 시작 제한 횟수도 초기화되며 실패 내용은 journal에 남는다. 프로세스 잔류, 읽기 실패, 상태 판정 불가 시 배포·복구를 중단하고 바이너리 교체·서비스 시작을 진행하지 않는다.
- **중지 판정의 호스트 조건:** 이 도구는 cgroup v2와 `system.slice`의 고정 서비스 경로를 사용한다. systemd `Id`가 `<서비스명>.service`, `Slice`가 `system.slice`인지 확인하고, `ControlGroup`은 `/system.slice/<Id>` 또는 빈 값만 허용한다. 값이 비어도 `/sys/fs/cgroup/system.slice/<Id>`를 계속 검사한다. cgroup v2 표식과 부모 `system.slice`를 읽을 수 있고 해당 서비스 경로가 실제로 사라진 경우에만 빈 것으로 인정한다. cgroup v1·별도 slice·예상과 다른 경로·존재하는 cgroup의 events 누락 등은 안전하게 판정할 수 없으므로 거부한다.
- **기록:** 시도마다 `.local` 아래 새 `--release-dir`(0700)에 이전·후보 바이너리와 덤프(`rollback/`), 명령·종료 코드만 담은 `deployment.json`(0600)을 남긴다. 출력과 기록에 비밀값·행 내용을 넣지 않는다.
- **CLI 게시 동시 반영(`--cli-downloads DIR --cli-installers DIR`):** 설치 안내는 서버 자신의 버전과 같은 CLI만 제공하므로 버전 변경은 이 옵션 없이 거부한다. 두 입력은 stage 도구로 운영 다운로드 경로와 분리해 준비한다. 코어 중지 전에 별도 후보로 복사해 5개 CLI·2개 helper, 체크섬·provenance·설치기 내장 ZIP과 두 index의 연결을 해당 소스의 패키지 검사기로 확인한다. `inspect`의 임시 복사본은 정리하고, `apply`는 `rollback/cli-candidate/`에 고정한 파일·해시만 게시한다. 원본 staging이 이후 바뀌어도 새 바이트를 채택하지 않으며, 후보가 바뀌면 거부한다. `apply`·`rollback`은 기존 stage 도구와 같은 두 `.publish.lock`을 고정 순서로 잡아 검사·백업·게시·복구 확인을 마칠 때까지 유지한다. 다른 게시 작업이 있으면 서비스 변경 전에 `cli_publication_busy`로 거부한다. 기존 index를 `rollback/`에 백업하고, core 중지 중 새 commit 디렉터리를 추가한 뒤 두 index를 차례로 원자 교체한다. index는 교체 전 임시 파일의 해시까지 검사한다. 시작 후 새 설치 안내를 확인하며, 호환되는 바이너리로 복구할 때는 이전 index·바이너리·설치 안내를 함께 복구한다. 추가한 commit 디렉터리는 불변 기록으로 남긴다. 이 후보 고정·검증·잠금 보완은 [2026-11-14 검증](releases/cli-rollout-review-fixes-2026-11-14-validation.json) 후 [0.10.0 apply](releases/pilot-0.10.0-2026-11-15-deployment.json)에서 사용했다. 실제 rollback은 NOT_RUN이다.

```sh
python3 <checkout>/scripts/core-rollout.py inspect --source <checkout> --commit <commit> \
  --candidate <checkout>/target/release/miy --candidate-sha256 <후보> --installed-sha256 <현재>
python3 <checkout>/scripts/core-rollout.py apply <같은 인수> --release-dir .local/release-<commit>-<시도>
python3 <checkout>/scripts/core-rollout.py rollback --release-dir <같은 경로>
```

**공식 앱 카탈로그를 사용하는 서버(schema 25)**

1. 24→25 최초 배포의 `inspect`와 `apply`에 `--widen-migration 25`를 준다. 카탈로그 옵션을 생략하면 **대상 commit**의 `registry/apps/catalog.json`을 사용한다. 사이트가 별도 파일을 선택하면 두 명령에 같은 `--official-app-catalog /절대/경로/catalog.json`을 주고 `inspect`의 `officialCatalog`에서 경로·SHA-256·제품 수·버전 수를 대조한다. 이때 `apply`에는 `--official-app-catalog-sha256 <승인한 SHA-256>`도 필요하다. 파일 바이트가 달라지면 서비스 중지 전에 거부한다. 조직 앱만 두기로 한 사이트는 `{"schemaVersion":1,"apps":[]}`를 명시할 수 있다. 이후 이 호스트의 카탈로그 변경도 같은 schema의 `core-rollout.py apply`에 두 옵션을 다시 주어 배포 잠금 안에서 수행한다. 생략하면 비어 있는 목록을 포함해 기존 선택을 유지한다.
2. 도구는 schema 25 이상 후보의 `describe --command catalog-sync`에서 `officialReleaseProtectionVersion` 정수 1을 확인한다. `apply`는 서비스 중지 전에 선택 파일을 `rollback/official-app-catalog.json`에 고정한다. 중지한 DB의 스냅샷과 별도 복원본의 초기 레코드가 일치해야 한다. 복원본에서 실제 후보로 migration·카탈로그 가져오기를 시험하고, 조직 앱·사이트가 정한 공식 앱 표시 이름·기존 버전 출처를 보존하면서 승인한 기본 설치 정책·버전만 추가·갱신되는지 확인한다. 조직 앱 ID 충돌이나 기존 버전의 commit·아카이브 충돌은 이 시점에 거부한다.
3. 복원 검사를 통과한 뒤 도구가 정지된 서버에 해시를 확인한 후보를 설치하고, 같은 `.local/bin/miy-server`와 운영 상태 디렉터리로 migration과 `catalog-sync`를 실행한다. 서비스 시작 전후에 제품·버전·앱 레코드를 복원본의 기대 결과와 대조하고 기존 빌드·릴리스·권한 등 주요 업무 레코드와 앱 컨테이너도 확인한다. `deployment.json`의 `officialCatalogSynced`와 최종 `status: PASS`로 완료를 확인한다. 카탈로그에 제품을 등록하는 단계이며 실행 가능한 버전의 설치·승격은 [공식 앱 공급과 설치](RUNNING.md#공식-앱-공급과-설치)를 따른다.
4. 공식 제품이 한 개라도 있으면(사용 중지한 제품 포함) 수동 rollback과 시작 전 자동 복구 모두 이전 실행 파일에서 같은 보호 버전을 요구한다. 수동 rollback은 서비스 중지 전에 검사하고 중지 직후 재검사한다. 구 바이너리가 보호를 모르면 `official_catalog_requires_compatible_core`로 거부한다. 동기화 응답을 잃었거나 중지 중 제품이 추가되어 자동 복구까지 거부되면 코어를 멈춘 채 후보·덤프·실제 DB·CLI 게시 이력을 남긴다. 운영자는 기록의 후보 SHA-256·실제 schema·카탈로그·게시 CLI를 복원본과 비교하고 검증한 호환 바이너리로 복구한다. 데이터 복원이 필요하면 백업 이후 변경분을 먼저 평가한다. 사내 호스트의 24→25 전환 결과와 복구 자료는 [0.13.0 배포 기록](releases/dwdcc-0.13.0-2026-11-18-deployment.json)에 있다.

**웹 화면 `scripts/ui-rollout.py`**

- **`build`:** checkout이 `--commit`에 있고 빌드 입력(루트 `package.json`·lock·workspace·`tsconfig.json`, `packages/`, `web/platform/`)이 깨끗할 때만 `<release>/dist`에 빌드한다. `VITE_*` 환경 변수와 루트·`web/platform`의 `.env`, `.env.local`, `.env.production`, `.env.production.local`을 추적 여부와 관계없이 거부한다. 현재 Vite의 기본 `envDir`·`publicDir`을 기준으로 하므로 이 설정을 바꾸면 검사 범위도 함께 바꾼다. public의 무시된 파일·비추적 파일·심볼릭 링크를 거부하고 입력 바이트를 빌드 전후 및 commit과 비교한다. 입력 파일·후보 파일·현재 운영 index의 해시를 `manifest.json`에 묶는다. 운영 dist에는 빌드하지 않는다.
- **`inspect`(기본):** 후보와 운영 dist를 비교하고, manifest의 입력 해시가 commit의 파일과 같은지 확인한다.
- **`apply --expected-commit`:** 운영 dist를 `<release>/production-backup`에 복사·검증한다. 같은 이름의 다른 파일이 있거나 빌드 뒤 운영 index가 바뀌었으면 아무것도 바꾸지 않고 거부한다. 새 파일만 추가한 뒤 `index.html`을 원자적으로 바꾼다.
- **`rollback`:** 백업의 `index.html`로 되돌린다. 두 세대의 자산은 모두 남긴다.
- **공통 잠금:** `apply`·`rollback`은 정규화한 live 경로를 기준으로 `.local/ui-rollout-locks/`의 같은 잠금을 사용한다. release가 달라도 같은 대상을 동시에 바꿀 수 없으며, 백업부터 index 교체·결과 기록까지 잠금을 유지한다. 이미 다른 작업이 잠금을 갖고 있으면 즉시 거부한다.

```sh
python3 scripts/ui-rollout.py build --release-dir .local/release-<commit>-ui --commit <commit>  # --source-root 기본값은 이 checkout(의존성 설치 필요)
python3 scripts/ui-rollout.py inspect --release-dir <같은 경로>
python3 scripts/ui-rollout.py apply --release-dir <같은 경로> --expected-commit <commit>
python3 scripts/ui-rollout.py rollback --release-dir <같은 경로>
```

**dev 포털 최초 추가(`scripts/dev-portal-settings.py`, 과거 도입 절차).** 이 호스트의 실제 최초 반영은 [2026-11-09 배포 기록](releases/dev-portal-2026-11-09-deployment.json)에 있다. 아래는 dev 포털이 없던 구성에 추가하는 도구의 절차이며 현재 `dev2`의 재설정이나 전체 주소 이전에 사용하지 않는다. 현행 주소 변경은 [SERVER-ADDRESSES](SERVER-ADDRESSES.md#기존-설치의-주소-변경)를 따른다. 개발 단계에서는 짧은 중단·재로그인을 허용하며 운영 반영은 사용자 요청 범위에서 수행한다.

1. `python3 scripts/dev-portal-settings.py inspect --dev-portal-origin <주소>`: 주소·내부 bind·Keycloak `miy-web` 상태를 읽는다. 새 포트는 비어 있어야 하고 호스트명은 다른 활성 Nginx 사이트와 충돌하지 않아야 한다. 현재 소스는 따옴표·여러 줄·대소문자와 주석을 처리해 정확한 `server_name` 충돌을 검사한다. wildcard·정규식 이름 충돌 검사는 이 보완 범위가 아니다. 당시 dev 주소는 `https://v2-dev.dwdcc.kr`이었고, 현재 주소는 `https://dev2.dwdcc.kr`이다.
2. `... apply --dev-portal-origin <주소> --release-dir .local/release-<commit>-dev-portal`: 변경 전에 세 설정 파일의 원본 백업과 복구 manifest를 저장하고, 그 뒤 `server.json`·`runtime.env`·`compose.env`에 dev 키를 추가하며 Keycloak `miy-web`에 dev callback·logout URI를 더한다. 기존 callback/logout URI·web origins·secret·사용자는 보존한다. 현재 소스의 부분 실패 복원은 아래 보완 설명을 따른다.
3. `core-rollout.py apply --widen-migration 21 ...`: 실제 dump의 복원·migration 리허설 뒤 서버를 바꾸고 고정된 `0021_dev_portal.sql`(제약 확장만)을 적용한다. 이 시점부터 기존 포털은 dev 앱을 거부한다.
4. `dev-portal-settings.py nginx-apply --release-dir ... --certificate ... --key ...`: 다시 생성한 설정이 현재 운영 파일과 dev 포털 server 블록 하나만 다를 때만 설치하고 `nginx -t` 후 reload한다.
5. `ui-rollout.py apply`: 해당 서버의 세 출처 설정에 맞는 UI를 반영하고 환경별 직접 링크·새 탭 이동·로그인을 확인한다. 게시 UI `3760ef0`의 구 서버 fallback은 당시 구현 사실이며 향후 유지 조건이 아니다.

되돌릴 때는 역순으로 `ui-rollout.py rollback`, `nginx-restore`, `core-rollout.py rollback`, `dev-portal-settings.py restore`를 실행한다. schema 21을 읽을 수 있는 이전 서버로 되돌리는 경우 DB는 되돌리지 않는다. 예상하지 못한 제3의 파일·설정 변경은 덮어쓰지 않고 거부한다. dev 설정의 `restore`는 저장한 변경 전·후 상태를 둘 다 허용하므로 적용·복원이 중간에 실패해도 같은 명령으로 다시 실행할 수 있다. 대상 IdP callback/logout URI가 원래부터 있었는지는 복구 manifest와 원본 IdP 백업(`settings-backup/identity.json`)을 함께 사용해 보존·복원한다. **이 부분 실패·재시도 보완은 현재 소스의 [검증 기록](releases/boundary-review-fixes-2026-11-09-validation.json)이며 실제 운영 재실행은 NOT_RUN이다.**

**파일 전송 프록시(`scripts/file-routes-rollout.py`).** 0.10.0의 포털·dev 포털 streaming location, 앱 프레임 `/_miy/files/`, 콘솔 거부 패턴만 다룬다. `prepare SOURCE COMMIT RELEASE_DIR CERTIFICATE KEY`는 기존 설정으로 정확히 되돌아가는 차이만 허용하고, `apply RELEASE_DIR`는 백업·후보 해시를 검사한 뒤 설치·검사·reload한다. `restore RELEASE_DIR`는 당시 배포의 `nginx-deployment.json`과 백업·후보를 읽고 복원한다.

복구 중 검사·reload·렌더 사본 갱신·기록 저장이 실패해도 각 파일이 기록된 이전/후속 바이트라면 같은 restore를 재실행할 수 있다. 모르는 제3의 바이트, 손상된 백업·후보와 심볼릭 링크는 거부한다. 종료된 복구도 안전하게 재확인할 수 있으며, 원래 `.local/release-9133d70-checks/nginx-file-routes-rollout.py`를 덮어쓰지 않는다. 실패 경계는 `scripts/test-file-routes-rollout.py`의 임시 파일·모의 명령 검사로 확인하고 실제 운영 복구 PASS로 확대하지 않는다.

**업무 앱 프레임(`scripts/app-frame-settings.py`, `ui-rollout.py --target frame-runtime`).** 2026-11-12 최초 도입은 [첫 배포 기록](releases/app-frames-2026-11-12-deployment.json), `7defdb0` 갱신은 [리뷰 보완 배포 기록](releases/app-frames-review-fixes-2026-11-12-deployment.json), 각 절차와 되돌리기는 [APP-FRAMES §9](APP-FRAMES.md#9-운영-반영-계획)를 따른다. `app-frame-settings.py`의 `inspect`·`apply`·`restore`는 프레임 출처 템플릿(당시 `https://v2-app-{key}.dwdcc.kr`, 현재 `https://app-{key}.dwdcc.kr`)·내부 bind(`127.0.0.1:18184`)·프레임 런타임 경로를 세 설정 파일에 줄 단위로 추가·복원하며 IdP는 바꾸지 않는다. `nginx-apply`는 다시 생성한 설정이 프레임 server 블록 하나와 포털·dev 포털의 `frame-src`·Referrer-Policy만 더할 때 설치한다. 기존 프레임 블록을 갱신한 2026-11-12 배포에는 재사용하지 않고 `error_log /dev/null;` 한 줄만 추가했다. 최초 도입 렌더러는 실행한 checkout의 정적 경로를 쓰므로 운영 checkout의 도구로 실행한다. `ui-rollout.py --target frame-runtime`은 `.local/frame-runtime`에 자산을 추가하고 `index.html`을 교체한다(첫 rollback은 index만 제거). Core가 프레임 문서마다 index를 읽으므로 재시작은 필요 없다.

**콘솔 출처 단독 이동(`scripts/console-origin-move.py`, 과거 전환용).** 이 도구는 당시 구성의 제한된 변경용이며 현재 전체 주소 전환에는 사용하지 않는다. 콘솔은 OIDC issuer(Keycloak `/identity`)도 함께 제공하고 core는 시작할 때 issuer의 discovery를 읽으므로, 짧은 점검 시간 한 번으로 옮긴다. `inspect`는 대상 주소, 현재 Nginx 파일, 새로 생성한 설정(콘솔 블록과 포털의 CLI 승인 redirect의 콘솔 주소만 바뀌는지), Keycloak `miy-web`, 유휴 core를 읽기만 한다. `apply`는 core를 멈춘 뒤 realm `frontendUrl`과 `miy-web`의 콘솔 callback·logout·web origin만 바꾸고(ids·secret·사용자 유지) 설정 파일을 줄 단위로 고친다. 이어서 Nginx에 새 콘솔과 옛 콘솔 주소의 301 redirect 사이트를 설치하고 core를 시작해 health·issuer·MCP 메타데이터를 확인한다. 어느 단계든 실패하면 Keycloak·파일·Nginx를 백업으로 되돌리고 옛 주소로 core를 시작한다. 나중의 되돌리기는 `restore`다. 모든 브라우저 사용자는 한 번 다시 로그인하고 CLI credential은 유지된다.

같은 schema·같은 인증 계약의 일반 변경은 서버를 반영하고 확인한 다음 웹 화면을 반영한다. 세션·issuer·schema가 함께 바뀌면 변경 범위의 백업·별도 복원 확인과 각 도구의 선행 조건을 지키며 검증한 순서로 수행한다. 짧은 중단·재로그인을 허용하며 유지보수 창·무중단 전환을 별도 요구로 추가하지 않는다. 반영 후 확인은 §5의 연결 검사와 별도 브라우저 확인으로 한다. 게시 CLI·Windows 설치 파일은 [CLI 릴리스](CLI-RELEASE.md) 절차로 staging을 준비하고, 서버 버전 변경 시 위 CLI 동시 반영 옵션으로 함께 게시한다. 웹 화면 반영 도구는 CLI를 바꾸지 않는다.

## 새 세 출처 설정과 전환 준비

**아무것도 없는 별도 서버는 [새 서버 설치 안내](SETUP.md)를 따른다.** DB·Keycloak·첫 관리자·TLS·프레임 런타임·Nginx/systemd와 첫 앱까지 한 문서에 있으며, 이 호스트의 고정 경로를 가진 배포 도구를 사용하지 않는다. 기존 서버에서 새 출처로 바꾸는 작업과 빈 DB의 첫 설치는 다르다.

기존 서버 전환에는 세 목적별 listener·인증서·프록시·`miy-web`의 정확한 callback/logout URI를 함께 맞춘다. 기존 realm·사용자 sub·secret을 재생성하지 않고 issuer는 콘솔 `/identity/realms/miy`에 둔다. CLI context는 prod 포털이고 MCP 클라이언트는 새 issuer 발견·필요한 재로그인을 확인한다. Core는 시작할 때 public issuer를 읽으므로 새 Nginx/Keycloak discovery가 준비된 뒤 시작한다. 전체 주소 이전은 [SERVER-ADDRESSES](SERVER-ADDRESSES.md#기존-설치의-주소-변경)와 해당 반영의 복구 기록을 사용한다. §7의 최초 도입·콘솔 단독 이동 도구를 임의의 전체 주소 이전에 적용하거나 이 결과를 새 서버 전체 설치 PASS로 옮기지 않는다.

DB·데이터를 변경하는 반영 전에는 변경 범위의 백업·별도 복원과 필요한 migration 리허설을 수행한다. 의심 자격증명은 콘솔의 개인 CLI 목록에서 device·legacy를 각각 회수한다. 개발 단계에서 CLI·SDK·설정 호환 보존은 필수가 아니지만 게시물 바이트·앱 데이터는 보존한다.

이미 앱 코드를 실행했던 포털의 브라우저별 개발자 도구에서 해당 origin의 Service Worker 등록을 해제하고 cache/storage를 정리한 뒤 새 로그인으로 확인한다. 콘솔은 앱 코드가 실행되지 않았던 새 origin을 쓴다. 일회성 서버 정리가 필요하면 **해당 origin에만** `Clear-Site-Data: "cache", "storage"`를 사용한다. `"cookies"`/`"*"`는 등록 도메인과 다른 포트 서비스에 영향을 주므로 금지한다. 알려진 구 `miy_session`·`miy_development`(/)·`miy_login`(/auth)만 만료시키고 새 목적별 쿠키나 IdP 쿠키를 일괄 지우지 않는다. 중복 쿠키/431이 남은 기기는 해당 호스트의 사이트 데이터 정리를 사용자에게 안내한다. 미접속 기기 정리 완료를 주장하지 않는다.

인증서를 교체할 때에는 새 인증서·키를 별도 파일에 두고 `check-server-tls.py`로 체인·IP SAN·만료·키 일치를 검사한다. 새 CA라면 단말/CLI 신뢰를 먼저 등록하고 원본 경로를 보존한 뒤 proxy의 설정 검사·재적재 절차를 따른다. 이후 같은 검사에 `--connect`를 붙여 세 HTTPS health를 확인한다. 실패하면 보존한 인증서·키·proxy 설정으로 되돌린다. 자동 CA 설치/갱신과 실제 Windows 검증은 이번 구현 범위 밖이다.

### miy.works 앱 데이터베이스 보관과 삭제

관리 콘솔의 **데이터베이스** 메뉴와 `miy databases list`는 코어 리소스 UUID, PostgreSQL의 실제 DB, 독립 보관 원장을 대조한다. 설치 전 개발 DB, 런타임 제거 후 보존된 DB, 보관 상태, 소유 미확인 실물을 구분한다. 리소스 UUID는 앱 UUID와 별도다. 같은 앱 키를 쓰는 사용자도 서로 다른 앱 UUID·리소스 UUID를 가진다. 이름이나 빈 설치 ID만으로 삭제 대상을 정하지 않는다.

- **보관**은 개발 세션과 실행 작업을 종료한 뒤 실행한다. worker가 앱 DB 로그인을 잠그고 데이터·스키마·객체 권한을 덤프한 뒤 같은 PostgreSQL 이미지의 격리 컨테이너에서 실제 복원한다. 복구본은 `MIY_STATE_DIR/database-archives/<sha256>.dump`에 비공개로 보관한다.
- **복원 검증**은 현재 복구본의 SHA-256을 다시 계산하고 일회용 DB에 복원한다. **실물 DB 삭제**는 현재 물리 OID와 유휴 상태를 확인하고 최종 덤프를 복원 검증한 뒤 단건 DB를 삭제한다. 자동 일괄 삭제는 없다. 그 DB의 복구본과 이력은 유지한다.
- **복원**은 기존 격리 DB를 확인하거나 복구본을 임시 DB에 복원한 다음 원래 리소스 이름으로 전환한다. 현행 앱 UUID·환경과 코어 등록이 일치하면 기존 앱 접속을 재개한다. 보관 도중 덤프에 실패한 경우에도 원래 실물 OID·소유자를 증명하면 복원 작업으로 보관 전 로그인 설정을 되돌릴 수 있다. 삭제한 앱 또는 과거 보관분은 로그인이 차단된 DB로 복구된다.
- **앱 완전 삭제**에는 제거된 런타임과 모든 앱 DB의 검증된 실물 삭제가 필요하다. 이 작업은 등록·권한·세션과 앱 전용 파일·소스 저장본을 정리한다. SQL 복구본으로 파일 첨부나 코어 등록을 복원할 수는 없다. 해당 자료까지 복구해야 하면 삭제 전에 기존 변경 전 전체 백업·복원 확인 절차를 따른다. 감사와 DB 복구 원장은 원래 UUID로 남는다. 이전 앱 UUID와 같은 소유자의 명시적 재등록으로 새 앱 UUID를 발급한다. 공식 앱은 이 경로에서 보호한다.
- 제출 전 서버가 권한, 대상 상태와 fingerprint를 확인한다. 전송 결과가 유실되면 동일한 `--request-id`, `--snapshot`, `--reason`을 재사용한다. `miy --context <운영-context> databases preflight <archive|verify|restore|purge|delete-app> <UUID>`로 검토한 뒤 `databases submit`에 같은 연산·UUID·검토 fingerprint를 전달한다. `miy databases job <작업-UUID>`로 결과를 확인한다. 원장 불일치·출처 미확인·유효한 복구본 없음은 수동 조사 대상이다.

**과거 보관 명세 가져오기.** 코어 schema 43 이상과 해당 서버/worker를 반영한 뒤 운영자가 아래 도구를 실행한다. `--files-only`는 기존 보관 디렉터리의 명세별 설치 UUID·실물 이름·덤프 바이트만 대조한다. 옵션 없는 검사는 현행 등록·원장·격리 역할·실물 상태까지 읽는다. `--apply`는 복사본을 격리 복원할 수 있는 건만 원장에 등록한다. 권한이 제한된 과거 보관본을 읽을 수 있는 호스트 운영 계정에서 실행한다.

```sh
export MIY_STATE_DIR=/srv/miy-prod MIY_DATABASE_CONTAINER=miy-prod-postgres-1
python3 ops/miy-works/import-retired-databases.py --files-only
python3 ops/miy-works/import-retired-databases.py
python3 ops/miy-works/import-retired-databases.py --apply
```

2026-12-01에 `/srv/miy-backups/retired-apps`의 두 명세에서 덤프 9개를 각각 격리 복원하고 운영 원장에 등록했다. 재검사에서 추가 대상은 0개였다. 과거 앱 키는 표시용으로만 저장하고 현재 등록에 연결하지 않는다. 실물이 없는 보관본도 검증 후 원장에 등록되며 복원할 수 있다. 명세 충돌·변경된 해시·실행 중인 DB는 운영자가 확인한다. 원래 manifest·dump와 일일 1개·변경 전 1개로 회전하는 플랫폼 무중단 백업은 계속 보존한다.
