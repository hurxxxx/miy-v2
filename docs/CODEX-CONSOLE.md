# miy.works 웹 Codex 개발 콘솔

허용된 MIY 사용자는 [Codex 콘솔](https://codex.miy.works)에서 자신의 업무 앱을 만들거나 지정한 릴리스에서 작업을 이어간다. 초기 허용 사용자는 `admin` 한 명이다.

## 사용 순서

1. **MIY 계정으로 로그인**한다. 왼쪽 아래 **MIY CLI 연결 필요**를 누르면 승인 페이지와 코드가 표시된다. 같은 MIY 계정으로 승인하면 콘솔이 승인을 기다렸다가 자동으로 연결을 마친다.
2. **새 작업공간**에서 **새 업무 앱** 또는 **기존 앱 이어서 개발**을 고른다. 새 앱은 앱 ID·이름을 입력하고 플랫폼에 등록을 신청하므로 관리 승인이 필요하다. 기존 앱은 내 MIY 권한으로 볼 수 있는 앱 목록에서 이름·ID(한글 초성 포함)로 검색해 고른다. dev 개발 권한이 없는 앱은 선택할 수 없다. 이어서 그 앱의 릴리스 목록에서 복원할 릴리스를 고른다. 목록은 현재 dev·prod 설치와 배포·승격 이력을 릴리스별로 합친 것이며 버전·릴리스 ID·커밋·날짜로 검색한다. 이력을 읽을 권한이 없으면 현재 설치만 표시된다. 목록에 없는 릴리스는 UUID를 검색칸에 붙여넣는다. 앱의 SDK 버전에 맞는 CLI를 이 설치의 게시 패키지에서 선택하고 바이너리 해시를 검증한다. 소스 복원·프로젝트 설정은 서버에서 계속 진행되고 화면의 준비 체크리스트에 진행 단계가 표시된다. 실패하면 **다시 시도**로 검증된 소스 아카이브부터 재시도한다. 설정이 끝난 시점을 변경 비교의 기준 커밋으로 저장한다.
3. 체크리스트가 Codex 계정을 자동으로 확인한다. 지정한 관리자는 서버 구독 계정을 사용한다. 추가로 허용된 사용자는 **ChatGPT 연결**(기기 승인, 승인되면 자동 감지) 또는 **API 키**를 선택한다. 구독 계정에 대한 기기 승인은 해당 계정 소유자가 진행한다.
4. **프로젝트 CLI·MCP 확인 → 확인 실행**으로 앱 dev의 읽기·빌드 위임, 컴포넌트 동기화, 하네스 검사, 개발 환경 진단, 프로젝트 MCP의 `get_cli_help`·`get_contract` 호출을 확인한다. 8단계 진행 상황이 실시간으로 표시된다. 위임이 만료되면 오른쪽 위 메뉴의 **CLI·MCP 다시 확인**을 쓴다.
5. 입력창에 지시를 보내면(Enter 전송, Shift+Enter 줄바꿈) Codex의 추론 요약, 명령과 출력, 파일 변경 diff, MCP 호출, 계획 진행이 실시간으로 표시된다. 턴이 끝나면 작업 내역이 "n분 동안 작업" 한 줄로 접히고 최종 답변(마크다운)과 이 턴의 변경 파일 카드가 남는다. 실행 중에 보낸 메시지는 진행 중인 턴에 추가 지시로 들어가고, 중단 버튼이나 Esc로 턴을 멈춘다. 입력창 아래에서 모델과 추론 강도를 고르고 남은 컨텍스트를 확인한다.
6. 명령·파일 변경 승인 요청은 입력창 위 카드로 표시된다. 요청이 허용한 응답(승인, 이 세션 동안 허용, 거절, 거절하고 중단)만 고를 수 있다.
7. 같은 작업공간에서 **새 대화**를 열 수 있다. 왼쪽 목록에서 지난 대화를 열면 읽기 전용으로 보이고 **이 대화 이어가기**로 해당 Codex thread를 다시 연다.
8. 오른쪽 위 **변경사항**은 기준 커밋 이후 전체 diff와 추적하지 않는 새 파일을, **게시**는 빌드 검토 → **이 빌드를 dev에 게시** → 배포 상태를 단계로 보여 준다. 서버가 게시 직전에 현재 소스 해시와 빌드 작성자·이미지·설치 상태를 다시 대조한다. 대상 릴리스와 이미지가 dev에서 실행 중이면 앱 링크가 표시된다.

## 구현 계획과 경계

| 순서 | 결정 및 구현 |
| --- | --- |
| 1. 참조 검토 | v1의 Codex App Server RPC, 원격 실행기, 모르는 turn의 재전송 방지 방식을 검토했다. v2에서는 프로젝트 생성·복원·지침·MCP·서버 빌드에 게시된 MIY CLI를 사용한다. [참조 코드](https://github.com/hurxxxx/miy/tree/188a8cefeced849ae0ca507654eee5493a28decd/apps/codex-console-api/src/codex_console) |
| 2. 로그인과 소유권 | 별도 OIDC PKCE 클라이언트 `miy-codex-web`과 호스트 전용 보안 쿠키를 사용한다. 게이트웨이가 사용자 subject를 정한다. 백엔드는 각 작업공간 API에서 subject·room을 함께 조회하고 허용 목록을 확인한다. 웹 API에 원시 Codex RPC나 호스트 thread 목록을 제공하지 않는다. |
| 3. 계정과 작업공간 | Codex 컨트롤러는 사용자별 프로필을 사용한다. 프로젝트 명령과 MCP는 별도 컨테이너에서 수행된다. 이 컨테이너에는 작업공간·해당 작업용 홈과 읽기 전용 도구만 제공한다. 서버 계정 어댑터는 지정된 subject와 이메일을 확인하고 갱신 자격증명을 제외한 일시적 인증 파일을 컨트롤러에 읽기 전용으로 연결한다. 원본 프로필에서 네이티브 CLI가 인증을 갱신한다. |
| 4. 세션과 게시 | 대화·턴·승인·빌드 검토는 서버에 저장한 작업공간에 결합한다. 승인 대기는 해당 실행 프로세스 수명에 한정한다. 재연결은 저장된 thread를 재개하고 이미 기록한 항목을 중복 저장하지 않는다. 사람의 게시 요청은 개인 MIY 세션으로 처리하고 동일한 요청 ID로 조회·재시도한다. |
| 5. 스트리밍과 대화 기록 | 화면은 [App Server 문서](https://developers.openai.com/codex/app-server)와 설치된 Codex에서 생성한 프로토콜 스키마(`codex app-server generate-ts`)를 기준으로 한다. `item/completed`만 저장 항목의 기준으로 쓰고, 진행 중인 추론 요약·답변·명령 출력·파일 패치·계획·turn diff·토큰 사용량은 실행기 메모리에서 항목별 revision으로 관리한다. 브라우저는 저장 이벤트 커서와 revision을 보내는 대기 요청(최대 25초, 변경 시 즉시 응답)으로 바뀐 항목만 받는다. 저장 이벤트는 크기를 제한한 typed 본문(`assistant`, `reasoning`, `command`, `fileChange`, `tool`, `webSearch`, `plan`, `turn` 등)이며 thread별로 묶는다. 새 대화는 같은 작업공간에서 `thread/start`, 지난 대화 이어가기는 `thread/resume`이다. 작업공간 준비와 CLI·MCP 확인은 서버 작업으로 실행하고 진행 단계를 같은 피드로 보낸다. |

## 운영

- HTTPS와 정적 UI는 `/etc/nginx/conf.d/miy-codex.conf`와 `/var/www/miy-codex`, 루프백 API는 `miy-codex-web`(18148), 격리 실행기는 `miy-codex-runtime`, 기존 로그인 읽기는 `miy-codex-owner.socket`이 담당한다. 서비스·설치 원본은 [ops/codex-console](../ops/codex-console)이다.
- `/etc/miy-codex/allow.json`은 허용할 MIY subject UUID의 JSON 배열이다. 관리 콘솔에서 ID를 확인한다. 변경본을 같은 디렉터리에서 유효성 검사한 후 `root:miy-codex`, `0640`으로 원자 교체한다. 요청마다 다시 확인하고 실행 중 컨트롤러도 10초 주기로 회수한다. 사용자 이름이나 Codex 이메일만으로 MIY 권한을 부여하지 않는다.
- `/etc/miy-codex/config.json`의 `local_owner`와 `owner_email`이 서버 로그인 소유자 한 명을 지정한다. 재설치 시 이 설치에서 승인한 두 값을 사용한다. 다른 사용자에게는 로컬 계정 선택 기능이 제공되지 않는다.
- `/var/lib/miy-codex`는 사용자별 프로필·MIY 연결·작업공간·대화 DB, `/var/lib/miy-codex-web`은 브라우저 세션 DB다. 두 디렉터리는 각 서비스 계정 전용이다. 실행기의 dev 위임은 최대 24시간이다. 권한 만료 후 **CLI·MCP 확인**으로 다시 발급한다.
- 콘솔 상태는 기존 Core 일일 백업의 대상 디렉터리 밖에 있다. 콘솔을 복구용으로 보관하려면 두 서비스가 중지된 상태에서 위의 두 디렉터리와 `/etc/miy-codex`를 root 전용 `/srv/miy-backups/codex-console/<UTC시각>`에 `cp -a --parents`로 복사한다. `/var/lib/miy-codex`와 `/etc/miy-codex`는 마지막 이름이 같으므로 원래 경로를 유지해야 섞이지 않는다. 별도 영역에 복원해 해시·소유권·모드와 SQLite `integrity_check`를 확인한 뒤 서비스를 시작한다. 증거 자료에 계정 파일·대화·SQLite 파일을 포함하지 않는다.
- 현재 반영본은 `f7a0e6b`다([반영 기록](releases/miy-works-codex-console-ui-2026-11-30.json)). 게이트웨이·실행 이미지·도구가 그대로인 변경은 위 백업과 복원 확인 뒤 `install.sh`의 해당 단계만 실행한다. `ops/codex-console/*.py`를 `/opt/miy-codex/service`에 설치하고, 정적 파일은 `assets` 추가 후 `index.html`을 원자 교체한다. Nginx 설정은 `nginx -t` 후 reload하고 `miy-codex-runtime`·`miy-codex-web`을 재시작한다. 실행기는 시작할 때 `console.db`에 열을 추가하는 migration만 적용한다. 반영 전 파일은 반영 기록의 증거 디렉터리 `before/`에 둔다.
- 운영 중지 또는 첫 도입 롤백은 허용 목록을 빈 배열로 교체한 뒤 `miy-codex-web`, `miy-codex-runtime`, `miy-codex-owner.socket`을 중지한다. 전용 Nginx 설정을 비활성화하고 `nginx -t` 후 reload한다. 전용 Keycloak 클라이언트를 비활성화한다. 사용자 상태는 복구용으로 보존한다.

### 빌드와 검증

miy.works 개발 작업본에서 다음을 실행한다.

```bash
runuser -u miy -- /home/miy/.cargo/bin/cargo build --release --locked -p miy-codex-console
runuser -u miy -- pnpm install --frozen-lockfile --filter @miy/codex-console
runuser -u miy -- pnpm --filter @miy/codex-console build
runuser -u miy -- /home/miy/.cargo/bin/cargo test --release --locked -p miy-codex-console
PYTHONDONTWRITEBYTECODE=1 python3 -m unittest discover -s ops/codex-console
node ops/codex-console/check-browser.mjs
docker build -t miy-codex-runner:1 ops/codex-console
```

변경 전 백업과 별도 복원 검증 후, 이 호스트의 `MIY_STATE_DIR`, `MIY_DATABASE_CONTAINER`, `CODEX_OWNER_SUBJECT`, `CODEX_OWNER_EMAIL`을 지정해 `ops/codex-console/install.sh`를 실행한다. 설치기는 Codex 0.172.0과 같은 배포의 실행기·도구 호스트를 확인한다. Codex를 교체할 때 실제 구독 계정, 프로젝트 파일 수정, MCP, 콜드 재개를 다시 검사한다. 인증 캐시 형식과 원격 실행 RPC는 네이티브 버전에 의존한다.

`check-native.py`는 지명된 계정으로 실제 모델 요청을 보내며 임시 작업공간에 파일 하나를 만든다. 격리된 추가 사용자에서 기기 로그인 시작만 확인한 뒤 임시 상태를 제거한다.

```bash
setpriv --reuid=miy-codex --regid=miy-codex --groups=docker,miy-codex \
  env PYTHONDONTWRITEBYTECODE=1 python3 ops/codex-console/check-native.py
```
