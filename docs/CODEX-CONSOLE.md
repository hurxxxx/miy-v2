# miy.works 웹 Codex 개발 콘솔

허용된 MIY 사용자는 [Codex 콘솔](https://codex.miy.works)에서 자신의 업무 앱을 만들거나 지정한 릴리스에서 작업을 이어간다. 초기 허용 사용자는 `admin` 한 명이다.

## 사용 순서

1. **MIY 계정으로 로그인**을 누른다. **MIY CLI 연결**에서 승인 페이지를 열고 같은 MIY 계정으로 코드를 확인한 후 콘솔에서 **승인 확인**을 누른다.
2. **새 작업공간**에서 앱 ID·이름을 입력한다. 새 앱은 플랫폼에 등록을 신청하므로 관리 승인이 필요하다. 기존 앱은 **기존 릴리스 복원 → 설치된 릴리스 조회**를 선택하거나 접근 가능한 릴리스 UUID를 입력한다. 앱의 SDK 버전에 맞는 CLI를 이 설치의 게시 패키지에서 선택하고 바이너리 해시를 검증한다. 호환 CLI가 없거나 설정이 실패하면 검증된 소스 아카이브를 작업공간에 보관해 다시 시도할 수 있다. 소스 복원과 프로젝트 설정이 끝난 시점을 변경 비교의 기준 커밋으로 저장한다.
3. 지정한 관리자는 **서버 Codex 연결 확인**을 누른다. 추가로 허용된 사용자는 자신의 **내 ChatGPT 연결**에서 기기 승인을 완료하거나 **개인 API 키 연결**을 선택한다. 구독 계정에 대한 기기 승인은 해당 계정 소유자가 진행한다.
4. **CLI·MCP 확인**으로 앱 dev의 읽기·빌드 위임, 컴포넌트 동기화, 하네스 검사, 개발 환경 진단, 프로젝트 MCP의 `get_cli_help`·`get_contract` 호출을 확인한다. 이후 앱 지침에 따라 Codex가 수정·검사·커밋·서버 빌드를 수행한다. 왼쪽 목록에서 같은 작업공간을 다시 열면 자신의 대화를 이어간다.
5. **변경 보기**와 **dev 게시 검토**에서 변경·커밋·이미지를 확인하고 **이 빌드를 dev에 게시**를 누른다. 서버가 현재 소스 해시와 빌드 작성자·이미지·설치 상태를 다시 대조한다. **배포 상태 확인**은 대상 릴리스와 이미지가 dev에서 실행 중일 때 앱 링크를 보여 준다.

## 구현 계획과 경계

| 순서 | 결정 및 구현 |
| --- | --- |
| 1. 참조 검토 | v1의 Codex App Server RPC, 원격 실행기, 모르는 turn의 재전송 방지 방식을 검토했다. v2에서는 프로젝트 생성·복원·지침·MCP·서버 빌드에 게시된 MIY CLI를 사용한다. [참조 코드](https://github.com/hurxxxx/miy/tree/188a8cefeced849ae0ca507654eee5493a28decd/apps/codex-console-api/src/codex_console) |
| 2. 로그인과 소유권 | 별도 OIDC PKCE 클라이언트 `miy-codex-web`과 호스트 전용 보안 쿠키를 사용한다. 게이트웨이가 사용자 subject를 정한다. 백엔드는 각 작업공간 API에서 subject·room을 함께 조회하고 허용 목록을 확인한다. 웹 API에 원시 Codex RPC나 호스트 thread 목록을 제공하지 않는다. |
| 3. 계정과 작업공간 | Codex 컨트롤러는 사용자별 프로필을 사용한다. 프로젝트 명령과 MCP는 별도 컨테이너에서 수행된다. 이 컨테이너에는 작업공간·해당 작업용 홈과 읽기 전용 도구만 제공한다. 서버 계정 어댑터는 지정된 subject와 이메일을 확인하고 갱신 자격증명을 제외한 일시적 인증 파일을 컨트롤러에 읽기 전용으로 연결한다. 원본 프로필에서 네이티브 CLI가 인증을 갱신한다. |
| 4. 세션과 게시 | 대화·턴·승인·빌드 검토는 서버에 저장한 작업공간에 결합한다. 승인 대기는 해당 실행 프로세스 수명에 한정한다. 재연결은 저장된 thread를 재개하고 이미 기록한 항목을 중복 저장하지 않는다. 사람의 게시 요청은 개인 MIY 세션으로 처리하고 동일한 요청 ID로 조회·재시도한다. |

## 운영

- HTTPS와 정적 UI는 `/etc/nginx/conf.d/miy-codex.conf`와 `/var/www/miy-codex`, 루프백 API는 `miy-codex-web`(18148), 격리 실행기는 `miy-codex-runtime`, 기존 로그인 읽기는 `miy-codex-owner.socket`이 담당한다. 서비스·설치 원본은 [ops/codex-console](../ops/codex-console)이다.
- `/etc/miy-codex/allow.json`은 허용할 MIY subject UUID의 JSON 배열이다. 관리 콘솔에서 ID를 확인한다. 변경본을 같은 디렉터리에서 유효성 검사한 후 `root:miy-codex`, `0640`으로 원자 교체한다. 요청마다 다시 확인하고 실행 중 컨트롤러도 10초 주기로 회수한다. 사용자 이름이나 Codex 이메일만으로 MIY 권한을 부여하지 않는다.
- `/etc/miy-codex/config.json`의 `local_owner`와 `owner_email`이 서버 로그인 소유자 한 명을 지정한다. 재설치 시 이 설치에서 승인한 두 값을 사용한다. 다른 사용자에게는 로컬 계정 선택 기능이 제공되지 않는다.
- `/var/lib/miy-codex`는 사용자별 프로필·MIY 연결·작업공간·대화 DB, `/var/lib/miy-codex-web`은 브라우저 세션 DB다. 두 디렉터리는 각 서비스 계정 전용이다. 실행기의 dev 위임은 최대 24시간이다. 권한 만료 후 **CLI·MCP 확인**으로 다시 발급한다.
- 콘솔 상태는 기존 Core 일일 백업의 대상 디렉터리 밖에 있다. 콘솔을 복구용으로 보관하려면 두 서비스가 중지된 상태에서 위의 두 디렉터리와 `/etc/miy-codex`를 소유권·모드를 보존해 root 전용 보관소에 복사한다. 작업 종료 후 서비스를 시작한다. 증거 자료에 계정 파일·대화·SQLite 파일을 포함하지 않는다.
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
