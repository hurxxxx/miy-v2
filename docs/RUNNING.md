# CLI와 독립 앱 개발·운영 실행 안내

현행 CLI의 설치·인증·앱 개발·운영 사용법을 모은다. 설치된 실행 파일의 `miy --version`, `miy describe`와 서버 capability가 실제 사용 가능한 범위를 결정한다. 게시 CLI와 SDK 번들의 버전은 서버마다 다르며 [CLI-RELEASE](CLI-RELEASE.md)가 관리한다. 현행 게시물은 서버 빌드 전용 배포·한 줄 설치·비로그인 신고를 제공한다. 연결할 서버의 설치 안내에서 해당 게시물을 받는다. 게시 출처와 남은 조건은 [CLI-RELEASE](CLI-RELEASE.md), 실제 서버 상태는 [SERVER-OPERATIONS](SERVER-OPERATIONS.md)를 따른다.

검사 선택은 [CHECKS](CHECKS.md), 사용자 Windows 설치·인수는 [WINDOWS-ACCEPTANCE](WINDOWS-ACCEPTANCE.md)에 모은다. 명령 구현·특정 환경 PASS·전체 V7 인수는 구분한다. 현재 [실행·인증 계약](APP-BOUNDARIES.md#확정-결정)은 prod 포털·dev 포털·관리/CLI 승인/Keycloak 콘솔 세 출처다. 원격 업무 앱은 설치별 출처 프레임에서 실행하며 단일 IP HTTPS도 지원한다. CLI의 대표 서버 주소는 prod 포털이고 브라우저 승인만 콘솔에서 처리한다.

## 설치와 발견

처음 접하는 코딩 에이전트에는 업무 포털의 `/api/v1/cli/agent-setup` URL 하나를 제공한다. 이 공개 텍스트는 설정된 서버의 설치 주소, 계정 승인, 앱 초기화, 프로젝트 MCP 검증을 안내한다.

배포받은 클라이언트로 원격 운영만 수행할 때는 Rust·Node·Docker가 필요하지 않다. CLI를 소스에서 빌드할 때는 Rust 도구체인과 OS의 네이티브 링크 도구가 필요하다. 앱 개발 도구는 아래 [개발 방식별 조건](#로컬-개발-빌드와-dev-배포)을 따른다. 사용자 전용 설치 경로를 사용하고 시스템 전역 PATH·인코딩·TLS 신뢰 설정을 임의로 변경하지 않는다.

포털의 **앱 만들기** 화면(`/cli/install`)에서 AI 코딩 도구를 고르고 요청문을 복사해 붙여 넣으면 도구가 설치와 연결을 진행한다. 직접 설치하려면 같은 화면의 **직접 설치하기**(`/cli/install#cli-setup`)에서 운영체제에 맞는 명령을 복사한다. 계정이 처음이면 **가입 신청**을 이용한다. 콘솔 관리자가 승인한 링크로 비밀번호를 설정한 뒤 CLI에 로그인한다. 브라우저에서 패키지를 먼저 내려받거나 압축을 풀 필요가 없다. 예를 들어 서버가 `https://PLATFORM`이라면 다음과 같다(실제 주소로 바꾼다).

```sh
curl -fsSL 'https://PLATFORM/api/v1/cli/install.sh' | bash
```

Windows x64 PowerShell:

```powershell
& ([scriptblock]::Create((Invoke-RestMethod -Uri 'https://PLATFORM/api/v1/cli/install.ps1')))
```

온라인 설치기는 OS/CPU에 맞는 게시 패키지를 다운로드하고 SHA-256과 바이너리 해시·버전을 확인한 뒤 **그 패키지에 포함된 설치기**를 실행한다. 서버 주소는 `MIY_ORIGIN`에서 주입하며 도메인을 내장하지 않는다. HTTP IP·포트와 HTTPS 도메인을 모두 지원한다. 서버에 전체 CLI 패키지가 게시되지 않았거나 검증에 실패하면 실행 스크립트를 제공하지 않는다(503). 사설 CA는 먼저 PC의 curl/PowerShell과 CLI에서 신뢰하도록 등록하고 TLS 검증을 끄지 않는다.

Unix는 `~/.local/bin`과 사용자 셸 PATH를 설정한다. 새 터미널에서 `miy auth login`을 실행하거나 설치기가 출력하는 절대 경로로 바로 로그인한다. 경로 변경은 `curl … | bash -s -- --prefix /absolute/path`, 셸 파일을 수정하지 않으려면 `--no-modify-path`를 사용한다. Windows는 사용자 설치 폴더·PATH를 설정하고 현재 PowerShell에서도 명령을 사용할 수 있게 한다. 기존 연결·인증 정보는 보존하며 다른 서버를 사용 중이었다면 `miy context list`로 확인하고 새 연결을 명시적으로 추가·선택한다.

이 소스의 Unix 온라인 설치기는 대상 폴더의 기존 CLI가 게시 버전보다 최신이면 교체 전에 중단한다. 두 버전을 따로 쓰려면 `--prefix`로 다른 설치 경로를 지정하고 `--no-modify-path`를 함께 사용한다. 게시 버전으로 되돌리기로 결정했을 때만 설치 명령 마지막을 `| bash -s -- --allow-downgrade`로 바꾼다. 기존 파일이 링크이거나 버전을 확인할 수 없으면 파일의 출처와 경로를 확인하고 별도 이름으로 보관한 뒤 다시 설치하거나 다른 경로를 쓴다. 기존 경로가 남아 있다면 `command -v miy`로 확인한다. 이 검사가 없는 이전 포털과 오프라인 설치기에서는 먼저 설치할 파일의 버전과 기존 `miy --version`을 직접 비교한다.

오프라인 패키지 또는 소스 설치는 아래 방식도 지원한다. 오프라인 Unix 설치기는 지정한 파일을 설치하고 셸 설정을 수정하지 않는다. 새 설치기가 출력한 `export PATH` 명령을 현재 Bash 또는 Zsh에서 실행한다. 새 창에서도 쓰려면 사용하는 셸의 시작 파일에 같은 줄을 한 번 추가한다. 설치 경로에는 `PATH` 구분자인 콜론과 제어 문자를 쓰지 않는다. 한글이나 공백이 포함된 경로는 출력된 따옴표까지 복사한다. 온라인 설치기가 예전 설정 줄을 유지했다고 알리면 해당 줄의 한글이 깨져 있는지 확인하고, 필요할 때 표시된 한 줄로 교체한다.

Mac에서 새 zsh 창이 `miy`를 찾지 못하면 설치기가 표시한 절대 경로로 버전을 확인한다. 기본 경로라면 `"$HOME/.local/bin/miy" --version`을 실행한다. 한글이 들어간 일부 경로를 `ZDOTDIR`로 지정하면 zsh가 `.zshrc`를 읽지 못하는 사례가 있다. `ZDOTDIR`와 `HOME`이 같은 디렉터리이고 그곳의 `.zshrc`에 설치기의 `export PATH` 줄이 있다면 `env -u ZDOTDIR /bin/zsh -lic 'miy --version'`으로 한 번만 비교할 수 있다. 별도 설정 디렉터리를 쓰는 경우에는 기존 설정을 유지하고 현재 창에서 설치기가 출력한 `export PATH`를 실행한다.

```sh
bash scripts/install-cli.sh --from /path/to/miy --server https://PLATFORM
# PATH에 없으면 현재 셸에만 추가
export PATH="$HOME/.local/bin:$PATH"
miy --version
miy auth login
miy describe
miy describe --search deploy
miy describe --command "app deploy"
```

Unix 배포물은 해당 OS/CPU의 tar.gz와 게시 SHA-256을 확인한 뒤 새 디렉터리에 푼다. 그 안에서 `bash ./install-cli.sh --prefix "$HOME/.local/bin" --server https://PLATFORM`을 실행하면 동봉된 `release.json`과 바이너리를 사용하고 Rust 빌드를 하지 않는다. 별도 실행 파일은 `--from /absolute/path/to/miy`로 지정한다. 소스 checkout의 `bash scripts/install-cli.sh`만 클라이언트를 빌드한다. shell profile/PATH는 자동 변경하지 않는다. Windows의 GUI·수동 ZIP 설치와 PowerShell 조건은 [Windows 안내](WINDOWS-ACCEPTANCE.md)를 따른다. 프로젝트 실행 파일은 Unix에서 `.miy-tools/miy`, Windows에서 `.miy-tools/miy.exe`다.

플랫폼의 **설치 문서**(`/cli/install#cli-setup`)는 서버 `MIY_ORIGIN`에서 읽은 주소를 Unix의 `--server` 또는 Windows의 `-Server`에 넣은 명령을 제공한다. 검증한 배포물을 풀어 그 디렉터리에서 명령을 실행한다. 공통 실행 파일에 특정 운영 도메인을 내장하지 않으므로 같은 CLI를 다른 서버에도 사용할 수 있다. 설치 안내 API는 `GET /api/v1/cli/install`이며 요청의 Host나 브라우저 주소를 서버 설정 대신 사용하지 않는다.

CLI에는 기본 IP·도메인이 없다. 설치 명령의 서버 인자 또는 사용자가 직접 입력한 URL만 저장한다. 주소를 생략한 대화형 설치는 주소 입력을 요청하고, 입력 취소·비대화형 설치는 실행 파일만 설치한 뒤 서버 미등록 상태와 `miy context init`을 안내한다. 설치 후 해당 명령을 실행하거나 서버 미등록 상태에서 대화형 로그인을 시작하면 주소를 입력할 수 있다. URL에는 `http://` 또는 `https://`를 명시한다. 기존 설정과 자격증명은 보존하며, 전달한 주소가 기존 활성 연결과 다르면 다른 서버 추가·선택 절차를 안내한다. context 이름 `default`는 저장 이름이며 미리 정해진 서버 주소를 뜻하지 않는다. 이전 CLI 0.5 후보에는 이 흐름이 포함되어 있지 않다.

`describe` 기본 결과는 짧은 루트 목록이다. `--command`는 선택한 명령의 인수·enum·필수값·기본값·충돌·스키마·권한·부작용·오류·예제를, `--all`은 전체 참조를 반환한다. 도움말과 셸 완성은 같은 Clap 트리에서 생성한다.

```sh
miy completion bash
miy completion zsh
miy completion fish
miy completion powershell
```

## CLI 업데이트와 MCP 갱신

CLI 0.25.0부터 `miy --version`, `miy report list`, 인증·앱 조회 등 일반 명령은 선택한 포털에서 실제 설치 가능한 CLI 버전을 확인한다. 서버 게시 버전이 더 높으면 현재 버전·게시 버전·설치 링크가 표시된다. 로컬 버전이 앞선 경우에도 두 버전을 확인할 수 있다. 터미널은 stderr, JSON 성공·오류 응답은 `meta.cliVersionNotice`를 사용한다. 포털별로 확인 결과를 한 시간 보관한다. 조회 실패는 5분 뒤 재시도하며 원래 명령은 계속 실행한다. 신고 미리보기·오프라인 저장, 로컬 도움말, MCP·JSONL 스트림에는 자동 조회를 추가하지 않는다.

전역 CLI 설치, 프로젝트에 복사된 CLI, 실행 중인 MCP는 각각 갱신해야 한다. CLI 0.12.1부터 `miy describe --topic updates`와 프로젝트 MCP의 `get_cli_help({"topic":"updates"})`로 로그인·네트워크 없이 이 절차를 읽을 수 있다. 원격 HTTP MCP에는 `get_cli_update_guide`가 있으며 해당 HTTP 연결의 인증은 필요하다.

1. `miy context show`의 업무 포털 origin을 확인하고 그 서버의 `/cli/install#maintenance`를 연다. 게시 버전과 이전 버전의 변경 사항은 `/cli/install#release-notes`에서 확인한다. 도메인 또는 IP·포트를 그대로 사용한다. 설정을 읽지 못하면 관리자에게 공개 포털 주소를 확인한다.
2. 로컬 미리보기를 종료한다. Windows에서 0.21.0 이하 프로젝트를 처음 갱신할 때는 기존 프로젝트 CLI를 실행 중인 MCP도 닫는다. 0.21.1로 구성된 Windows 프로젝트의 MCP는 버전별 실행 파일을 사용하므로 에이전트 세션에서 전역 `miy app setup`을 실행한 뒤 MCP를 다시 연결할 수 있다. 같은 OS 사용자의 일반 터미널에서 **기존 설치 명령을 다시 실행**한다. 기존 context·자격증명은 보존된다. 사용자 지정 설치 경로를 사용했다면 같은 경로를 지정한다.

```sh
# https://PLATFORM을 선택한 서버 origin으로 바꾼다.
curl -fsSL 'https://PLATFORM/api/v1/cli/install.sh' | bash
miy --version
```

Windows PowerShell:

```powershell
& ([scriptblock]::Create((Invoke-RestMethod -Uri 'https://PLATFORM/api/v1/cli/install.ps1')))
miy --version
```

설치 화면의 버전과 일치하는지 확인한다. 이전 버전이 나오면 새 터미널을 열고 `command -v miy` 또는 PowerShell의 `Get-Command miy`로 실제 실행 경로를 확인한다. 설치기가 출력한 새 실행 파일의 절대 경로도 사용할 수 있다. 오프라인 환경은 검증한 새 패키지에 동봉된 설치기를 사용한다. 사설 HTTPS는 기존 CA 신뢰를 사용하며 TLS 검증을 끄지 않는다.

3. **각 앱 프로젝트 폴더에서 새 전역 CLI로** 번들 상태를 확인한다. 이전 프로젝트에 복사된 `.miy-tools/miy`를 사용하면 그 버전으로 다시 설정된다.

```sh
miy --output json app check --harness-only
```

검사에 성공하면 `data.guidance.nextCommand`에 표시된 명령만 실행한다. 값이 `null`이면 추가 갱신이 필요 없다. 검사에 실패한 경우에는 갱신을 멈추고 오류부터 확인한다. `protected_bundle_modified`는 보호 파일이 원본과 다를 때 발생한다. 작업 내용을 따로 보관하고 해당 SDK 버전의 원본과 대조한 뒤 문제를 해결하고 다시 검사한다. 잠금 파일의 해시를 임의로 바꾸지 않는다.

- `miy app setup`은 SDK 번들이 같고 프로젝트 설정을 갱신해야 할 때 실행 파일과 지침, MCP 설정을 갱신한다.
- `miy app upgrade`는 SDK 번들이 다를 때 작업 내용을 검토하고 커밋한 뒤 실행한다. [0.28.0에서 0.28.1로 갱신](releases/miy-works-0.28.1-2026-12-15.json)할 때는 이 명령으로 번들 0.18.0을 0.18.3으로 바꾸고 프로젝트 실행 파일과 MCP 설정도 갱신했다. 기존 앱의 UI 버전은 유지한다. UI도 갱신하려면 `miy component update ui --version 2.1.2`를 별도로 실행한다.

4. **사용 중인 에이전트를 재시작**하여 프로젝트 MCP와 가이드를 다시 불러온다. 같은 OS 사용자·context로 프로젝트 실행 파일을 확인한다.

```sh
./.miy-tools/miy --version
./.miy-tools/miy auth status --output json
```

Windows는 `.\.miy-tools\miy.exe`를 사용한다. 업데이트만으로 재로그인을 요구하지 않는다. `login_required`·`reauthentication_required` 등 인증이 필요하다는 결과일 때 로그인한다. 인증 저장소 오류라면 브라우저 승인을 반복하지 말고 안전한 진단 필드를 확인한 뒤 같은 실행 파일의 `report send --message "인증 저장소 오류"`로 [비로그인 신고](SUPPORT-REPORTS.md)를 보낸다.

위 프로젝트 갱신은 로컬 stdio MCP에 해당한다. 업무 포털 `/mcp`에 직접 연결한 HTTP MCP는 서버에서 실행되고 인증도 별도다. 로컬 CLI 업데이트가 HTTP MCP 서버나 OAuth 세션을 갱신하지는 않는다.

## 앱과 에이전트의 업무 데이터 연결

[앱과 에이전트의 업무 데이터 연결](BUSINESS-DATA.md)에서 현재 지원하는 연계와 권한, 이전 프로젝트 이행 절차를 확인한다.

## 서버 context와 인증

주소 고정과 이전 시의 context·CLI 세션·HTTP MCP OAuth 영향은 [서버 주소 설정](SERVER-ADDRESSES.md)을 참고한다. 프로젝트의 `miy mcp` stdio와 `<업무 포털>/mcp` HTTP 연결은 구분한다.

설치 명령에 서버 주소가 포함되어 있었다면 `miy context show`로 명시적으로 등록된 연결을 확인하고 로그인한다. 주소를 등록하지 않았다면 먼저 `miy context init`으로 입력한다. URL을 별도로 등록하거나 다른 서버를 추가할 때에는 아래 명령을 사용한다.

```sh
miy context add work --url https://PLATFORM
# 사설 CA라면 context add에 --ca-file /path/to/root.crt 추가
miy context use work
miy context list
miy context show
miy auth login
# 열린 브라우저에서 승인하면 명령이 끝난다. pending이 나온 경우에만 표시된 URL에서 코드를 입력해 승인한 뒤:
miy auth wait LOGIN_UUID
miy auth status
miy doctor --for operate
```

선택 순서는 `--context`, `MIY_CONTEXT`, 프로젝트 binding, 활성 context다. 잘못된 명시적 context를 다른 서버로 대체하지 않는다. `--project PATH`는 작업 프로젝트를 지정한다. 운영 명령은 로컬 소스 없이 `--app APP_ID`로 실행할 수 있다. `doctor --for operate`는 인증·연결·서버 기능을 검사하며 개발 도구 설치를 요구하지 않는다.

설치 후보에서 현재 터미널이 이미 새 실행 파일을 가리키면 셸 설정 파일을 그대로 둔다. 새 터미널에서 `command -v miy`와 `miy --version`을 확인한다. 경로가 다르면 출력된 전체 경로를 사용한다. 경로 저장을 원하면 포털 설치 명령 끝에 `| bash -s -- --persist-path`를 사용하고 설치 때의 `--prefix`를 유지한다. `--no-modify-path`와 같이 쓰지 않는다. 기존 설정이 나중에 다른 경로를 선택할 수 있으면 기존 내용 뒤에 경로를 한 번 추가한다. 파일 설치기는 시작 파일을 편집하지 않는다.

macOS zsh에서 별도로 지정한 `ZDOTDIR`에 일부 한글 등이 있으면 새 셸이 `.zshrc`를 읽지 못할 수 있다. 경고가 나오면 현재 창에서 안내한 `export` 또는 전체 경로를 사용한다. 일회용 셸은 사용자 시작 파일을 생략한다. 시작 파일 확인 명령은 시스템 기본 경로로 시작한다. 둘 다 다음 터미널의 설정을 바꾸지 않는다. 계속 문제가 생기면 관리자가 셸 시작 전의 `ZDOTDIR` 설정을 확인하거나 이미 경로에 있는 사용자 소유 폴더를 선택한다.

설치기는 `miy --output json context init --url URL`을 사용한다. 이 명령은 네트워크 접속 없이 명시된 URL을 검증하고 사용자 설정이 없는 경우에만 연결을 생성한다. `--url`을 생략하면 대화형 터미널에서 주소를 받으며 비대화형 실행은 등록 필요 오류를 반환한다. `--context`, `MIY_CONTEXT`, 프로젝트 binding은 초기화 대상에 영향을 주지 않는다. 기존 파일이 잘못된 형식이면 덮어쓰지 않고 실패한다. 연결 초기화가 실패하면 설치기는 비정상 종료와 함께 실행 파일은 이미 설치되었음을 구분해 알린다. 사설 CA가 필요한 수동 초기화에는 `context init --url URL --ca-file PATH`를 사용할 수 있다.

CLI 0.29.0부터 `miy auth login --agent codex` 또는 `miy auth login --agent claude-code`로 사용할 도구 이름을 선택할 수 있다. `pi`, `hermes`, `opencode`, `kilo`, `cline`도 지원한다. 이름은 승인할 때와 [관리자 튜토리얼](PORTAL-MATERIALS.md)에 표시한다. 직접 입력한 값이므로 도구의 접속 여부나 권한을 판단하는 데 사용하지 않는다. 일반 `miy auth login`과 기존 개인 CLI 인증도 실습을 진행할 수 있다. 이 PC의 로그인 상태는 `miy auth status`로 확인한다.

#### CLI 로그인

`miy auth login`은 기본 브라우저를 열고 최대 5분 동안 기다린다. 코딩 에이전트처럼 터미널이 없는 실행도 같다. 사용자는 콘솔의 승인 화면에서 서버·계정·도구 이름을 확인하고 승인 버튼을 누른다. 코드는 입력하지 않는다. 승인 결과는 이 컴퓨터의 로컬 주소(`127.0.0.1`의 임의 포트)로 돌아오고 명령이 스스로 끝난다. 이 방식은 CLI 0.36 다음 버전부터 쓴다(게시 전).

- 직접 시작하지 않은 요청이나 다른 사람이 보낸 링크는 거절한다. 다른 사람의 링크를 승인해도 보낸 쪽은 로그인되지 않지만, 승인 뒤 주소창에 남은 주소를 다른 사람에게 보내면 안 된다.
- 도구에 내장된 브라우저가 아니라 평소 쓰는 브라우저에서 승인한다. 에이전트가 대신 승인하거나 비밀번호를 묻지 않는다.
- 에이전트는 명령 제한 시간을 6분 이상으로 잡거나 백그라운드로 실행한다. 기다리는 동안 stderr에 안내 JSON 한 줄(`approvalUrl`, `expiresIn`, `say`, `rules`)을 쓰고, 끝나면 stdout에 결과 하나를 쓴다. `say`는 사용자에게 전할 말이고 `next`는 다음 명령이다.
- 거절하면 `login_denied`로 끝난다. 사용자가 원할 때만 다시 시작한다. 시간이 지나면 `login_expired`, Ctrl-C는 `login_interrupted`이며 둘 다 이어서 기다릴 수 없고 새로 시작한다.

이 컴퓨터의 브라우저가 CLI로 돌아올 수 없으면 기기 코드를 쓴다. SSH, 컨테이너, WSL, 화면 없는 Linux, 브라우저나 로컬 수신이 막힌 샌드박스, 이 기능이 없는 서버는 자동으로 판단하고 이유를 `deviceCodeReason`에 적는다. 브라우저가 다른 컴퓨터에 있으면 `--device-code`로 직접 고른다. `--no-open`과 `--no-wait`도 기기 코드를 쓴다. 터미널이 없으면 `pending`을 바로 반환하므로 사용자에게 주소와 코드를 보여 준 뒤 `auth wait`를 실행한다. `auth wait`는 서버의 poll 간격과 slow-down을 따르며 Ctrl-C 시 남은 요청을 보존한다.

어느 방식이든 요청은 5분 동안 유효하다. device secret, 승인 결과 코드, access/refresh token은 출력하지 않는다. 설계와 남는 위험은 [앱 경계 설계](APP-BOUNDARIES.md#cli-로그인-승인)에 있다.

설정 루트는 `MIY_CONFIG_DIR`를 우선하고, Unix는 `$XDG_CONFIG_HOME/miy` 또는 `~/.config/miy`, Windows는 `%APPDATA%\miy`를 사용한다. Windows와 WSL의 자격증명을 자동 공유하지 않는다. 프로젝트에는 연결 이름만 기록하고 토큰을 두지 않는다.

Access token은 최대 15분, 회전하는 refresh 세션은 최대 30일이다. 원본 origin/user에 묶인 자격증명을 OS 저장소와 보호된 fallback에 보관한다. 프로젝트 소스나 일반 출력에 저장하지 않는다. 프로세스 간 잠금으로 갱신을 직렬화하며 갱신 응답이 유실되면 사용한 refresh token을 반복 제출하지 않고 다시 로그인한다. 서버의 Core `users.enabled` 검사는 상위 IdP 비활성화가 이미 전파됐다는 증거가 아니다. 실제 원천과 전파 지연은 별도 검증한다.

```sh
miy auth sessions list --limit 20
miy --yes auth sessions revoke SESSION_UUID
miy auth logout
# 원격 철회를 시도하지 않고 로컬 저장만 제거할 때에만:
miy auth logout --local-only
miy --yes context remove work
```

로그아웃은 원격 철회 확인과 로컬 삭제 결과를 구분한다. `context remove`는 로컬 연결만 제거하고 원격 세션이나 앱 데이터를 삭제하지 않는다. 원격 철회가 필요하면 context 제거 전에 logout 또는 sessions revoke를 실행한다.

공유 단말에서는 계정을 바꾸기 전에 이전 계정에서 로그아웃한다. 계정을 전환해도 이전 계정의 연결은 남을 수 있다. CLI 0.36.0은 전환 사실을 `accountChanged`와 `previousAccountNotice`로 알려 준다.

같은 서버와 계정에 다시 로그인할 때 CLI 0.35.1은 이전 세션을 자동으로 종료하지 않는다. CLI 0.36.0은 새 로그인을 저장한 뒤 교체된 세션의 종료를 시도한다. `data.previousSession.status`가 `revoked`이면 종료가 확인됐고, `unchanged`이면 세션 ID가 같다. 교체 결과가 없거나 `unconfirmed`이면 새 연결을 유지한 채 `miy --context CONTEXT auth sessions list`로 전체 세션 ID를 비교한다. 별도 연결에서 승인한 세션은 그대로 유지된다.

### 관리자 CLI 세션 관리

관리 콘솔은 사람별 운영 배포 권한을 주거나 거둘 때와 설치별 요청 권한을 바꿀 때 최근 10분 안에 인증했는지 확인한다. 코어 0.36.0(schema 59)이 개인 CLI 요청에 적용하는 10분 검사는 사람별 운영 배포 권한의 부여·회수에 적용한다. 서버는 현재 관리자 권한도 다시 확인한다.

`cli_reauthentication_required`가 나오면 변경은 저장되지 않았다. `miy context list`로 업무 포털을 확인하고 같은 연결에서 `miy auth login`을 실행한다. 승인 화면에서 **다시 로그인**으로 관리자 본인 인증을 마치고 새 요청을 승인한다. 계정·앱·환경·받는 사람을 다시 확인한 뒤 필요한 변경만 제출한다. 승인 버튼을 누른 시각이나 CLI가 갱신된 시각으로 기한을 계산하지 않는다. 기준 시각이 없는 예전 세션도 이 변경에는 새 로그인이 필요하다.

관리 작업은 관리자 본인이 통제하는 계정과 단말에서 수행한다. 대상 서버와 계정을 확인한 뒤 작업을 마치면 `miy auth logout`으로 원격 철회 결과까지 확인한다. 다른 기기의 세션은 `miy auth sessions list --limit 20`에서 확인한다. 응답의 `nextCursor`가 있으면 같은 명령에 `--cursor NEXT_CURSOR`를 붙여 다음 목록을 확인한다. `miy --yes auth sessions revoke SESSION_UUID`로 대상 세션만 철회한다. `--local-only`로 로그아웃하거나 로컬 연결만 지우면 원격 세션이 남을 수 있다.

### CLI와 브라우저 인증 경로

`wrong_login_surface`가 나오면 `miy context list`에서 dev 포털을 선택했는지 확인하고 업무 포털로 연결을 바꾼 뒤 새로 승인한다. 설치별 주소를 추측하지 않는다.

CLI context·API의 대표 주소는 prod 포털이며 로그인 승인만 콘솔 세션으로 처리한다. CLI가 여는 `/cli/authorize/{id}`와 `/cli/device/{id}`는 서버가 설정된 콘솔의 승인 페이지로 고정 리디렉션한다. 임의 목적지나 토큰을 URL에 넣지 않는다. 로그인 시작·교환·갱신은 비브라우저 경로로 제공한다. 0.5 이전 CLI의 legacy 로그인은 종료했으므로(410 `cli_upgrade_required`) 업그레이드 후 `miy auth login`을 다시 실행한다. `miy-web` OIDC client에는 prod/dev/console 세 출처의 정확한 callback/logout URI를 등록한다. 개발 단계의 후속 변경에 구 형식 호환을 요구하지 않는다. 게시 버전과 후보 출처는 [CLI 릴리스](CLI-RELEASE.md)를 따른다.

## 기존 앱에 빈 프로젝트 연결

기존 릴리스의 소스를 이어서 개발할 때는 [릴리스에서 개발 이어가기](#릴리스에서-개발-이어가기)를 따른다. 이미 로컬 소스가 있으면 프로젝트에서 `miy --app-instance UUID app bind`를 사용한다.

기본 템플릿으로 새 작업본을 만들어 기존 dev 앱에 연결하려면 먼저 `miy app list`의 소유자, 앱 키, UUID를 확인한다. CLI 0.28.1에서 아래 명령을 사용한다. 지정한 UUID와 키가 다르거나 dev 조회 권한이 없으면 프로젝트를 쓰기 전에 거부한다.

```sh
miy --app-instance UUID app init ./project --id APP_KEY --name '표시 이름'
miy --project ./project component sync
miy --project ./project app check --harness-only
miy --project ./project app dev-context
```

이전 CLI 0.28.0은 `app init`의 UUID를 저장하지 않는다. 이 버전에서는 UUID 없이 생성한 뒤 `miy --project ./project --app-instance UUID app bind`를 실행한다. 두 경로 모두 기존 등록과 배포, 데이터를 유지한다. 기본 템플릿에 기존 소스가 없으므로 새 앱으로 다시 등록하거나 이 템플릿을 기존 앱 위에 배포하지 않는다.

## 새 앱 준비와 등록

```sh
miy --context work app init ../miy-apps/my-app --id my-app --name '내 앱'
cd ../miy-apps/my-app
.miy-tools/miy component sync
.miy-tools/miy doctor --for develop
.miy-tools/miy app register
# 개인용 앱을 특정 사용자에게 공유할 때 관리자 context에서 실행한다.
miy user list
miy --app my-app grant set --user USER_ID --permission use --environment dev
```

miy.works의 CLI 0.27 이상은 첫 등록에서 개인용·공용을 묻는다. 자동화는 `miy app register --dev-visibility private` 또는 `miy app register --dev-visibility shared`를 사용한다. 등록자가 dev에 배포하면 공용 앱은 로그인한 사내 사용자의 dev 목록에 표시된다.

로그인 후 **내 설정**에서 본인의 현재 주 소속과 활성 수동 그룹을 확인한다. 조회에 실패하면 다시 불러온다. 이름이나 이메일 초안은 그대로 남는다. 소속과 그룹 변경은 관리자에게 요청한다.

사람은 Core에 등록된 뒤에만 로그인할 수 있다. 관리자가 콘솔 **사용자·조직 → 사용자 → 가입 신청·초대**에서 초대 링크를 만들어 전달하면 받은 사람이 직접 계정을 만들고 그 순간 등록된다. 비밀번호를 잊으면 **계정 목록 → 해당 사용자 관리 → 비밀번호 재설정 링크**를 선택한다([계정 발급](ACCOUNTS.md)). 계정 링크가 설정되지 않은 서버에서는 운영자가 [SETUP §8의 내부 Keycloak API 절차](SETUP.md#8-기동-확인과-첫-로그인)로 계정을 만들고 관리자가 **로그인 서버 계정 직접 등록**에 그 UUID와 표시 이름을 입력한다. 공개 `/identity`는 로그인 경로만 허용하며 Keycloak master 관리 화면은 열지 않는다. 계정 목록에서 한 명의 **관리**를 열어 관리자 지정, 개발자 역할, 사용 중지를 바꾼다. 등록만으로는 앱 권한이 생기지 않는다. API는 `POST /api/v1/users`, `PATCH /api/v1/users/{id}`, `GET·POST /api/v1/account-links`이며 CLI 명령은 `user list`만 있다.

선택한 context가 있으면 init이 프로젝트에 그 연결 이름을 기록한다. context 없이 로컬 프로젝트를 생성할 수 있지만 원격 작업 전에는 context를 추가·선택하고 로그인해야 한다. 활성 사용자가 새 앱을 등록하면 작성자에게 해당 앱의 dev/develop 권한이 즉시 부여된다. 공유와 prod/deploy는 별도 권한으로 관리한다.

`doctor --for develop`의 기본 runtime은 native다. manifest·번들·CLI 지침·컴포넌트 잠금, Rust/Node/pnpm/Git, 실제 Rust 링크와 프로젝트 MCP 시작을 검사한다. Docker 버전·Linux 모드·엔진/서버 아키텍처 검사는 `--runtime docker`를 명시했을 때 추가한다. 필수 검사 실패는 exit 7과 개별 결과로 반환한다. 새 앱은 로그인 후 component sync를 먼저 해야 컴포넌트 검사를 통과할 수 있다.

생성기는 SDK·지침·스킬과 프로젝트별 [MCP 설정](#프로젝트-mcp-연결)을 제공한다. 호환 CLI로 `app setup`을 실행하면 프로젝트 실행 파일·설정·CLI 지침을 함께 갱신한다. 일반 `codex` 또는 `claude`로 앱 폴더를 열고 각 클라이언트의 프로젝트 신뢰/MCP 승인을 정상적으로 진행한다. 전역 모델·권한 설정을 우회하지 않는다. 루트 `miy mcp` stdio 서버는 선택한 CLI context/session으로 계약과 허용된 API·컴포넌트 목록을 읽는다. API 사용 지침과 실제 배포 실행을 구분한다.

### 프로젝트 MCP 연결

설치한 버전의 `miy --output json app setup`에서 `data.mcpConfiguration.clients`, `data.cline`, `data.hermes`를 먼저 확인한다. 새 앱은 `app init`의 응답에도 같은 정보가 있다. 아래는 **공개 CLI 0.28.1과 지침 1.6.10** 기준이다. 0.28.0은 Codex와 Claude Code의 설정만 생성한다. 이전 Linux 검증본을 쓰고 있다면 같은 버전으로 표시돼도 [공개 설치기](#cli-업데이트와-mcp-갱신)로 갱신한다.

| 클라이언트 | 앱 루트에서 연결하는 방법 |
| --- | --- |
| Codex · Claude Code · Pi | 각각 `.codex/config.toml` · `.mcp.json` · `.pi/mcp.json`을 읽는다. 프로젝트 신뢰와 도구 승인을 확인한다. |
| [OpenCode v2](https://opencode.ai/docs/mcp-servers/) | `.opencode/opencode.json`에서 `mcp.servers.miy_app`을 읽는다. `codemode: false`로 MIY 도구를 직접 노출한다. [2.5.1 검증](releases/miy-works-0.28.1-2026-12-15.json)에서 `opencode mcp list`가 비어 있어도 `opencode run`은 연결됐다. 대화에서 `miy_app`의 `get_cli_help`에 `app source checkout`을 요청해 확인한다. |
| [Kilo CLI](https://kilo.ai/docs/automate/mcp/using-in-kilo-code) | `.kilo/kilo.json`의 `mcp.miy_app`을 사용한다. OpenCode v2와 JSON 구조가 다르다. |
| [Cline CLI](https://github.com/cline/cline/blob/main/docs/mcp/mcp-overview.mdx) | 앱 디렉터리에서 `cline.environment`를 해당 프로세스에만 적용한다. 이번 실행에서는 이 앱의 MIY 서버만 사용한다. |
| Hermes | `hermes.connect` 인수를 확인한 뒤 대상 프로필에서 실행한다. 프로젝트 전환 시 경로를 다시 확인한다. |

Linux에서 Cline CLI를 실행하는 예시다. 전역 프로필이나 셸 시작 파일을 수정하지 않는다.

```sh
CLINE_MCP_SETTINGS_PATH="$PWD/.miy-tools/cline-mcp.json" cline
```

다른 앱으로 전환하거나 폴더를 옮긴 뒤에는 새 경로에서 호환되는 전역 CLI로 `miy app setup`을 실행한다. 자동 설정 파일의 다른 서버는 유지한다. 같은 이름의 다른 명령이 있으면 사용자가 충돌을 검토해야 한다. 설정 파일은 Git과 빌드에 포함하지 않는다.

`miy --output json app check --harness-only`의 `data.projectFingerprint`를 MCP의 `get_contract({})`와 비교한다. 등록한 앱은 이 값을 `expectedProjectFingerprint`로 전달해 `get_development_context`를 호출하고 `target.appInstanceId`가 `miy app dev-context`와 일치하는지 확인한다. 파일과 CLI 진단만으로 에이전트의 실제 도구 연결을 판정할 수 없다.

## 공식 앱 공급과 설치

이 절은 Core·CLI **0.13.0**, core schema 25부터 적용한다. 카탈로그에 등록한 제품과 실제 배포한 릴리스는 따로 확인한다. `miy app list`와 `app status`의 `app.distribution`은 제품 분류이고, 설치 행의 `distribution`은 서버가 검증한 해당 릴리스의 분류다. 값은 `default_official`(기본 제공), `optional_official`(공식 업무), `organization`(조직 제작)이다. `kind`는 실행 형식이다. 조회는 기존 사용자·환경 권한을 따른다.

관리자는 콘솔 **테스트 영역 또는 운영 영역 → 공식 앱 → 앱 이름 → 설치 및 릴리스**에서 환경별 설치 버전과 사이트 카탈로그의 최신 버전을 비교한다. 공급자가 게시한 커밋·아카이브 해시·버전이 일치하는 서버 빌드를 준비하면 담당자가 **테스트 환경에 설치**하거나 **업데이트**할 수 있다. 게시 전과 빌드 준비 전에는 각각 해당 상태가 표시된다. 검증 결과를 기록한 테스트 릴리스는 운영 탭에서 대상과 버전을 확인한 뒤 승격한다. 중지·제거된 설치의 상태는 유지한다.

후보 설치 도구(`scripts/official-apps.py`)는 선택한 공식 제품의 ID를 현재 컨텍스트의 `miy app list`에서 찾아 UUID로 설치·업데이트·승격한다. 모든 대상의 UUID를 확인한 다음 첫 작업을 시작한다. 목록에 보이지 않으면 사이트의 카탈로그 동기화와 현재 계정의 관리 범위를 확인한다. 같은 키의 개인 앱은 공식 제품으로 선택하지 않는다.

아래 CLI 도구를 사용할 때는 UUID를 지원하는 CLI에서 `--app board --app-instance <이 사이트 게시판 UUID>`처럼 대상 공식 앱을 명시할 수 있다. UUID는 `miy --output json app list`의 공식 제품 `appInstanceId`다. 공급자는 게시할 커밋에서 `miy --output json app source-pin`으로 소스와 SDK 호환성을 검증한다. 사이트 카탈로그를 동기화한 뒤 그 커밋에서 사이트와 인스턴스를 명시해 `miy app build`를 실행하면 콘솔에서 설치할 빌드가 준비된다.

1. **공급자**는 독립 앱 Git 저장소에서 릴리스할 버전을 커밋한다. 해당 앱 폴더에서 `miy --output json app source-pin`을 실행하면 실제 서버 빌드와 같은 방식으로 계산한 `data.appId`, `version`, `sourceCommit`, `archiveSha256`을 얻는다. 같은 ID의 `releases`에 뒤의 세 필드를 추가해 검토한 카탈로그를 공급한다. 앱의 manifest나 빌드 요청자가 공식 지위를 부여할 수 없다.
2. **서버 운영자**는 신뢰한 카탈로그를 선택해 설치 호스트의 `MIY_STATE_DIR`을 지정한 셸에서 `MIY_BINARY="$MIY_STATE_DIR/bin/miy-server" bash scripts/run-service.sh catalog-sync --file /path/to/catalog.json`을 실행한다. 서버 실행 파일의 설치 경로가 다르면 해당 절대 경로를 지정한다. `scripts/up.sh`는 서버를 시작한 뒤 `registry/apps/catalog.json`을 동기화하며, 운영자가 `MIY_OFFICIAL_APP_CATALOG`로 다른 파일을 지정할 수 있다. 동기화는 제품·버전을 누적 반영하고 같은 버전의 소스 변경이나 기존 조직 앱·등록·권한 충돌은 전체 거절한다. 직원 권한, 설치 데이터, 실행 상태와 현장에서 수정한 제품 이름은 보존한다.
3. **설치 담당자**는 같은 카탈로그와 그 커밋으로 체크아웃한 소스를 준비한다. 아래는 저장소 루트에서 실행하는 예다. `--sources` 아래 폴더 이름은 앱 ID이고, 단일 앱은 `--app planner --source /path/to/worktree`도 사용할 수 있다. 모노레포의 서로 다른 커밋이 필요하면 앱별 Git worktree를 준비한다. 게시된 버전이 없는 제품은 `plan`에서 `unreleased`로 표시된다.

```bash
python3 scripts/official-apps.py plan --catalog /path/to/catalog.json
python3 scripts/official-apps.py install --context work --catalog /path/to/catalog.json --sources /path/to/official-apps
python3 scripts/official-apps.py install --context work --catalog /path/to/catalog.json --app pms --source /path/to/pms
python3 scripts/official-apps.py update --context work --catalog /path/to/catalog.json --app planner --source /path/to/planner --version 1.1.0
```

`install`은 기본 제품 또는 `--app`으로 명시한 제품을 dev에 준비한다. 한 회사에서만 PMS를 기본 구성에 포함하려면 `--app planner --app messenger --app pms`처럼 원하는 목록을 지정한다. 기존 설치를 다시 시작하거나 갱신하지 않는다. `update`는 실제로 실행 중인 dev 설치를 명시적으로 갱신한다. 개발자는 허용된 계정으로 dev에서 동작과 데이터 보존을 시험하고, 해당 릴리스 UUID와 검사 결과가 든 [인수 보고서](#인수-기록-prod-승격과-수명주기)를 제출한다. 운영 배포 담당자는 검증한 동일 UUID를 선택한다.

```bash
miy --context work --app planner app accept --note '실제로 확인한 결과 요약' --report /path/to/acceptance.json
python3 scripts/official-apps.py promote --context work --catalog /path/to/catalog.json --app planner --release RELEASE_UUID --confirm-prod
```

권한이 다른 개발·운영 담당자가 인수와 승격을 나눠 수행할 수 있다. 회사에서 중지한 앱과 정지·제거된 설치는 기본 설치·업데이트로 되살리지 않는다. 확인 중에 상태가 바뀌면 새 상태를 읽고 다시 판단한다. 공식 릴리스의 DB 변경은 검증된 dev 릴리스 배포로 적용한다. 같은 스키마의 공유 dev DB 개발, 또는 `miy app dev --runtime docker --database local`을 사용할 수 있다. 직원 입장과 연결 승인은 [코어 권한 계약](CORE-PERMISSIONS.md#확정-권한-행렬)을 따른다.

첫 설치가 도중에 실패해 설치 행만 남았으면 `install` 재실행도 실패 상태를 보고한다. 작업 중이면 `inspect`에 표시된 `job watch`로 완료를 기다린다. 실패한 작업은 출력의 `inspect`로 원인을 확인하고, 재시도할 수 있으면 `reviewRetry`의 `--dry-run`으로 영향을 확인한다. 이 과정에서 도구가 배포나 재시작을 자동으로 요청하지 않는다.

공식 dev 배포가 릴리스 등록 후 실패하면 후임 개발자도 해당 앱의 dev 배포 권한으로 같은 이미지를 다시 사용할 수 있다. 해당 앱·dev 환경에 `read`와 `deploy`를 위임받은 에이전트도 자신의 CLI context에서 같은 절차를 따른다. `job get`의 `releaseId` 또는 설치 도구의 `attemptedReleaseId`를 확인한다. 다음 두 명령은 앱 소스와 최초 담당자의 로컬 빌드 영수증 없이 실행할 수 있다.

```bash
miy --context work --app planner app deploy --environment dev --release RELEASE_UUID --dry-run
miy --context work --app planner app deploy --environment dev --release RELEASE_UUID
```

설치 도구의 JSON은 UTF-8이다. CLI 빌드가 끝난 뒤 로컬 영수증 저장에 실패하면 오류의 `recoveryCommand`에 담긴 `job resume`으로 영수증을 복원한다. 자동화에서는 이 객체의 실행 파일과 인수 배열을 사용한다.

## 공용 컴포넌트 설치와 업데이트

[프로젝트·업무 예제](../examples/common-work/README.md)는 공용 UI에 사용자·그룹 선택, 공유, 첨부를 연결하는 방법을 보여 준다. 실행 프레임과 앱 모듈이 SDK를 따로 불러올 수 있다. 브라우저에서는 SDK가 제공하는 `isApiError(error)`로 오류를 판별한 뒤 HTTP 상태와 오류 코드를 확인한다.

```sh
miy component list
miy component show ui --version 1.0.1
miy component sync
miy component add COMPONENT --version X.Y.Z
miy component update COMPONENT --version X.Y.Z
miy component check
```

Sync는 고정 버전을 복원하며 자동 업그레이드하지 않는다. Add/update는 명시적 변경이다. `platform-components/`와 잠금을 앱 저장소에 포함하고 업무 확장은 `web/src` 등에 둔다. `@miy/components/NAME`으로 import하며 기본 UI 별칭은 `@miy/ui`다. 관리자 `component publish PATH`는 새 불변 패키지를 게시할 뿐 실행 앱을 갱신하지 않는다. 컴포넌트 변경도 검사·버전·커밋·빌드·배포를 거쳐 반영한다.

## 로컬 개발, 빌드와 dev 배포

프로젝트 폴더에서 `miy component sync` 뒤 `miy doctor --for develop`을 실행한다. CLI 0.28.1의 `gitCommitIdentity`는 Git이 작성자와 커미터를 결정할 수 있는지 확인한다. 미설정이어도 미리보기는 가능하다. 첫 커밋 전에 저장소에서 본인의 이름과 이메일을 지정한다. 진단은 [Git의 식별자 확인 명령](https://git-scm.com/docs/git-var)을 사용하며 이름·이메일을 결과에 넣지 않는다.

같은 템플릿으로 만든 앱들은 Rust 패키지와 실행 파일 이름이 같다. 이 후보의 `app check`와 native `app dev`는 각 프로젝트의 기본 `target`을 유지하고 [Cargo의 외부 출력·중간 빌드 경로](https://doc.rust-lang.org/cargo/reference/config.html#buildtarget-dir)에는 작업본별 하위 폴더를 만든다. 수동으로 `cargo`나 `pnpm api:generate`를 실행할 때는 앱마다 다른 경로를 쓰거나 공유 폴더 설정을 해제한다.

| 방식 | 개발 PC에 필요한 도구 | 실행·DB 위치 |
| --- | --- | --- |
| 기본 `app dev` | Rust와 네이티브 링크 도구, Node, 프로젝트 지정 pnpm, Git. Windows는 MSVC·Windows SDK | 로컬 Rust·React preview, 서버의 해당 앱 dev DB. Docker Desktop·WSL·로컬 PostgreSQL 불필요 |
| `app dev --runtime docker` | 위 개발 도구와 Linux 컨테이너용 Docker | 로컬 컨테이너, 기본은 서버 dev DB. 별도 DB는 `--database local`을 명시 |
| `app build` | CLI·Git·서버 로그인, 서버의 `app.builds.v1` | 서버 Docker에서 검사·빌드. PC의 Docker·Rust·Node·SSH 불필요 |

앱을 등록한 개발자는 `miy app dev`로 로컬 서버와 dev DB 연결을 엽니다. 미리보기 주소를 열면 해당 브라우저의 dev 포털 로그인으로 앱에 들어갑니다. 기존 로그인은 그대로 사용합니다. 첫 dev 설치 전에는 브라우저 사용자에게 개발 권한이 필요하고, 설치 후에는 dev 앱 사용 정책을 적용합니다. 디렉터리와 파일은 해당 dev 릴리스의 승인도 확인합니다. 두 사용자의 결재는 같은 로컬 주소를 서로 다른 브라우저 프로필에서 열어 검증합니다. 기존 프로젝트는 최신 전역 CLI로 `miy app setup`을 실행하고 미리보기를 다시 시작합니다.

CLI 0.21.1의 로컬 미리보기는 프로젝트·SDK·지침·컴포넌트·마이그레이션을 검사하고 잠금 파일에 맞춰 의존성, 미리보기 UI, 백엔드를 준비한다. Docker와 Node 프로필은 실행에 필요한 앱 빌드도 수행한다. 전체 Rust 테스트, 타입 검사와 OpenAPI 대조는 게시 전에 `miy app check`로 실행한다. `app check --harness-only`가 `guidance.setupRequired: true`를 돌려주면 전역 `miy app setup`으로 지침을 갱신한다. 미리보기 주소는 실행 터미널과 프로젝트의 `.miy/preview.json`의 `url`에서 확인한다.

서버는 **자신이 빌드한 이미지만 실행한다.** 로컬에서 배포용 이미지를 만들거나 이미지를 올리는 경로는 없다(CLI 0.11.0부터). 로컬 테스트는 `app dev`로 하고, 서버에 올릴 것은 커밋한 소스를 `app build`로 서버에서 빌드한다. 로컬 preview(native·Docker)의 결과물은 배포할 수 없다. CLI 0.28.1의 미리보기는 기존 서버 빌드 영수증을 유지한다. 소스가 바뀌면 이전 영수증은 여전히 배포에 쓸 수 없다. 0.28.0에서 미리보기 실행으로 영수증이 사라진 경우 같은 커밋과 계정에서 `miy job resume BUILD_ID --environment dev`로 복구한다.

```sh
miy app fmt
miy app check
miy app dev --no-open
# 작업 종료 시 별도 터미널에서:
miy app dev-stop
# 변경된 앱 버전을 manifest에 반영하고 소스를 커밋한 다음:
miy app build --no-wait
miy job watch BUILD_JOB_UUID --timeout 1800
miy job logs BUILD_JOB_UUID --after 0
miy app deploy --environment dev --dry-run
miy app deploy --environment dev --no-wait
miy job watch DEPLOY_JOB_UUID --timeout 600
miy app status
```

Check는 프로젝트 Rust 테스트와 프런트 도구를 실행하고 의존성·빌드 산출물을 쓴다. 정적 검사 통과가 실제 브라우저·DB 인수를 대신하지 않는다. 기본 Dev는 작업 트리를 빌드하여 네이티브 백엔드·게이트웨이·DB 터널을 loopback에서 실행하고 서버의 해당 앱 개발 DB에 연결한다. 변경 파일을 자동 재빌드하는 HMR은 제공하지 않으므로 수정 후 중지·재실행한다. 같은 플랫폼 주소의 WS/WSS 터널을 사용하며 로컬 SQL에 운영 DB·관리자 권한을 제공하지 않는다. 앱당 한 개발 세션만 허용하며, `app dev-stop`으로 연결을 해제한 후 개발 배포하면 같은 DB와 데이터를 사용한다. 연결 실패 시 로컬 DB로 자동 전환하지 않는다. 별도 로컬 DB가 필요한 경우에만 `app dev --runtime docker --database local`을 명시한다. 종료는 소유 프로세스·컨테이너를 정리하고 DB·기존 로컬 볼륨은 보존한다. 스키마 변경은 서버가 적용하며 변경된 이전 SQL 이력을 거부한다. 준비/종료 대기는 성공 완료와 구분한다.

Docker runtime의 서버 DB 연결에는 컨테이너에서 접근 가능한 서버 IP·도메인이 필요하다. 이 조합에서는 `localhost`, 루프백·미지정 IP를 빌드·DB 요청 전에 거부한다. 기본 native runtime에는 이 Docker 주소 제한을 적용하지 않는다. PostgreSQL 쿼리 취소 패킷은 지원하지 않으며 연결 종료 또는 `app dev-stop`을 사용한다. 이미 진행 중인 장시간 서버 마이그레이션은 중지 요청·CLI 대기 시간과 별개로 완료를 기다릴 수 있다. 임시 접속 권한의 만료와 마이그레이션 작업 취소는 구분한다.

### 미리보기 데이터가 남는 위치

| 실행 | 앱 SQL과 첨부 파일 | 중지 후 |
| --- | --- | --- |
| `miy app dev` 또는 `--runtime docker --database server` | 해당 앱의 서버 dev DB와 dev 설치의 Storage | dev 배포에서도 같은 데이터 사용 |
| 이전 CLI 0.28.0의 `--runtime docker --database local` | SQL은 로컬 Docker, 첨부는 서버 dev | 로컬 DB에서 만든 첨부도 dev 파일 한도에 포함 |
| CLI 0.28.1의 `--runtime docker --database local` | SQL과 첨부는 현재 작업 폴더·서버·앱 인스턴스·개발 계정에 묶인 로컬 Docker 볼륨 | 같은 조건으로 재실행하면 다시 사용 |
| prod 승격 | 운영 설치의 별도 DB와 Storage | dev 데이터는 함께 이동하지 않음 |

로컬 파일을 시험할 때 시작 출력 또는 `.miy/preview.json`의 `fileStorage`가 `local-only`인지 확인한다. 값이 없으면 파일까지 분리된 것으로 판단하지 않는다. SQL에 접근하는 앱 계정과 파일 저장 계정은 서로의 스키마를 읽을 수 없다. 미리보기 사용자의 로그인과 권한, 디렉터리, 승인된 앱 연결은 dev 서버를 사용한다. 파일은 dev 설치의 현행 승인과 사용자 권한을 재확인해야 한다. 서버가 확인에 응답하지 못하면 파일 작업을 거부한다. 운영 승격에 앞서 설치별 출처, 서버의 저장 한도와 대용량 다운로드 링크는 배포된 dev에서도 시험한다.

이전 CLI가 폴더만으로 만든 로컬 볼륨과 원격 첨부는 자동으로 이전하거나 삭제하지 않는다. 보존이 필요하면 전환 전에 이전 CLI에서 데이터를 내보낸다. `local-db` 설정이 든 `.miy` 디렉터리는 Git과 앱 빌드 대상에서 제외하고 원래 사용자만 읽도록 한다. 동명의 기존 볼륨에서 설정을 잃어버렸을 때 새 자격증명을 덮어쓰지 않는다.

현재 소스의 Unix 네이티브 미리보기는 Ctrl-C와 종료 요청을 받으면 실행 중인 앱을 정리한다. 터미널 종료 신호를 무시한 채 시작한 경우에는 그 설정을 유지한다. 실행기가 강제로 종료되면 앱이 남아 있을 수 있다. `preview_cleanup_failed`가 나오면 프로젝트 폴더에서 `lsof .miy/preview-run.json`과 오류가 안내한 백엔드 포트로 소유 프로세스를 확인한다. PID는 재사용될 수 있다. 실행 파일과 작업 폴더가 자신의 앱인지 확인한 뒤 해당 프로세스만 정상 종료하고 `miy app dev-stop`을 다시 실행한다. 잠금 파일이나 실행 표식을 임의로 지우지 않는다. 이 동작은 게시 CLI와 구분한다.

CLI 0.28.1에서 Docker 미리보기를 종료하면 현재 폴더의 소유 표시를 확인한 컨테이너와 빈 전용 네트워크를 정리한다. 로컬 PostgreSQL은 정상 종료를 기다린 후 컨테이너를 제거한다. 로컬 볼륨과 서버 데이터는 유지한다. 종료 도중에는 DB 컨테이너를 강제로 지우지 않는다. `preview_cleanup_failed`이면 Docker 연결과 해당 프로젝트 네트워크에 다른 컨테이너가 있는지 확인한 뒤 같은 폴더에서 `miy app dev-stop`을 다시 실행한다. `preview_network_unavailable`이면 Docker의 사용 가능한 주소 풀을 확인한다. 서버 dev DB를 사용하는 앱은 `miy app dev --runtime native --database server`로 개발할 수도 있다. `helper_cli_version_mismatch`는 게시된 서버 DB 터널 이미지가 클라이언트와 호환되지 않는 경우다. 같은 포털에서 제공하는 CLI를 사용하거나 native로 실행한다.

로컬 preview는 앱 하나의 `AppRoot`와 AppRuntime을 같은 loopback 문서에서 실행하며 원격 자격증명을 앱 코드에 전달하지 않는다. 원격 dev/prod의 설치별 출처 iframe 브리지를 재현하는 검사가 아니다. preview의 UI·API 성공과 원격 프레임의 DOM·자격증명·메시지 경계 인수를 구분한다.

`app build`는 깨끗이 커밋한 소스를 선택한 서버로 보내고, 서버의 Docker Engine이 서버 소유 빌드 절차로 검사·빌드한다. 잠긴 의존성만 받은 뒤 네트워크를 끊고 Rust 포맷 검사·테스트와 React 타입 검사·빌드를 실행하며, SDK·공용 컴포넌트 원본과 적용 SQL 이력을 확인한다. 이미지는 서버의 `runtimePlatform`용으로 만든다. 로컬 개발 세션을 종료하고 소스를 커밋한 뒤 실행한다. 기본은 완료까지 기다리고(`--timeout`, 기본 1800초) `--no-wait`는 접수한 빌드 작업을 바로 반환한다.

배포는 manifest·커밋·이미지·번들과 **서버 빌드 영수증**을 확인한다. 영수증이 없는 프로젝트(이전 CLI가 로컬에서 만든 이미지 포함)의 `app deploy`는 서버에 요청하기 전에 `server_build_required`로 끝나고 `miy app build`를 안내한다. 서버도 배포(dev)와 승격(prod) 접수·사전 점검·worker 실행에서 그 앱의 성공한 서버 빌드가 만든 이미지인지 다시 확인하며, 아니면 `server_build_required`로 거부한다.

빌드는 깨끗한 Git HEAD의 허용된 업무·SDK·migration·잠금 파일만 올린다. 인증 설정·`.git`·`.miy`·`.miy-tools`·빌드 산출물·`.env`·개인 키 파일을 제외하고 심볼릭 링크와 하위 저장소를 거부한다. 커밋했지만 이 범위 밖이라 보내지 않는 파일은 CLI가 올리기 전에 stderr로 이름을 알린다. 임의 업무 파일에 하드코딩한 비밀을 모두 찾는 기능은 아니다. 서버는 소스 크기·SHA-256·개발 권한·SDK/컴포넌트 원본·적용 SQL 이력을 검사한다. 빌드 자체는 개발 DB를 변경하지 않는다. 커밋 ID는 CLI가 제공한 출처이며 서명된 증명이 아니고, 실제 전송 바이트는 SHA-256으로 식별한다.

서버 0.36.0에서 `build_tests_failed`는 Rust 테스트 실행(문서 테스트 컴파일 포함), `build_compilation_failed`는 Rust 컴파일, `build_format_failed`는 Rust 형식 검사, `build_typecheck_failed`는 웹 타입 검사, `build_web_failed`는 웹 빌드 단계에서 발생한 실패다. 빌드 엔진이 단계를 알려주지 않거나 그 외 단계에서 실패하면 `build_failed`가 될 수 있다. `miy job logs BUILD_ID`로 원인을 확인한다.

빌드 영수증은 서버·사용자·앱·커밋·소스 해시·불변 이미지에 묶인다. 연결이 끊기면 `job resume REQUEST_OR_JOB_UUID --environment dev`로 원래 작업을 조회한다. 같은 소스·커밋·플랫폼의 진행/성공 작업은 재사용한다. 실패한 빌드의 resume은 원래 실패를 반환하며, 원인을 해결하고 커밋한 뒤 `app build`를 명시적으로 다시 실행해야 새 시도를 요청한다.

Dry-run은 예상 상태·계획된 변경·worker에서 남은 검사를 반환하고 runtime job을 생성하지 않는다. 실제 실행은 context/origin/user/app, 요청 키, payload, expected-state와 서버 빌드 영수증을 먼저 journal에 기록한다. 이미지의 `/miy`(manifest·build.json·migrations·ui)는 디렉터리와 일반 파일만 허용하며 10,000개·파일당 64MiB·합계 256MiB를 넘거나 링크·장치·파이프가 있으면 `invalid_image_contract`로 거부한다. 배포의 migration은 기본 잠금 대기 30초로 시작하고 서버의 전체 한도(기본 10분, `MIY_MIGRATION_TIMEOUT_SECONDS`)를 넘으면 중단·롤백되어 `migration_failed`가 된다. runtime 요청의 접수 여부 조회부터 재제출까지가 복구 대상이다.

이미 배포한 앱의 소스를 바꾸면 먼저 `miy app status --environment dev`의 배포 커밋과 작업본을 대조한다. 빠진 변경을 반영한 뒤 다음 빌드 전에 `manifest.json`의 `version`을 올린다. 숫자 세 부분을 점으로 구분하고 불필요한 앞자리 0은 쓰지 않는다. 예를 들어 서버 0.36.0은 `0.1.2`를 허용하고 `0.01.2`를 거부한다. 사전 점검에서 `canSubmit: true`여도 `fullyChecked: false`라면 워커에 남은 검사가 있다. 같은 버전으로 이미지나 공식 릴리스 구분이 다른 대상을 배포하면 `immutable_release_conflict`로 중단한다. 서버 0.36.0은 접수 전에 이 충돌을 검사하고 워커도 실제 이미지를 다시 확인한다. 작업이 생긴 경우 `miy job get JOB_ID`로 원인을 확인한다. 성공한 빌드에 올바른 버전 기록이 없으면 `build_version_missing`이다. 올바른 새 버전을 커밋하고 다시 빌드한다. `miy app status --environment dev`에서 실제 적용된 릴리스와 이미지를 확인한다.

개발 배포에서 별도로 검토할 영향이 없으면 서버는 `releaseImpact`와 해당 검사 항목을 생략한다. 제출 가능 여부는 `canSubmit`으로 확인한다.

서버 0.36.0의 배포 계획에서 `releaseImpact.alreadyRunning`이 `true`이면 같은 빌드가 dev에서 실행 중이다. 다시 배포하면 앱이 잠시 중지되고 교체된다. 의도한 재배포일 때만 실행한다. 제출할 수 없는 경우 `checks`에서 실패한 항목의 코드와 설명을 확인한다.

**dev에 이전 버전을 다시 배포할 때**는 현재 설치 버전과 대상 버전을 먼저 확인한다. 서버 0.36.0과 CLI 0.36.0이 모두 하향 검사를 지원하는 경우 아래 절차를 쓴다. 서버와 CLI 버전을 따로 확인한다. 필요한 확인을 제공하지 않는 조합에서는 하향 배포를 중단한다.

1. `miy --output json app deploy --environment dev --dry-run`의 출력을 앱 저장소 밖에 저장한다. `data.releaseImpact.versionDowngrade`의 `current`와 `requested`를 대조한다. `canSubmit`이 거짓이거나 하향인데 버전 경고가 없다면 중단한다.
2. 앱 코드만 이전 버전으로 돌아가며 DB의 데이터와 적용한 마이그레이션은 되돌아가지 않는다. 스키마가 맞지 않으면 배포가 거부될 수 있다. 의도한 하향인지 확인한 뒤에만 `miy app deploy --environment dev --if-current @/path/to/plan.json`으로 같은 계획을 지정하고 승인한다. `--yes`만으로는 하향할 수 없다.
3. `job retry`는 해당 작업의 새 `--dry-run` 계획을 사용한다. 응답이 끊기면 `miy job resume REQUEST_OR_JOB_UUID --environment dev`로 원래 작업을 먼저 조회한다. HTTP MCP는 `preview_dev_deployment`가 반환한 `input`과 `expectedState`를 유지하고 사용자가 하향을 명시적으로 승인한 경우에만 `deploy_dev_build`에 `confirmed=true`를 전달한다.

현행 runtime 명령은 `runtime.preflight.v2`를 요구한다. 이 계약은 실행 앱 상태에 더해 독립적인 DB 식별자와 스키마 변경 이력을 비교한다. 이전 CLI나 서버 조합은 capability 오류로 업그레이드를 안내하며, 알 수 없는 상태를 무시하고 배포하지 않는다.

빌드 큐가 가득 찬 경우처럼 서버가 접수를 거절했고 해당 요청에 서버 작업이 없다고 확인되면, 원인을 해결한 뒤 같은 커밋에서 `app build`를 다시 실행한다. 응답이 유실되거나 서버가 소스를 수신 중인 경우에는 `job resume`으로 원래 요청을 이어간다. CLI는 전송에 필요한 동안에만 소스 tar를 보관하고 서버의 수신 또는 확정 거절을 확인하면 이를 정리한다.

### 릴리스에서 개발 이어가기

CLI 0.28.1에서 `miy app status`의 dev 설치와 `miy app accept --dry-run`의 `target`은 같은 기준으로 `sourceInLocalHistory`를 표시한다. 개인 앱은 프로젝트에 연결된 서버, 앱 키, 내부 ID와 인스턴스 UUID가 일치해야 한다. 값이 `true`면 해당 커밋이 현재 Git HEAD의 이력에 있다. `false`면 이 체크아웃에서 조상 커밋으로 확인되지 않았다. 값이 비어 있거나 필드가 없으면 판정에 필요한 연결, 커밋 또는 로컬 Git 이력을 먼저 확인한다. 같은 앱 키로 만든 새 저장소에는 원래 커밋 이력이 없을 수 있다. 이 값은 소스 내용 검증과 dev 인수 검사를 대신하지 않는다.

CLI 0.28.1의 `miy app source --help`에 `checkout`이 표시될 때 사용한다. 먼저 개인 계정으로 로그인한다. `miy app list`에서 앱 인스턴스 UUID를, `miy --app-instance INSTANCE_UUID app status`에서 원하는 환경의 릴리스 UUID를 확인한다. 해당 앱 dev의 `develop` 권한이 필요하다.

```sh
miy --context CONTEXT --app-instance INSTANCE_UUID --output json app source checkout --release RELEASE_ID --out NEW_DIRECTORY
```

- **상위 폴더만 준비한다.** 마지막 `NEW_DIRECTORY`는 CLI가 만든다. 빈 폴더라도 이미 있으면 `release_source_output_exists`로 거부한다. 다른 작업본을 덮어쓰거나 이름을 임의로 바꾸지 않는다. 서버가 보관한 원본 tar의 크기와 SHA-256, 앱 키와 보호 파일을 검증한다. `archiveSha256`은 원본 tar 기준이다.
- 새 디렉터리에는 빌드에 포함됐던 소스, 로그인 컨텍스트 이름과 앱 UUID 연결 정보를 둔다. Git 이력, 인증 정보, DB 내용과 첨부 파일은 포함하지 않는다. 개발 권한을 회수해도 이미 받은 파일은 로컬에 남는다.
- 코드·에이전트 지침·변경된 CLI 안내의 원본(`.miy/release-guidance/`)을 검토한 다음 새 디렉터리에서 Git을 초기화하고 첫 커밋을 만든다. 복원 명령은 프로젝트 코드와 Git을 실행하지 않는다. `upgradeRequired`가 참이면 깨끗한 작업본에서 전역 `miy app upgrade`로 SDK를 명시적으로 갱신한다.
- 현재 SDK라면 [프로젝트 MCP 연결](#프로젝트-mcp-연결)에 필요한 로컬 파일이 준비된다. Hermes는 `setup.hermes.connect` 인수를 확인하고 대상 프로필에 등록한다. `miy app check --harness-only`와 `miy app dev-context`로 앱 UUID와 환경을 확인한다. `miy app setup`은 기존 프로젝트에도 로컬 상태와 실행 파일의 Git·Docker 제외 규칙을 보강한다. 이미 Git에 기록된 파일은 자동으로 삭제하지 않는다.

Hermes에서 작업본을 바꿀 때는 기존 연결 교체와 도구 선택을 모두 확인하고 에이전트를 다시 시작한다. 취소해도 종료 코드가 0일 수 있다. 로컬 CLI 0.28.1에서 `miy --output json app check --harness-only`의 `data.projectFingerprint`를 읽고, 프로젝트 MCP의 `get_contract`가 반환한 같은 필드와 대조한다. `get_development_context`에 `expectedProjectFingerprint`로 전달하면 서버 조회 전에 다른 디렉터리를 거부한다. 같은 작업본과 같은 앱 인스턴스인지는 각각 확인한다. 이 값은 경로 비교용 해시이며 권한 증명이 아니다. HTTP MCP에는 작업 디렉터리 정보가 없다.

### 릴리스 소스 다운로드와 복구

`app.release-source.v1`을 제공하는 서버와 해당 명령이 있는 CLI를 사용한다. 서버는 성공한 빌드의 소스 tar를 앱·SHA-256별로 보관하며, 릴리스의 빌드 영수증으로 다운로드할 바이트를 찾는다. dev와 prod에서 같은 릴리스를 사용하는 경우 소스도 같다. 소스 접근은 해당 앱의 dev `develop` 권한과 위임되지 않은 로그인으로 제한된다.

```sh
miy --context CONTEXT --app APP --project /path/to/original/app app source upload --release RELEASE_ID
miy --context CONTEXT --app APP app source upload --release RELEASE_ID --archive original-build.tar
miy --context CONTEXT --app APP app source download --release RELEASE_ID --out release-source.tar
```

`--project`는 깨끗한 Git 작업본의 HEAD를 기존 빌드와 같은 방식으로 패키징한다. 생략하면 현재 앱 프로젝트를 사용한다. `--archive`에는 당시와 바이트가 같은 빌드 tar를 지정한다. 서버는 크기와 SHA-256이 영수증과 일치하는 복구만 받는다. `release_source_missing`이거나 저장된 tar의 크기 또는 해시가 달라 `release_source_bytes_invalid`가 발생하면 작업본이나 백업에서 원본을 올려 복구한다. 서버는 손상이 확인된 tar를 검증한 원본으로 원자 교체한다. 당시 빌드 영수증까지 없으면 `release_source_receipt_unavailable`이다. 수정한 소스는 `app build`와 새 릴리스로 배포한다. 다운로드는 서버 해시를 확인한 뒤 새 파일을 쓰므로 기존 파일은 보존된다.

```sh
miy job list --limit 20
miy job resume REQUEST_OR_JOB_UUID
miy --output jsonl job watch JOB_UUID --after EVENT_CURSOR
miy job get FAILED_JOB_UUID
miy job retry FAILED_JOB_UUID
```

응답 유실은 원래 요청을 먼저 조회한다. `job resume`만 조회 후 미접수인 원본 요청을 같은 키로 명시적으로 다시 보낼 수 있으며, 다시 보내기 전에 서버 빌드 영수증을 서버에서 재확인한다. 새 deploy를 반복해 불명확한 작업을 만들지 않는다. Watch의 Ctrl-C/timeout은 로컬 관찰만 끝내며 원격 작업을 취소하지 않는다. 터미널 runtime 실패는 타입이 허용한 transient 분류만 fresh preflight 후 `job retry`로 재시도한다. 빌드가 실패하면 runtime job이 없으므로 `job logs BUILD_JOB_UUID`로 원인을 확인하고 소스를 고쳐 커밋한 뒤 `app build`를 다시 실행한다.

상태의 release/image/version과 실제 배포 URL을 검사한다. 이전 릴리스가 실행 중이거나 job 접수만 성공한 상태를 새 배포 성공으로 보고하지 않는다. UI 변경 반영을 위해 플랫폼 코어를 재시작하거나 플랫폼 UI를 다시 빌드하지 않는다.

## 관리자 콘솔에서 작업 찾기

플랫폼 관리자가 콘솔에 들어오면 **개요**가 열린다. 승인 대기와 실행 이상을 먼저 확인하고, 항목을 눌러 해당 앱의 해당 환경으로 이동한다. **Ctrl+K** 또는 **⌘K**를 누르면 ‘초대’, ‘비밀번호’, ‘배포’, ‘복원’ 같은 작업 이름으로 메뉴를 찾을 수 있다. 검색 결과를 선택하면 작업 화면만 열린다.

| 하려는 일 | 어디에서 시작하나 | 확인할 내용 |
| --- | --- | --- |
| 릴리스 권한 검토 | 개요 → 릴리스 권한 승인 대기 → 권한 검토 | 환경·릴리스와 브라우저 기능, 디렉터리·파일 등 설치별 권한 |
| 사용자 초대와 계정 관리 | 사용자·조직 → 사용자 | 가입 신청·초대, 계정 목록, 직접 등록이 분리된다. [계정 업무별 절차](ACCOUNTS.md#관리자)를 참고한다 |
| 앱 입장 대상과 개별 권한 설정 | 앱·배포 → 앱·권한 → 앱 이름 → 접근 권한 | 동명이인은 계정 ID로, 같은 키의 앱은 소유자로 구분한다. 먼저 환경을 고른다. 전사 사용 정책은 전체 환경에서 바꾼다 |
| 설치 상태와 실행 제어 | 앱·배포 → 테스트 영역 또는 운영 영역 → 설치 목록 | 대상 앱의 실행 관리를 연다. 개발 앱의 검증 기록은 아래 승격 절차를 따른다 |
| 포털에 표시할 앱 분류 | 앱·배포 → 포털 런처 | 카테고리 추가와 삭제는 즉시 반영된다. 배치와 순서는 구성 저장으로 반영한다. 분류는 입장 권한에 영향을 주지 않는다 |
| DB 상태와 최근 작업 확인 | 운영 도구 → 데이터베이스 | 앱·소유자·환경별로 필터링해 상세를 연다. 삭제 요청에는 사전 확인, 대상 ID 입력과 사유가 필요하다 |
| 변경 이력과 신고 조회 | 운영 도구 → 감사 또는 지원 신고 | 행위자·기간 또는 신고 조건을 정해 조회한다 |

플랫폼 관리 권한이 없는 사용자는 자신의 관리 대상 앱으로 진입한다. 콘솔에서 업무 앱을 열면 해당 환경의 포털로 이동한다.

## 배포 전후에 앱 사용하기

1. 배포 전에는 [개발 포털](https://dev.miy.works/), 운영 배포 후에는 [업무 포털](https://portal.miy.works/)에서 **전체 앱**을 연다. 앱 이름을 누르면 실제 앱이 열린다. 콘솔 배포 검토의 **개발 앱 열기**와 **운영 앱 열기**도 같은 화면을 연다.
2. 시스템 관리자와 배포 관리자는 별도 입장 설정 없이 모든 활성 앱을 사용할 수 있다. 등록 소유자는 자기 앱의 두 환경을 사용할 수 있다. **운영에서 저장하면 운영 데이터가 변경된다.** 입력과 삭제 절차는 개발판에서 확인하는 것이 좋다.
3. **앱·배포 → 앱·권한 → 접근 권한**에서 일반 사용자의 입장 대상을 따로 확인한다. 관리자나 소유자가 앱을 열었다고 해서 다른 직원도 사용할 수 있는 것은 아니다. 사용자 전환으로 일반 사용자의 입장을 확인할 때는 역할에 따른 추가 실행 권한이 적용되지 않는다.

개인에게 등록된 앱 하나의 운영 배포 권한을 주면 그 사람은 모든 앱을 사용할 수 있는 배포 관리자가 된다. 실제 배포와 제어는 권한을 받은 앱에서만 가능하다. 마지막 운영 배포 권한을 회수하면 배포 관리자로서 추가된 사용 권한도 사라진다. [권한별 차이](CORE-PERMISSIONS.md#앱-실행과-소유자-권한)를 확인한다.

## 앱에서 마이크와 카메라 사용하기

녹음 앱에는 `manifest.json`의 `requestedPermissions` 배열에 `frame:microphone`을 추가한다. 카메라도 쓰는 앱만 `frame:camera`를 추가한다. 기존 항목은 유지한다.

```json
{
  "requestedPermissions": ["database", "frame:microphone"]
}
```

1. CLI와 코어를 모두 0.30.0 이상으로 [갱신](#cli-업데이트와-mcp-갱신)한다. 프로젝트에서 **새 전역 CLI**로 `miy --output json app check --harness-only`를 실행하고 `data.guidance.nextCommand`를 따른다. 번들이 다르면 작업을 검토하고 커밋한 뒤 `miy app upgrade`를 실행한다. 같은 번들의 도구만 갱신할 때는 `miy app setup`을 사용한다. 갱신 후 프로젝트 MCP를 다시 시작한다. Codex에서 폴더 신뢰를 묻거나 Claude Code에서 프로젝트 MCP 승인을 요청하면 검토한 앱 폴더와 그 안의 `miy_app`인지 확인한다. 이전 프로젝트 CLI도 빌드 전에 `unsupported_permission`을 반환할 수 있다.
2. 녹음 시작을 누르면 `navigator.mediaDevices.getUserMedia({ audio: true })`로 요청하고 `MediaRecorder`로 녹음한다. 녹음 중임을 표시하고 정지·취소·오류·화면 종료 때 모든 트랙을 `stop()`으로 해제한다. 사용자 거부, 장치 부재, 지원하지 않는 브라우저를 구분해 안내한다.
3. 로컬에서는 localhost 또는 HTTPS에서 확인한다. 변경을 커밋하고 개발에 배포한 뒤 개발 포털에서 다시 연다. 운영은 같은 릴리스를 승격하면 된다. 앱이 선언한 브라우저 기능은 각 환경에서 자동 허용된다. 사용자에게 브라우저·운영체제에서 허용할지 선택하게 한다. [화면 공유](https://developer.mozilla.org/en-US/docs/Web/API/MediaDevices/getDisplayMedia)는 매번 사용자가 공유 대상을 고른다.
4. 관리자 콘솔의 **앱·권한 → 해당 앱 → 설치 및 릴리스**에서 **자동 허용**을 확인한다. **테스트**가 개발 환경이다. 차단할 항목의 선택을 해제한 뒤 **선택한 대로 저장**을 누른다. 운영은 확인 창에서 **운영 권한 저장**까지 눌러야 적용된다. 허용 목록을 줄이면 열린 앱이 종료될 수 있으므로 편집 내용을 먼저 저장한다. `miy permissions get --environment dev`에서 자동 허용은 `automaticPermissions`, 명시 승인은 `approvedPermissions`, 검토할 항목은 `unreviewedPermissions`로 확인한다. 파일 저장·조회는 별도로 필요한 플랫폼 권한을 요청한다.

| 목적 | 선언할 수 있는 항목 |
| --- | --- |
| 녹음·촬영·화면 공유·위치 | `frame:microphone` · `frame:camera` · `frame:display-capture` · `frame:geolocation` |
| 클립보드·전체 화면 | `frame:clipboard-read` · `frame:clipboard-write` · `frame:fullscreen` |
| 미디어·음성 처리 | `frame:speaker-selection` · `frame:autoplay` · `frame:picture-in-picture` · `frame:screen-wake-lock` · `frame:on-device-speech-recognition` |
| 글꼴·화면 배치 | `frame:local-fonts` · `frame:window-management` |
| 주변 장치·센서 | `frame:usb` · `frame:serial` · `frame:hid` · `frame:midi` · `frame:gamepad` · `frame:accelerometer` · `frame:gyroscope` · `frame:magnetometer` |

브라우저와 기기에 따라 일부 항목만 동작한다. [지원 목록](../crates/miy/src/frame-features.txt)에 있는 이름만 하나씩 사용한다. `frame:*`은 허용되지 않는다. [프레임의 위임 방식과 회수](APP-FRAMES.md#35-헤더와-iframe-속성)를 참고한다.

## 앱 소유자 권한 적용하기

포털의 앱 실행은 기존 앱도 즉시 사용할 수 있다. 기존 앱 내부의 별도 권한 검사는 앱 소스를 갱신하고 배포해야 바뀐다.

1. [개인 CLI를 업데이트](#cli-업데이트와-mcp-갱신)한 뒤 앱 프로젝트 루트에서 `miy app check --harness-only`를 실행한다. 갱신이 필요하면 변경 내용을 검토하고 Git에 커밋한 뒤 전역 `miy app upgrade`를 실행한다. 번들 0.19.0에는 Rust SDK 0.8.0이 들어 있다.
2. 서버에서 공통 ACL과 설치 책임자 검사를 사용하면 등록 소유자 권한이 자동으로 적용된다. 직접 구현한 역할·목록·파일·공유 권한 검사에는 서명 검증을 통과한 `identity.is_app_owner()`를 반영한다. 사용자 입력이나 플랫폼 관리자 플래그를 신뢰하지 않는다. 화면에는 서버가 허용한 작업만 노출한다.
3. 소유자와 일반 사용자로 각각 목록·상세·변경·공유를 시험한다. 소유자가 아닌 배포 관리자도 일반 사용자로 확인한다. 개발 배포와 검증을 마친 뒤 [운영 검토](#관리-콘솔에서-업무-앱을-운영에-배포하기)를 거친다.

## 시스템 관리자로 앱 자료 확인하기

1. 시스템 관리자 본인으로 로그인한다. 운영 자료는 **업무 포털**, 개발 자료는 **개발 포털**에서 **전체 앱**을 열고 앱 이름을 찾는다. 같은 이름이면 소유자와 설치 환경을 확인한다.
2. **전체 앱**에서 방패 아이콘 **관리자 조회**를 선택한다. 실행 중인 앱에서도 상단의 **관리자 조회**를 누를 수 있다. **업무 화면으로**를 누르면 열었던 앱으로 돌아간다. 실행 중이 아닌 앱은 이름을 눌러도 조회 화면이 자동으로 열리지 않는다.
3. **데이터 목록**에서 표를 고르고 텍스트나 숫자를 검색한다. 원하는 행에서 **보기**를 누르면 상세 항목으로 이동한다. 큰 값은 **나눠 보기**로 확인한다. 자료가 바뀌면 새로 고침한 뒤 다시 선택한다. **파일**에서 이름이나 파일 ID로 저장을 마친 파일을 찾아 내려받을 수 있다. 런타임이 멈춰 있거나 DB를 일시적으로 읽을 수 없어도 남아 있는 파일은 따로 확인할 수 있다.
4. **관리 콘솔 → 운영 도구 → 감사**에서 **관리자 조회**로 걸러 누가 어느 설치의 자료를 조회하거나 파일을 내려받았는지 확인한다. 이 화면에서 앱 데이터를 수정·삭제하거나 업무를 승인할 수는 없다.

이 기능은 사용자가 공유하지 않은 업무 자료도 보여 준다. 조사에 필요한 범위만 열고 내려받은 파일은 조직의 자료 취급 기준에 따라 관리한다. 사용 중지한 앱, 제거한 설치, 다른 환경과 사용자 전환 세션은 [조회 대상에서 제외](CORE-PERMISSIONS.md#관리자-조회)한다.

### 앱 개발자가 준비할 항목

기존 앱도 재배포 없이 조회할 수 있다. 새 마이그레이션에서 PostgreSQL 표·열의 주석에 `miy:label 신청 제목`처럼 표시 이름을 붙일 수 있다. 내부용 표·열을 제외하려면 주석을 `miy:hidden`으로 시작한다. 기존에 적용한 마이그레이션은 수정하지 않는다. 앱 사용자별로 일부 행만 보이는 표도 시스템 관리자에게는 전체 행이 표시될 수 있다. 소유자에게도 행 보안을 강제한 표와 뷰는 제외하며 식별 가능한 인증 관련 키와 일부 자료형·크기는 자동으로 제한된다. 자유 입력 본문과 파일 내용까지 자동으로 가려지지는 않으므로 비밀은 업무 자료와 분리해서 보관한다.

개인 CLI의 프로젝트 MCP `miy://guides/workflow`에 이 지침이 있다. [CLI 업데이트](#cli-업데이트와-mcp-갱신) 후 기존 프로젝트에서 안내하는 `miy app setup` 또는 `miy app upgrade`를 따른다. 조회 기능을 위해 앱에 별도의 DB 계정을 만들 필요가 없다.

## 실행 중인 DB 백업과 보관본 확인

- **업무 중 백업**은 서버 운영 담당자가 설치별 온라인 백업 절차로 만든다. [서버 운영 안내](SERVER-OPERATIONS.md)의 무중단 백업 항목에서 대상과 보관 정책을 확인한다. 복구점에 코어·로그인·앱 DB, 역할, 파일과 실행에 필요한 상태가 포함되는지 확인한다. 한 DB의 일관된 스냅샷이 여러 DB와 파일을 한 시점으로 고정하지는 않는다.
- **복구 연습**은 별도 환경에서 진행한다. 덤프와 백업 목록의 일치, 코어 schema와 표별 행 수, 앱 변경 이력과 업무 행·첨부, 계정과 권한, 실제 실행과 조회를 확인한다. 서버가 남기는 자동 검사 범위와 직접 연습한 범위를 나눠 기록한다.
- **콘솔의 보관·복원 검증**은 [앱 DB 수명주기](SERVER-OPERATIONS.md#miyworks-앱-데이터베이스-보관과-삭제)에 속한다. `database_in_use`이면 현재 연결이 있는 상태다. 복원 검증 시각은 해당 보관본에만 적용된다. 온라인 백업의 성공 여부와 시각은 서버의 백업 결과로 확인한다.

## 인수 기록, prod 승격과 수명주기

### 개발자가 운영 검토를 신청하기

CLI 0.31.0 이상에서 현재 dev 릴리스의 실제 인수 결과를 남긴다. 성공한 구조화된 검사가 있어야 한다. `review.json`에 `requestId`(새 UUID), `releaseId`(현재 dev 릴리스 UUID), `summary`(변경과 검증 범위)를 작성한다. `miy app request-promotion --input @review.json`으로 제출하고 `miy app promotion-status`로 확인한다. 철회는 `miy app withdraw-promotion --id UUID`를 사용한다. 개발 MCP에서도 `request_production_review`와 `get_production_requests`를 사용할 수 있다.

콘솔 상단 **배포 소식**의 대기 숫자를 누르면 검토할 수 있는 신청으로 이동하는 링크가 나온다. 대기 숫자는 현재 처리할 건수다. 본인이 직접 신청한 앱은 앱별 최신 신청의 상태를 최근 변경 순으로 10개까지 표시한다. 창을 열거나 새로고침하면 다시 조회하며, 콘솔 탭을 보는 동안 30초마다 갱신한다. 개발 관리 읽기 권한이 있으면 소식이나 테스트 영역의 **운영 신청 이력**에서 버전·반려 사유와 철회·재신청을 25건씩 거슬러 올라가 확인할 수 있다. 포털의 앱 알림함과는 별개다.

코어 0.36.0(schema 59)의 콘솔 테스트 영역에서 현재 릴리스의 검토 대기·반려 사유를 확인할 수 있다. 본인이 신청한 승격 결과도 같은 곳에 표시된다. 관리자는 콘솔 개요의 **운영 배포 신청**에서 검토 목록을 연다. 운영 배포를 맡은 일반 사용자는 콘솔의 운영 환경에서 담당 앱의 대기 신청을 검토한다. 업무 앱의 알림함과 별개다. 최근 로그인이 필요해 다시 로그인하면 반려 사유는 같은 탭·계정·신청에서 10분 이내에 한 번 복원한다. 다른 계정이 콘솔에 로그인하거나 세션 종료가 확인되면 같은 탭에 임시로 보관한 사유를 지운다. 10분 경과 여부는 콘솔에 돌아올 때 검사한다. 공용 기기에서는 재인증 화면을 그대로 두지 않고 사용을 마친 탭을 닫는다. 브라우저의 세션 저장소가 차단됐으면 복원할 수 없다. 제출은 직접 다시 해야 한다.

관리자의 **운영 배포** 목록에서 **검토 가능**은 검토할 수 있는 개발판을 뜻한다. **배포 신청**으로 걸러야 현재 대기 중인 신청만 보인다. 현재 개발판의 마지막 신청이 반려되거나 철회되면 목록과 상세에 결과가 표시된다. 신청 없이 직접 배포할 수 있는 관리자는 마지막 결과와 반려 사유를 확인하고 담당자와 배포 여부를 결정한다. 이미 운영에 반영한 버전에는 마지막 신청 결과가 이력으로만 표시된다. **신청 없이 배포**를 눌러도 최종 확인 전까지 배포되지 않는다.

관리자나 배포 담당자가 수정 사항을 작성하는 중에 신청이 철회되거나 교체되면 같은 화면에서 자신이 쓴 글을 복사할 수 있다. 이전 개발판의 링크가 만료돼도 작성 중이던 글은 따로 표시한다. 다음 신청이나 다른 버전에 자동으로 옮기지 않는다. 새 수정 요청을 열 때 이전 글을 지울지 묻는다. 취소하면 글은 그대로 남는다. 신청 없이 직접 배포하려는 관리자는 먼저 글을 지워야 한다. 배포 확인 창이 열린 동안 신청이 철회되면 창은 닫히고 초점은 철회 안내로 이동한다.

전송 중인 글은 미전송으로 표시하지 않는다. 전송 중 새 신청이 접수되면 이전 응답을 기다린 뒤 새 신청을 검토할 수 있다. 반려를 전송한 뒤 개발판이 바뀌면 같은 앱에서 새 버전 검토로 이동해도 이전 개발판의 결과를 구분해 표시한다. 전송을 거절당한 뒤 신청이 종료되면 미전송 글로 남고, 응답이 끊겨 결과를 알 수 없으면 별도로 표시한다. 같은 요청을 다시 보내기 전에 신청 이력이나 담당자를 통해 결과를 확인한다.

수정 사항을 쓰는 중이거나 복사할 글이 남아 있을 때 다른 화면으로 이동하거나 로그아웃하면 먼저 확인한다. 새로고침이나 탭 닫기는 브라우저의 이탈 경고를 쓴다. 사용자의 직접 입력이 없거나 브라우저가 대화상자를 제한하면 경고가 생략될 수 있다. 이동을 확정하면 글은 사라진다. 다시 로그인할 때는 현재 신청의 글을 같은 탭에 임시로 보관한 경우에만 경고를 생략한다.

담당자는 운영 검토 대기 목록에서 신청 요약, 인수 근거, DB와 공유 API의 변경, 권한을 확인하고 반려 사유를 기록하거나 승격한다. 검토한 개발판이나 승인 상태가 바뀌면 새로 검토한다. 신청만으로 운영 배포가 실행되지는 않는다.

### 관리 콘솔에서 업무 앱을 운영에 배포하기

이 절은 조직에서 만든 일반 업무 앱에 적용한다. 공식 앱은 **앱·권한 → 설치 및 릴리스**에서 테스트 또는 운영 환경을 선택해 관리한다.

일반 배포 담당자는 신청 상세와 확인창의 **현재 운영 권한**에서 이번 버전이 요청한 플랫폼 권한별 상태를 확인한다. **새 요청**은 현재 운영 버전에 없는 권한이고, **검토 필요**는 이미 요청됐지만 결정하지 않은 권한이다. **미승인**은 허용하지 않았거나 회수한 상태다. 필요한 기능에 **승인됨**이 표시되지 않으면 운영 배포 후 관리자에게 해당 앱의 권한 승인을 요청한다. 같은 신청을 검토하는 중에 운영 릴리스나 권한이 달라지면 열린 확인창이 닫힐 수 있다. 최신 정보를 다시 확인하고 새로고침이 필요하면 화면에서 직접 실행한다. 설치 권한을 승인할 수 있는 사람과 운영 배포 담당자는 다를 수 있다.

1. 개발 권한이 있는 사용자가 콘솔 **테스트 영역 → 내가 관리하는 앱**에서 해당 앱의 개발 버전을 열고 실제 업무 흐름과 권한을 확인한다. **검증 기록하기**에서 요약, 검사 항목, 사용자 역할, 결과와 근거를 적는다. 한 건 이상 통과해야 하며 미실행 항목에는 이유가 필요하다. CLI로 같은 릴리스의 인수 기록을 이미 제출했다면 그대로 사용할 수 있다.
2. 개발자는 **링크 복사**로 앱 고유 ID와 릴리스 ID가 담긴 주소를 관리자에게 전달할 수 있다. 링크를 받은 사람은 관리자 계정으로 로그인해야 한다. 새 개발 릴리스가 올라오면 이전 링크는 검토를 중단하고 새 버전 선택을 안내한다. 검증을 기록해도 자동으로 배포되거나 별도 결재 요청이나 알림이 생성되지 않는다.
3. 관리자는 콘솔 **앱·배포 → 운영 배포**(`/admin/deployments`)에서 **검토 대기**를 선택한다. 앱 키가 같으면 소유자와 앱 고유 ID를 확인한다. **검증 필요**에서는 관리자가 개발 앱을 직접 테스트한 뒤 기록할 수도 있다.
4. 검토 화면에서 신청 내용, 확인 결과와 **배포하면** 달라지는 데이터·사용 중단·추가 권한을 확인한다. **누가 사용하나요?**에서 운영 앱을 쓸 그룹을 고른다. 이미 권한이 있는 그룹은 그대로 표시되며 빼려면 **사용자 설정**을 연다. 미확인 검사가 있으면 **미확인 N건이 있어도 배포**를 선택해야 배포할 수 있고, 검증 기록이 바뀌면 다시 선택한다. 릴리스·커밋·이미지 식별자는 **기술 정보**에 있다. DB 변경 이력이 다르거나 비교할 수 없다면 마이그레이션과 복구 지점을 확인한다. **공유 API**에 삭제나 변경이 있으면 승인된 앱의 담당자와 영향을 먼저 확인한다. 배포 후에도 승인이 유지되며 새 API에는 기존 조회·변경 범위만 적용된다. 개발 DB의 행과 첨부파일, 개발 설치의 권한 승인은 운영으로 복사되지 않는다. 기존 운영 앱은 교체 중 잠시 중지될 수 있다.
5. **(그룹)에 배포 → 운영 배포 시작**을 선택하면 화면이 검토한 릴리스와 인수 기록, 권한, 운영 설치와 DB 상태를 다시 조회한다. 변경이 감지되면 새로 검토한다. 새로 고른 그룹이 있으면 먼저 운영 사용 권한을 주고 상태를 다시 읽는다. 늘어난 것이 그 그룹뿐일 때만 배포를 요청하며, 그 사이 다른 내용이 바뀌면 배포하지 않는다. 이때 이미 준 그룹 권한은 남으므로 화면에서 확인한다. 서버가 확인한 운영 상태를 `expectedState`로 전송한다. 이미지와 마이그레이션 호환성 등은 실행 단계에서 추가로 검사한다.
6. 접수 응답이 끊겼다면 같은 탭에서 **접수 상태 다시 확인**으로 요청 ID를 조회한다. 자동으로 재전송하지 않는다. 완료 후 현재 운영 릴리스, 이미지와 정상 응답을 확인하고, **사용자 설정**과 **운영 권한 승인**을 점검한다. **운영 앱**으로 실제 화면을 확인한다. 시스템 관리자는 별도의 **운영 자료 조회**에서 표와 파일을 읽을 수 있다. 일반 사용자 계정의 입장 범위와 앱 내부 역할을 추가로 검증한다.

### CLI로 인수 기록과 승격 처리하기

기존 운영 설치는 새 버전의 상태 검사가 통과한 뒤 활성 릴리스를 변경한다. 실패하면 관리자가 `app status`의 설치 `releaseId`와 마지막 작업의 `lastOperation.releaseId`를 비교해 마지막 정상 버전과 배포 시도를 구분할 수 있다. DB가 이전 버전과 호환된다고 확인되면 기존 컨테이너를 복구한다. 확인할 수 없으면 `recovery_required`로 중지한다. 이때는 실패 작업과 DB 변경 상태를 점검한 뒤 호환되는 릴리스를 dev에서 검수해 prod로 승격한다.

```sh
miy app accept --note '실제로 수행한 검사' --report acceptance.json
# 또는 strict {releaseId,note,checks}:
miy app accept --input @acceptance-input.json
miy --context work --app my-app --output json app promote --environment prod --release RELEASE_UUID --dry-run > ../prod-plan.json
# 계획을 읽고 대상과 영향, canSubmit을 확인한 뒤 실행한다.
miy --context work --app my-app --yes app promote --environment prod --release RELEASE_UUID --if-current @../prod-plan.json
miy --context work --app my-app --yes app restart --environment prod
miy --context work --app my-app --yes app remove --environment dev
miy --context work --app my-app --yes job retry FAILED_JOB_UUID --environment prod
```

서버 0.36.0에서 운영 배포 계획의 `releaseImpact.alreadyRunning`이 `true`이면 같은 릴리스가 이미 실행 중이다. `canSubmit`은 제출 허용 여부다. 다시 배포하면 버전이 그대로인 채 앱이 중지되고 교체되므로 의도한 재배포일 때만 실행한다. `ranInProduction`은 과거에 실행된 적이 있는지도 포함한다.

운영 앱의 버전을 낮추는 경우 서버 0.36.0과 CLI 0.36.0은 `releaseImpact.versionDowngrade`에 현재 버전과 대상 버전을 표시한다. 이때는 운영에 썼던 릴리스도 검토한 계획 파일과 명시적인 확인이 모두 필요하다. 재시도 시에는 `job retry ... --dry-run`으로 얻은 새 JSON 계획을 사용한다. 이전 서버에서는 버전을 직접 대조한다. 앱 코드를 바꿔도 운영 DB와 파일은 그대로 남는다. 계획 파일은 저장소 밖의 개인 폴더에 보관한다.

다른 앱이나 개인 업무 에이전트에 API를 제공하는 앱은 `--dry-run` 결과의 `releaseImpact.sharedApi`에서 추가·변경·삭제되는 API와 승인된 앱 수를 확인한 뒤 실행한다([두 앱 연결하기](BUSINESS-DATA.md#두-앱-연결하기)).

개발 관리 화면의 **최근 신청 결과**는 현재 개발 릴리스의 최신 신청에 연결된 작업의 결과다. 같은 버전을 관리자가 따로 배포해도 기존 신청 이력은 바뀌지 않는다. 해당 앱의 운영 관리 읽기 권한도 있고 실행 중인 운영 버전이 확인되면 별도로 표시한다. 개발 관리 읽기 권한이 있는 동료는 신청 결과를 볼 수 있고, 운영 DB 변경 실패의 파일과 오류 코드는 직접 신청자가 확인한다.

배포 전에 `releaseImpact.pendingMigrations`가 있으면 대상 DB에 남은 변경 수와 앞 50개 파일의 번호를 확인한다. 표시 가능한 이름만 나온다. 항목이 없으면 미적용 파일 수를 확인하지 못한 경우도 있다. 이 정보는 SQL이 기존 데이터에 맞는다는 보장이 아니다. 검증한 커밋과 이력을 대조한다. 승격이 실패하면 본인의 `miy app promotion-status`에서 해당 신청의 `migrationFailure`를 확인한다. 운영 작업을 볼 권한이 있으면 `miy job get JOB_ID`로 작업 결과를 대조한다. `rolledBack`과 앱의 실행 상태는 각각 확인한다([DB 변경 원칙](DEVELOPMENT.md#미적용-sql과-배포-실패)).

#### 운영을 이전 릴리스로 되돌리기

운영에서 성공적으로 실행했던 릴리스는 dev에 다음 버전이 올라가 있어도 다시 승격할 수 있다. `miy --context work --app my-app --output json job list --environment prod`에서 `action`이 `promote`이고 `status`가 `succeeded`인 작업의 `releaseId`를 고른다. 위와 같은 `app promote --environment prod --release 이전_RELEASE_UUID` 명령을 `--dry-run`부터 실행한다. 사전 검토 결과의 `releaseImpact.ranInProduction`이 `true`이면 개발 검증을 새로 요구하지 않는다. 다른 릴리스의 승격 신청이 열려 있어도 승인하거나 닫지 않는다. 같은 릴리스의 새 신청을 승인하려면 그 신청의 검증 근거가 여전히 일치해야 한다. 승인 중 `promotion_review_changed`가 나오면 신청과 현재 검증 근거를 다시 확인한다. `resubmit_evidence`가 나오면 검토자가 반려하거나 신청자가 철회한 후 최신 근거로 다시 신청한다.

- 운영 DB의 마이그레이션 이력이 그 릴리스를 인수했을 때와 정확히 같아야 한다. 그 뒤 운영 DB에 마이그레이션이 적용됐다면 되돌릴 수 없다. 호환되는 수정 릴리스를 dev에서 검수해 승격한다.
- 앱 코드만 바뀐다. 운영 데이터와 첨부 파일은 그대로 두며 이전 시점으로 복원하지 않는다.
- 회사 중지, 데이터 계약과 업무 연결, 권한과 현재 상태는 일반 승격과 똑같이 검사한다.
- 콘솔의 **운영 배포**는 현재 개발판만 제안한다. 다른 릴리스는 CLI나 API로 지정한다.

[인수 기록 형식](../templates/rust-react/docs/ACCEPTANCE.md)은 정확한 dev release에 실제 scope/actor/result/evidence를 남긴다. 미검사는 이유와 `not_run`으로 기록한다. 사용자 증언과 runtime health가 업무 품질을 자동 검증한 결과는 아니다. 승격은 인수된 동일 이미지를 별도 prod 설치·DB에서 실행하며 dev 데이터를 복사하지 않는다.

내가 제출한 dev 빌드·배포는 워커가 시작하기 전까지 `miy job cancel JOB_ID`로 취소할 수 있다. 콘솔의 테스트 영역에 있는 **내가 관리하는 앱 → 내 dev 빌드·배포**에서도 현재 단계와 취소 가능 여부를 볼 수 있다. 이 목록은 대기·진행 중인 작업과, 최근 7일 안에 실패한 뒤 같은 앱의 새 빌드·배포로 대체되지 않은 작업만 먼저 보여 준다. 끝난 작업은 **완료 이력 보기**에서 버전·시각과 함께 확인하고 작업 ID를 복사한다. 워커가 먼저 시작한 경우 CLI는 `job_not_cancellable`과 현재 단계를 반환한다. 원격 HTTP MCP에서는 `cancel_dev_job`을 사용한다. 이미 배포한 dev 앱을 내릴 때는 `preview_dev_removal`로 대상을 확인하고 `remove_dev_deployment`에 같은 expectedState와 명시적 확인을 전달한 뒤 `get_dev_deployment`로 완료를 확인한다. 재배포하면 기존 dev DB를 사용한다.

prod 변경과 모든 환경의 `app remove`는 `--context`와 `--environment`, 그리고 `--app-instance UUID` 또는 `--app KEY`를 명시해야 한다. 소유자가 다른 동명 앱이 있으면 UUID를 사용한다. Dry-run도 대상을 명시하지만 확인은 생략한다. 실행·retry·미접수 원본 재전송은 대화형 확인 또는 `--yes`가 필요하고, 서버는 권한·릴리스·상태를 재검사한다. 이미 접수된 job의 조회·관찰은 새 실행 승인을 요구하지 않는다. App remove는 DB를 보존한다. Context remove와는 다른 작업이다.

```sh
miy --app my-app app logs --environment dev --tail 100 --since 2026-10-27T00:00:00Z
miy --app my-app app logs --environment dev --request LOG_REQUEST_UUID
miy app rename --name '관리 화면 표시 이름'
```

로그는 기본 100줄, 요청당 최대 1,000줄/1 MiB의 제한된 스냅샷이다. 해당 앱·환경의 관리 권한을 확인하고 만료되는 결과를 반환한다. Truncation과 회전에 따른 누락 가능성을 표시하며 연속 follow나 영구 보관을 제공하지 않는다. Timeout/중단 시 알려진 요청 ID로 같은 로그 결과를 다시 관찰한다. Rename은 관리자 표시 이름만 바꾸며 소스 manifest·앱 ID를 바꾸지 않는다.

## 자동화 계약

일반 명령은 `--output auto|text|json|jsonl`을 공유한다. Auto는 stdout TTY에서 text, 비TTY에서 JSON이다. JSON은 `schemaVersion:1,command,ok,data,error,meta`인 UTF-8 한 응답이다. 성공 값은 data, 오류는 code/message/retryable/details와 선택적 recovery 실행 파일·인수 배열이다. 진행·하위 도구 출력은 stderr로 보낸다. JSONL은 job watch의 이벤트 스트림만 지원한다. Help/version·completion·MCP는 고유 형식을 유지한다.

```sh
miy --output json --fields apps.id,apps.name,nextCursor app list --limit 20
miy app list --cursor NEXT_CURSOR
miy --app my-app grant set --input @grant.json
```

원격 업무 목록 cursor는 서버의 사용자·필터 범위에 묶인다. `context list`도 `--limit/--cursor`를 지원하고 설정 변경 시 첫 페이지부터 다시 읽는다. `component list`는 `{components,nextCursor}`를 반환한다. 컴포넌트 카탈로그는 서버에서 전체 조회한 뒤 CLI가 페이지를 나누므로 서버 전송량 제한은 아니다. Read 명령의 fields 선택으로 권한을 우회하지 않는다. `--input @file` 또는 `--input -`는 크기 제한과 unknown-field 거부를 적용하며 충돌하는 플래그와 함께 사용하지 않는다. Grant 입력은 `{userId,appId?,environment,permission}`, acceptance는 `{releaseId,note,checks}`다. JSON appId와 `--app`의 중복도 거부한다.

종료 코드는 0 성공/접수, 1 내부 오류, 2 인수/입력, 3 인증, 4 권한, 5 대상 없음, 6 충돌, 7 환경/검증, 8 네트워크/일시 장애/관찰 timeout, 9 접수된 원격 작업의 최종 실패, 130 로컬 중단이다. Error의 retryable은 새로운 job 생성 승인이 아니다. Recovery 인수 배열을 검토하여 원래 요청을 복구한다.

## 호환 도구 갱신과 이전 이름

호환 번들은 의도한 새 global CLI의 `miy app setup`, 다른 지원 번들은 깨끗한 커밋 후 `miy app upgrade`로 전환한다. 이전 번들 스냅샷을 사용하며 업무 파일과 적용 SQL 바이트를 보존한다. 변경 검토·검사·커밋 후 필요한 경우에만 재배포한다. 새 skill을 읽도록 에이전트 세션을 다시 연다. 관리 파일은 LF, SQL/컴포넌트는 원래 바이트 계약을 따른다.

구 `app login/logout/doctor/describe/components/mcp/registrations/approve/reject/users/grant`는 해당 루트 명령으로 이동했다. `app resume` 대신 `job resume ID`, `app control` 대신 start/stop/restart/remove를 쓴다. `app setup-codex`·`app codex`는 제거됐으며 app setup 후 일반 클라이언트를 실행한다. 제거된 명령은 조용히 다른 일을 하지 않고 usage 오류와 대체 명령을 반환한다. Deploy `--retry`·`--environment prod`도 사용할 수 없다.

## 현행 서버 구성: HTTPS 도메인과 사내 HTTP IP

빈 서버의 설치 명령은 **[새 서버 설치 안내](SETUP.md)** 한 곳에서 관리한다. Ubuntu 도구 설치·Git clone 이후의 PostgreSQL/Keycloak 초기화·첫 관리자·TLS·Core/worker·포털/프레임 빌드·Nginx/systemd·재부팅·첫 앱까지 순서대로 따른다. 기존 개발 호스트를 갱신할 때는 [서버 운영 안내](SERVER-OPERATIONS.md)를 사용한다. 기존 배포 도구를 새 서버 설치기로 실행하지 않는다.

새 사내 서버는 HTTPS이며 도메인 또는 단일 IP+포트 풀을 선택할 수 있다. IdP는 콘솔 `/identity/realms/miy`, CLI context의 대표 주소는 prod 포털이다. Core·Keycloak·PostgreSQL은 loopback에 두며 정확한 목적별 프록시로 연결한다. 사설 CA의 서버/브라우저/CLI 신뢰는 각각 설정하고 TLS 검증을 끄지 않는다. HTTP는 명시적 로컬/호환 검증용이며 새 서버 기본 경로가 아니다.

사설 CA를 배포 앱 컨테이너/SDK에 전달하는 기능은 아직 없어 앱 백엔드의 공통 API까지 쓸 때는 보완이 필요하다. 신규 서버에서 공통 기능을 바로 사용하는 경로는 공개 CA 도메인 배치이며, 사설 CA의 실제 앱 통신은 별도 인수 대상이다([SETUP](SETUP.md)).

`--state-dir`/`MIY_STATE_DIR`는 private 상태 경로, `--binary`/`MIY_BINARY`는 서버 실행 파일이다. 프레임 런타임의 `MIY_FRAME_RUNTIME_DIR`은 `<state>/frame-runtime`이며 포털 빌드와 별도로 설치한다. bootstrap 재실행은 기존 비밀을 재사용하지만 DB/Keycloak의 기존 암호를 바꾸는 도구가 아니다. 서버 빌드는 커밋된 소스를 받아 worker의 Docker에서 검사·빌드한다. Docker Engine과 CLI는 `network connect --gw-priority`를 지원하는 28 이상이어야 한다.

설치 절차·설정 검사·개발 도구의 PASS와 **별도 빈 서버의 전체 설치/재부팅 인수**를 구분한다. 후자는 [PLAN](PLAN.md#검증과-반영-대기)에서 추적하며, 새 서버 실행 결과를 받기 전에는 NOT_RUN이다.

## 공유 개발 서버의 계정 버튼

운영자가 공유 개발 로그인을 켜면 설정된 서버 주소의 로그인 화면에 `admin`, `developer`, `alice`, `bob` 버튼이 나타난다. 해당 서버에 접속한 사람은 비밀번호 입력 없이 선택한 개발 계정으로 로그인할 수 있다. 계정 비밀번호를 화면이나 문서에 공개하지 않으며 기존 OAuth 로그인도 계속 사용할 수 있다. 공유 개발 로그인은 새 서버에서 기본으로 꺼져 있고, 도메인이나 접속 위치만으로 활성화되지 않는다.

이미 **세 출처 계약으로 구성된 별도 개발 서버**에서만 같은 명시적 상태 경로에 적용한다. 이 checkout의 운영 `.local`에 bootstrap을 실행하지 않는다. 구 단일 출처 설정은 아래 명령과 serve 재시작만으로 전환할 수 없으며 [서버 전환 절차](SERVER-OPERATIONS.md#miyworks-호스트-2026-11-16)를 따른다.

```sh
python3 scripts/bootstrap.py --state-dir /srv/miy-dev --shared-development-login
# 해제
python3 scripts/bootstrap.py --state-dir /srv/miy-dev --no-shared-development-login
```

각 변경 후에는 해당 개발 서버의 서비스 재시작 절차를 따른다. 초기 구성에는 정확한 `--origin`·`--console-origin`을 함께 지정한다. 환경변수 `MIY_SHARED_DEVELOPMENT_LOGIN=1` 또는 `0`으로도 설정할 수 있으며 명령줄 옵션이 우선한다. 선택은 `server.json`의 `sharedDevelopmentLogin`에 저장되어 같은 대표 주소로 재실행하면 유지된다. 대표 주소를 바꾸면 공유 로그인이 꺼지므로 새 주소에서도 사용할 때는 옵션을 다시 명시한다. 활성화 시 런타임에는 `MIY_DEV_LOGIN=shared`, `MIY_DEV_ORIGIN=MIY_ORIGIN`이 기록된다.

CLI에서는 평소처럼 `miy auth login`을 실행한다. 열린 브라우저에서 개발 계정 버튼을 누르고 CLI 승인 화면에서 승인하면 해당 계정으로 인증된다. 이후 `miy auth status`로 확인한다. 실제 OAuth·기업 SSO 인수는 해당 로그인 경로로 별도 확인한다.

## 로컬 플랫폼 보조 도구와 검증

저장소의 `bash scripts/up.sh --profile local`는 로컬 PostgreSQL·Keycloak·Caddy와 코어/worker/UI 검증 기반을 준비한다. 이 로컬 검증 프로필은 포털 `https://localhost:18443`, dev 포털 `https://localhost:18445`, 콘솔 `https://localhost:18444`를 제공하며 클라이언트의 서버 기본값과 관계없다. HTTP 검증에는 `--origin http://IP:18000 --allow-http --proxy-bind 0.0.0.0`을 명시한다. 외부 Nginx를 구성한 서버에서는 `--profile server --origin URL`을 사용하며 로컬 Caddy·브라우저 컨테이너는 시작하지 않는다. `bash scripts/down.sh`는 저장 데이터를 보존하며 해당 기반을 중지한다. 이 도구의 기존 환경 기록을 모든 OS의 지원 증거로 확대하지 않는다. `.local/credentials.json`과 `.local/runtime.env`는 로컬 비밀 설정이므로 출력·게시하지 않는다.

`up.sh`는 루트 빌드 뒤 프레임 런타임도 `<state>/frame-runtime`에 빌드한다. pnpm의 패키지 작업 경로와 혼동되지 않도록 `--state-dir`/`MIY_STATE_DIR`는 **절대 경로**를 사용한다. 이 개발 보조 도구는 TLS 반입·외부 Nginx·systemd 설치를 대신하지 않으므로 새 서버는 [SETUP](SETUP.md)을 따른다. 플랫폼 작업의 실제 프레임 검증에는 [검사 지도](CHECKS.md)의 격리 `stack-ui.sh`와 앱 프레임 브라우저 설정을 사용한다.

명시적으로 켠 loopback 개발 프로필은 설정된 포털/콘솔의 합성 계정 버튼과 `miy auth login --account developer`를 제공한다. 실제 OAuth 승인/기업 SSO 검증과 구분한다. 사설 CA의 CLI 설정과 브라우저 신뢰는 별개이며 TLS 검증을 끄지 않는다.

전체 검사와 격리 회귀의 준비·정리 경계는 [검사 지도](CHECKS.md) 및 [런타임 회귀 안내](../scripts/runtime-regression/README.md)를 따른다. 과거 실행은 [보관 결과](archive/README.md)에 소스·환경별로 남긴다. 이 안내를 갱신한 사실만으로 별도 Linux 서버·실제 Windows 11·독립 AI·실제 IdP 전파 검사를 완료한 것으로 기록하지 않는다.


### CLI 0.23 운영 피드백

`miy app status --environment dev`에서 서버 릴리스와 로컬 Git 이력을 비교한다. `miy app accept --dry-run --note "검증 결과"`가 보여 주는 버전과 releaseId를 확인한 뒤 `--release ID` 또는 해당 ID를 담은 보고서로 인수한다. scope·actor는 각각 유니코드 120자, note·evidence는 각각 2,000자다. `--if-current @file`은 성공한 같은 명령의 전체 dry-run JSON과 data 객체를 받는다. PowerShell의 UTF-8 BOM을 지원한다.

0.23으로 만든 릴리스 소스에는 루트 README.md가 포함된다. 이전 릴리스는 당시 서버가 받은 아카이브를 복원한다. 디렉터리에서 표시 이름·주 소속을 검색하거나 정확한 로그인 ID·이메일로 활성 플랫폼 사용자를 찾는다. 앱의 디렉터리 응답은 기존 ID·표시 이름·소속 필드를 유지한다.

기존 CLI에서 `platform:stewards:claim` 때문에 `unsupported_permission`이 나오면 CLI 버전을 확인한다. 이 권한은 0.22.0부터 지원한다. 기존 프로젝트의 MCP도 새 전역 CLI로 `miy app setup`을 실행하고 에이전트를 다시 시작해 갱신한다. [CLI 설치와 업데이트 안내](https://portal.miy.works/cli/install#maintenance)
