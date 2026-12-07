# miy.works 서울 서버 이전 완료

**2026-12-07 09:50 KST 기준 이전 완료.** 싱가포르(`185.223.207.238`)의 서비스와 트래픽 전달을 중지한 상태에서 서울 단독 운영을 검증했다. DNS, 랜딩·포털, 업무 앱 15개, PostgreSQL 두 곳, 웹 Codex 계정·구독 조회가 통과했다. 싱가포르는 전원을 내려도 되는 상태이며, 확인한 범위는 서비스 중지까지다. [현재 운영 구성](../SERVER-OPERATIONS.md#miyworks-호스트-2026-11-16)

2026-12-07 09:21:48 KST에 `85.155.177.239`에서 공개 트래픽, 워커, 백업·보존·인증서 갱신 타이머를 활성화했다. 호스트명은 `miy-seoul`이다. 플랫폼과 랜딩은 기존 주소와 디렉터리를 사용한다. 랜딩 저장소는 `/projects/miy-v2/miy-landing`이고 Nginx는 `/var/www/miy.works/current`를 제공한다. [전환 전 복원·재부팅 기록](miy-works-seoul-pre-dns-2026-12-07.md)

## 데이터 마감과 복원

- 09:16 KST 기존 서버 `185.223.207.238`에 실행 중인 배포와 Codex 대화가 없음을 확인했다. 웹·워커·앱·인증 서비스와 타이머를 중지하고 DB 포트를 차단했다. 두 PostgreSQL 클러스터에 다른 클라이언트가 없는 상태에서 최종 백업을 받았다.
- 서울 서버의 전환 전 데이터를 이전 검증 기준점과 비교했다. 업무 DB와 SQLite에 별도 업무 변경이 없었으며, 차이는 로그인 검증 요청과 Keycloak의 세션 만료·서버 상태였다. 서울 서버의 직전 PostgreSQL 데이터 디렉터리와 SQLite 사본을 보존하고 최종 복원본을 활성화했다.
- `pg_basebackup`과 `pg_verifybackup`으로 두 클러스터를 검증했다. 애플리케이션 기동 전 양쪽에서 `pg_dumpall --schema-only`, 사용자 테이블별 행 수·정렬 해시, 시퀀스 값을 비교했다. 접속 가능한 DB 32개와 테이블·시퀀스 494개가 일치했다. SQLite 온라인 백업과 `PRAGMA integrity_check`는 11개가 통과했다.
- 서비스 설정, Codex 인증·작업공간, 번들, 앱 파일, Git 작업본과 백업을 마지막으로 동기화했다. 세 Git 작업본과 배포 바이너리·웹 진입점 16개 비교 및 컨테이너 설정 18개·이미지 43개 비교가 통과했다.

## 공개 서비스 확인

| 검사 | 전환 결과 |
| --- | --- |
| 권한 DNS 및 실제 목적지 | 두 권한 DNS에 루트·서비스·와일드카드·기존 별칭 11개를 조회했다. 모두 새 IPv4를 반환했고 AAAA는 비어 있었다. Mac에서 DNS를 강제 지정하지 않고 검사한 HTTPS 경로 13개 모두 새 IP로 직접 연결됐다. |
| 플랫폼·랜딩 | 업무·관리·개발 포털과 상태 API, CLI 안내, Keycloak 발견 문서, 랜딩·www 리디렉션 통과. 포털 세 곳 모두 실제 Keycloak 로그인 폼에 도달했다. |
| 업무 앱 | 워커 기동 후 설치 원장, Docker 포트 매핑, 실제 `/health` 응답이 15개 모두 일치했다. |
| 웹 Codex | UI 200, 미인증 API 401, 미승인 미리보기 403. 실제 콘솔 실행기의 `account/read`에서 지정 계정을 확인하고 `account/rateLimits/read`로 구독 사용 한도를 조회했다. 전환 전 방화벽과 임시 호스트 항목은 해제했다. |
| 예약 작업 | 서울 서버에서 워커와 온라인 백업·보존·Certbot 타이머의 활성화 및 다음 실행 시각을 확인했다. 기존 서버의 대응 작업은 중지했다. |

기존 IP가 DNS 캐시에 남아 있는 동안 HTTP와 HTTPS를 서울 서버로 전달했다. HTTP 리디렉션과 HTTPS 경로 13개를 검증한 뒤 09:50 KST까지 전달을 종료했다. 전환 직후에는 기존 운영 DB와 앱을 중지하고 협업 E2E DB를 일시정지했다. E2E DB 종료와 볼륨 보존 결과는 아래 단독 운영 검증에 기록했다.

기존 서버의 마감 백업은 `/root/miy-cutover-20261207T001642Z-xuYv`에 있다. 서울 서버에도 `/root/miy-pre-dns/refresh-cutover-20261207T001641Z-oxKo`에 최종 PostgreSQL 백업 2개와 SQLite 사본 11개를 보관한다. 검증에 사용한 이전 세대와 복원 전 사본은 09:34 KST 정리 후 기존 서버의 `/root/miy-cutover-20261207T001642Z-xuYv/seoul-cleanup-20261207T003155Z-VFo4/pre-dns-rollback.tar.zst`에 있다. 되돌릴 때는 먼저 서울 서버의 쓰기를 마감하고 전환 후 변경을 백업·복원 검증해야 한다.

검사 중 임시 비교용 PostgreSQL이 상위 디렉터리 권한 때문에 첫 기동에 실패했다. 비교용 디렉터리 권한을 바로잡고 32개 DB 대조를 완료했다. 첫 시퀀스 비교 쿼리도 실패해 시퀀스의 `last_value`·`is_called` 전용 쿼리로 재실행했다. **NOT_RUN** — 실계정 비밀번호 제출, 업무 데이터 생성, 유료 모델 대화와 인증서 재발급은 이번 전환 검사에서 실행하지 않았다.

## 이전 전 소스 보관

싱가포르에서 사용한 Git 작업본은 별도 브랜치에 보관하고 GitHub의 파일 트리 해시를 원본과 대조했다. `miy-v2`에는 [dev 작업본](https://github.com/hurxxxx/miy-v2/tree/archive/old-server-20261207-dev), [dev의 stash](https://github.com/hurxxxx/miy-v2/tree/archive/old-server-20261207-dev-stash), [prod의 로컬 커밋 3개와 변경 파일 70개](https://github.com/hurxxxx/miy-v2/tree/archive/old-server-20261207-prod)가 있다. 랜딩 작업본은 `miy-landing`의 `archive/old-server-20261207-miy-landing` 브랜치에, 저장소 밖의 호스트 문서 2개는 비공개 MIY 백업 저장소의 `archive/old-server-20261207-host-docs` 브랜치에 보관했다.

## 서울 서버의 이전 임시 파일 정리

09:34 KST에 원본과 `tar --compare`로 대조한 사본을 기존 서버에 보관하고, SHA-256을 확인했다. 서울 서버에서 중복 백업·검증 파일 917,434,368바이트와 이전 작업 중 내려받은 APT 패키지 349개(1,128,415,232바이트)를 삭제했다. `df -B1 /`로 측정한 가용 공간은 2,045,849,600바이트 증가했다. 정리 후 `zstd -t`, `dpkg --audit`, `apt-get check`, PostgreSQL 두 곳의 연결, 업무 앱 15개의 상태 응답을 확인했다. 외부 HTTPS 검사는 첫 명령에서 로컬 셸 변수 충돌로 curl 실행에 실패했고, 재실행 시 랜딩·포털 세 곳·Codex 모두 서울 IP에서 200을 반환했다.

## 싱가포르 서비스 중지 후 서울 단독 검증

2026-12-07 09:50 KST 기준, 요청에 따라 11:22 KST까지로 예정했던 싱가포르의 HTTP·HTTPS 전달을 조기 종료했다. 전달 소켓과 종료 타이머, 로컬 E2E 서버 4개, E2E PostgreSQL, Docker·containerd를 중지했다. 자동 삭제로 설정된 E2E DB의 기존 볼륨은 중지 전에 보존용 컨테이너에 연결했고 컨테이너 종료 후에도 볼륨이 존재함을 확인했다. Docker와 containerd의 부팅 시 자동 시작도 해제했다. 공개 TCP 리스너는 관리용 SSH만 남았다. 기존 Codex·Claude 터미널 세션은 전원 종료 시 함께 종료된다.

| 검사 | 결과 |
| --- | --- |
| 싱가포르 격리 | 외부 TCP 접속 검사에서 기존 IP의 80·443이 모두 연결을 거부했다. `ss`와 `systemctl is-active`로 기존 앱·DB·프록시의 리스너 종료와 서비스 중지를 확인했다. |
| 서울 DNS·웹 | 권한 DNS 2곳에서 랜딩·포털·Codex·와일드카드가 서울 IP로 해석됐다. Google·Cloudflare 공개 DNS에서도 루트·업무 포털·Codex가 서울 IP로 해석됐다. 일반 DNS로 접속한 랜딩·포털 3곳·Codex 및 페이지가 참조하는 정적 파일 13개의 HTTPS 응답을 확인했다. www는 301이었다. |
| 포털·DB·앱 | 포털 3곳의 상태 API와 로그인 폼, Keycloak OIDC 발견 문서, CLI 안내가 응답했다. `pg_isready`로 두 PostgreSQL을, 각 컨테이너의 `/health`로 업무 앱 15개를 확인했다. 워커·백업·보존·인증서 타이머가 활성 상태였고 실패한 systemd 유닛은 0개였다. |
| 웹 Codex | 화면 200, 미인증 홈 API 401, 미승인 미리보기 403. 소유자 소켓의 승인과 서울 서버의 지정 CLI 프로필에서 `account/read` 계정 일치 및 `account/rateLimits/read` 응답을 확인했다. |

외부 검사 첫 실행은 OIDC 주소에서 `/identity`를 빠뜨리고 Codex 홈 API를 GET으로 조회해 FAIL이었다. 실제 구성의 OIDC 경로와 `POST /api/home`으로 다시 검사해 PASS했다. **NOT_RUN** — 실계정 비밀번호 제출, 업무 데이터 쓰기, 유료 모델 대화. 전원 종료는 사용자가 진행한다.
