# 웹 Codex 개발 콘솔

허용된 플랫폼 사용자는 설치의 Codex 콘솔에서 업무 앱을 만들거나 지정한 릴리스에서 작업을 이어간다. 지정된 소유자가 서버의 Codex 구독을 사용하고, 같은 사람이 데모용 계정 두 개를 별도 브라우저에서 연결할 수 있다.

## 사용 순서

1. **MIY 계정으로 로그인**한다. 왼쪽 아래 **MIY 개발 권한 승인 → 개발 권한 승인**을 누른다. 5분 안에 승인 페이지에서 같은 MIY 계정으로 승인하면 입력 중이던 작업공간 양식으로 돌아간다. 새로고침하거나 창을 닫았으면 같은 메뉴에서 진행 중인 요청을 다시 연다. 연결 상태 버튼에서 재승인하거나 **MIY CLI 연결 해제**를 선택할 수 있다.
2. **새 작업공간**에서 **새 업무 앱** 또는 **기존 앱 이어서 개발**을 고른다. 새 앱은 개인용(본인과 기존 권한자) 또는 공용(로그인한 모든 사내 사용자)을 선택하고 앱 ID·이름을 입력하면 즉시 등록되고 만든 사람에게 해당 앱의 dev 개발 권한이 부여된다. 입력한 앱 키는 소유자별로 관리한다. 같은 키가 여러 개면 이름·키·소유자를 확인해서 고른다. 검색은 한글 초성을 지원한다. 작업공간에는 선택한 앱의 고유 UUID가 저장된다. 폐기한 키를 새 작업공간에서 재사용하려면 표시된 이전 UUID를 확인하고 **이 앱 키로 다시 등록**을 누른다. 이전 작업공간과 링크는 원래 UUID에 연결된다. dev 개발 권한이 없는 앱은 선택할 수 없다. 이어서 그 앱의 릴리스 목록에서 복원할 릴리스를 고른다. 목록은 현재 dev·prod 설치와 배포·승격 이력을 릴리스별로 합친 것이며 버전·릴리스 ID·커밋·날짜로 검색한다. 이력을 읽을 권한이 없으면 현재 설치만 표시된다. 목록에 없는 릴리스는 UUID를 검색칸에 붙여넣는다. 앱의 SDK 버전에 맞는 CLI를 이 설치의 게시 패키지에서 선택하고 바이너리 해시를 검증한다. 소스 복원·프로젝트 설정은 서버에서 계속 진행되고 화면의 준비 체크리스트에 진행 단계가 표시된다. 실패하면 **다시 시도**로 검증된 소스 아카이브부터 재시도한다. 설정이 끝난 시점을 변경 비교의 기준 커밋으로 저장한다.
3. 체크리스트가 지정된 서버 구독의 Codex 로그인을 확인한다. 데모 계정은 아래 절차로 브라우저를 연결한다. 모델 사용량은 한 구독에 합산된다.
4. 이전 정책에서 대기 중이던 앱은 같은 작업공간의 **등록하고 계속**으로 본인의 등록을 완료한다. **프로젝트 CLI·MCP 확인 → 확인 실행**은 현재 개인 MIY 세션과 앱 UUID, dev 환경의 실행 위임(읽기·빌드·개발 세션·dev 배포), 컴포넌트 동기화, 하네스 검사, 개발 환경 진단, 프로젝트 MCP의 `get_cli_help`와 `get_contract`가 응답하는지 확인한다. 마지막 단계에서 서버 번들 버전을 읽고 `get_development_context`의 앱 UUID·dev 환경·유효 권한을 작업공간과 대조한다. 계획 모드는 읽기, 실행 모드는 읽기·빌드·개발 세션·dev 배포를 확인한다. 모드를 전환하거나 위임을 교체하면 첫 지시를 보내기 전에 다시 검사한다. 이 도구가 없는 이전 SDK는 작업공간의 플랫폼 CLI로 대조한다. 오류에는 실패 단계와 기록 시각이 표시된다. 개인 MIY 승인이 만료됐으면 개발 권한을 다시 승인한다. 위임이 만료되면 오른쪽 위 메뉴의 **CLI·MCP 다시 확인**을 쓴다.
5. 입력창에 지시를 보내면(Enter 전송, Shift+Enter 줄바꿈) Codex의 추론 요약, 명령과 출력, 파일 변경 diff, MCP 호출, 계획 진행이 실시간으로 표시된다. 턴이 끝나면 작업 내역이 "n분 동안 작업" 한 줄로 접히고 최종 답변(마크다운)과 이 턴의 변경 파일 카드가 남는다. 실행 중에 보낸 메시지는 진행 중인 턴에 추가 지시로 들어가고, 중단 버튼이나 Esc로 턴을 멈춘다. 입력창 아래에서 모델과 추론 강도를 고르고 남은 컨텍스트를 확인한다.
6. 명령·파일 변경 승인 요청은 입력창 위 카드로 표시된다. 요청이 허용한 응답(승인, 이 세션 동안 허용, 거절, 거절하고 중단)만 고를 수 있다.
7. 같은 작업공간에서 **새 대화**를 열 수 있다. 왼쪽 목록에서 지난 대화를 열면 읽기 전용으로 보이고 **이 대화 이어가기**로 해당 Codex thread를 다시 연다.
8. 실행 모드에서 **개발 환경에 배포해 줘**라고 요청하면 에이전트가 서버 빌드를 확인하고 `miy app deploy --environment dev --dry-run`을 거쳐 dev에 배포한다. 개인 CLI나 프로젝트 MCP를 사용하는 에이전트도 등록자의 같은 앱 개발 권한을 따른다. 별도 위임으로 실행할 때는 dev의 `read`와 `deploy`가 필요하고 서버 빌드에는 `build`도 필요하다. 운영 승격에는 별도 권한이 필요하다.
9. 오른쪽 위 **변경사항**은 기준 커밋 이후 전체 diff와 추적하지 않는 새 파일을, **게시**는 빌드 검토 → **이 빌드를 dev에 게시** → 배포 상태를 단계로 보여 준다. 서버가 게시 직전에 현재 소스 해시와 빌드 작성자·이미지·설치 상태를 다시 대조한다. 대상 릴리스와 이미지가 dev에서 실행 중이면 앱 링크가 표시된다.

### 작업공간에서 개발 프리뷰 열기

**작업공간 메뉴 → 개발 프리뷰 → 프리뷰 시작**을 누른다. 준비가 끝나면 **새 탭에서 열기**를 누르고 dev 포털에 같은 MIY 계정으로 로그인한다. 현재 작업공간의 코드를 앱별 원격 개발 데이터베이스에 연결해 실행한다. 코드를 바꾸고 다시 확인하려면 **프리뷰 중지 → 프리뷰 시작**을 누른다.

호스트는 실행마다 `https://preview-<개발 세션 UUID의 32자리 값>.miy.works`를 할당한다. 프리뷰를 다시 열 때마다 콘솔에서 **새 탭에서 열기**를 사용한다. 설치 후 dev 포털에서 공유하는 앱 주소는 `https://dev.miy.works/a/<앱 UUID>`이며 해당 설치의 사용 권한을 확인한다.

계획 모드는 앱 읽기(`read`), 실행 모드는 해당 앱 UUID의 dev 환경에 한해 읽기·빌드·개발 세션·배포(`read`, `build`, `dev_session`, `deploy`)를 위임받는다. 기존 작업공간은 다음 실행에서 위임을 갱신한다. 실행 위임마다 별도의 CLI 컨텍스트를 사용한다. 위임이 바뀌면 이전 빌드 기록은 이전 위임에 남는다. 에이전트는 현재 커밋을 새 위임으로 다시 빌드한 뒤 그 결과를 배포할 수 있다. 갱신할 때 해당 작업공간의 프리뷰가 실행 중이면 먼저 중지한다. 같은 앱 UUID에는 쓰기 가능한 개발 세션 하나가 유지된다. 다른 작업공간 또는 PC가 점유하고 있으면 그 세션을 중지한 뒤 프리뷰를 시작한다. 사용 중인 연결이 끊기고 15분간 활동이 없거나 브라우저의 데모 승인이 만료되면 실행기가 프리뷰를 중지한다. 개발 데이터는 앱의 DB 수명 주기를 따른다.

에이전트는 `get_development_context` 또는 `miy app dev-context`로 자신의 권한과 개발 세션 점유 상태를 확인하고 `miy app dev --runtime native --database server`, `miy app dev-stop`으로 프리뷰를 제어한다. 직전 SDK로 복원한 프로젝트에서는 컨테이너의 `/usr/local/bin/miy-platform --app-instance <UUID>`로 개발 컨텍스트, 웹 프리뷰, 서버 빌드와 dev 배포를 실행한다. 하네스 검사와 소스 검증은 프로젝트에 고정한 CLI를 사용한다.

## 생성 파일 열기·편집

- 답변의 파일명, 첨부 카드 또는 **파일**을 누른다. 파일 패널은 앱 ID로 시작하는 경로를 표시한다. 예를 들어 `inventory/src/main.rs`는 해당 작업공간의 실행 환경에서 `/work/app/src/main.rs`다. 같은 앱 ID를 사용하는 작업공간도 각각 별도의 디렉터리를 사용한다. **생성 파일**은 해당 작업공간의 `/mnt/data`에 저장하며 대화가 끝나면 카드의 **원본 다운로드**로 받을 수 있다. 이미지 썸네일과 MCP 첨부, 구조화 결과(JSON), 길이 제한을 넘긴 명령 출력도 대화에서 연다.
- HTML 코드 블록은 **캔버스 열기**, 프로젝트 HTML은 파일명으로 미리본다. HTML과 함께 있는 CSS·JS·이미지는 같은 작업공간에서 읽는다. 페이지의 스크립트는 콘솔 쿠키와 분리된 프레임에서 실행되며 외부 네트워크에 연결하지 않는다. 서버·외부 API를 필요로 하는 앱은 기존 **게시 → dev 앱 열기** 경로에서 실행한다.
- 이미지, PDF, 오디오·비디오, 마크다운을 바로 확인한다. Word·Excel·PowerPoint와 OpenDocument 파일은 외부 전송 없이 전용 컨테이너에서 PDF로 변환해 페이지별로 표시한다. 변환 실패나 미리보기 한도를 넘는 경우에도 인증된 원본 다운로드를 제공한다. 일반 미리보기는 32 MiB, 오피스 변환 입력은 64 MiB까지다.
- **소스 보기**에서 UTF-8 소스와 문서를 편집하고 저장한다(1 MiB까지). 같은 파일을 다른 창이나 Codex가 변경했다면 최신 버전을 다시 확인한다. 대화 첨부와 HTML 코드 블록은 **사본으로 저장**을 사용한다. **주석**을 눌러 미리보기 위치, 문서 페이지 또는 편집기에서 선택한 행에 의견을 쓰면 현재 대화 입력에 추가된다. 입력 내용을 검토한 뒤 보낸다.
- 파일 읽기·다운로드·쓰기·MCP 리소스 열기는 로그인 사용자의 작업공간 소유권을 확인한다. 다른 사용자의 파일이나 호스트 절대 경로를 URL로 공개하지 않는다. 원본 바이트나 저장 경로를 제공하지 않는 도구의 원격 파일 ID는 상태로 표시된다. 과거 응답은 네이티브 대화 재개 시 남아 있는 결과를 복원한다.
- 구현 기준은 설치된 App Server의 `ThreadItem`, `ImageGenerationItem`, `McpResourceReadParams`와 파일 검토·주석·브라우저 기능이다. [공식 파일 검토 안내](https://learn.chatgpt.com/docs/artifacts-viewer) · [공식 브라우저 안내](https://learn.chatgpt.com/docs/browser?surface=app)

운영에서 사용 중인 파일 뷰어와 복구 경로는 [배포·검증 기록](releases/miy-works-codex-artifacts-2026-11-30.json)에 있다.

### 계획과 참조 파일

- 새 대화의 작업 모드는 **실행**이다. **계획**을 선택하면 Codex가 같은 대화에서 소스를 조사하고 확인 질문을 보낸다. 선택지나 직접 입력으로 답한다. 계획용 실행기는 소스와 산출물을 읽기 전용으로 열고 전용 읽기 위임으로 프로젝트 CLI와 MCP를 사용한다.
- 답변을 보내면 해당 대화의 **내 답변**에 질문과 응답이 함께 남는다. 새로고침하거나 지난 대화를 열어도 볼 수 있다. 비공개 입력은 응답을 보냈다는 사실만 표시한다.
- 모바일과 데스크톱 모두 대화 상단에 현재 작업 상태가 표시된다. 계획을 실행하면 **계획 v1 구현 중**처럼 버전이 표시되고, 진행 중인 단계나 Codex가 남긴 최근 진행 내용을 눌러 펼칠 수 있다. 입력창의 **컨텍스트 N% 남음**은 모델이 이 대화에서 더 사용할 수 있는 컨텍스트 비율이다.
- 계획 패널 상단에서 선택한 버전의 구현 상태를 확인한다. 첫 실행 전에는 하단에 구현과 수정 선택지가 보인다. 구현 중에는 상태를 표시하고, 작업이 끝나면 계속 수정할 수 있다. 중단되거나 실패한 버전은 다시 실행할 수 있다.
- 계획 작성이 끝나면 오른쪽 **계획** 패널이 해당 버전을 자동으로 연다. **이 계획으로 실행**은 선택한 버전의 원문과 참조 파일로 구현을 시작한다. **계획 계속 수정**은 같은 버전을 기준으로 수정할 내용을 입력하도록 대화로 돌아간다. 패널을 닫아도 완성된 계획은 대화에 남고 **계획 v번호 검토**로 다시 열 수 있다. 지난 대화는 **이 대화 이어가기** 후 실행하거나 수정한다.
- **파일 → 참조 파일**은 내 작업공간의 원본 보관함이다. 입력창의 **파일 첨부**에서 기존 파일을 고르거나 새 파일을 올린다. 입력창에 파일을 끌어놓을 수도 있다. 선택한 원본은 실행기에 읽기 전용으로 제공되며, 파일만 보내거나 진행 중인 작업에 추가할 수 있다. 계획 수정 시에는 이전에 사용한 참조를 입력창에서 확인하고 선택을 바꿀 수 있다.
- 파일당 50 MiB, 작업공간당 500 MiB·활성 200개, 메시지당 선택 20개를 허용한다. 파일 해석에는 실행기에 있는 도구를 사용한다. 삭제한 원본은 메시지와 계획에 **삭제됨**으로 표시한다. **원본 복구**에서 크기와 SHA-256이 일치하는 파일을 올리면 같은 버전으로 다시 실행할 수 있다.
- 계획과 파일 메타데이터는 콘솔 SQLite, 원본은 같은 비공개 콘솔 상태 디렉터리 아래의 작업공간별 `references`에 보관한다. 배포 전 상태 백업에는 둘 다 포함한다. 바이너리 전송은 전용 PUT 경로를 사용한다. [기존 MIY 첨부 설계](https://github.com/hurxxxx/miy/blob/188a8cefeced849ae0ca507654eee5493a28decd/docs/apps/codex-console/README.md#L1399-L1429)


## 데모 계정 연결

1. 기존 MIY 관리 화면에서 `testadmin1`, `testadmin2`를 생성하고 각 사용자의 ID(UUID)를 복사한다.
2. Codex 콘솔의 `admin` 창에서 **Codex 데모 세션 → 데모용 MIY 계정 등록**을 연다. 이름과 해당 UUID를 짝지어 각각 한 번 등록한다.
3. 계정별로 별도의 브라우저 프로필을 열어 각자 MIY 로그인을 한다. 각 창의 **Codex 데모 세션 → 브라우저 연결 코드 발급**으로 코드를 받는다. `admin` 창에서 해당 MIY 계정을 고르고 5분 안에 코드를 입력해 **이 브라우저 연결**을 누른다.
4. 각 창에서 본인의 MIY 개발 권한을 승인하고 작업공간을 연다. 작업공간·대화 기록은 MIY 사용자 ID로 조회하며 같은 MIY 계정으로 다시 로그인하면 이어갈 수 있다. 재로그인한 데모 브라우저는 새 연결 코드를 발급한다.
5. `admin` 창의 **내가 연결한 데모 모두 종료**로 두 연결을 함께 끊거나, 데모 계정에서 **이 브라우저의 데모 종료**로 한 연결만 끊는다. 승인한 관리자 또는 해당 데모 브라우저의 콘솔 로그아웃·세션 만료(로그인 후 8시간)에도 권한이 끝난다. 실행기의 권한 회수 주기는 10초다.

## 구현 계획과 경계

| 순서 | 결정 및 구현 |
| --- | --- |
| 1. 참조 검토 | v1의 Codex App Server RPC, 원격 실행기, 모르는 turn의 재전송 방지 방식을 검토했다. v2에서는 프로젝트 생성·복원·지침·MCP·서버 빌드에 게시된 MIY CLI를 사용한다. [참조 코드](https://github.com/hurxxxx/miy/tree/188a8cefeced849ae0ca507654eee5493a28decd/apps/codex-console-api/src/codex_console) |
| 2. 로그인과 소유권 | 별도 OIDC PKCE 클라이언트 `miy-codex-web`과 호스트 전용 보안 쿠키를 사용한다. 게이트웨이가 사용자 subject를 정한다. 백엔드는 각 작업공간 API에서 subject·room을 함께 조회하고 허용 목록을 확인한다. 웹 API에 원시 Codex RPC나 호스트 thread 목록을 제공하지 않는다. |
| 3. 계정과 작업공간 | Codex 컨트롤러는 사용자별 프로필을 사용한다. 프로젝트 명령과 MCP는 별도 컨테이너에서 수행된다. 이 컨테이너에는 작업공간·해당 작업용 홈과 읽기 전용 도구만 제공한다. 서버 계정 어댑터는 사용자와 데모 연결, 구독 이메일을 확인한 뒤 단기 인증 파일을 컨트롤러에 읽기 전용으로 연결한다. systemd는 서버 계정의 `auth.json` 한 파일만 읽기 전용으로 제공한다. 갱신 토큰은 컨트롤러에 전달하지 않는다. 개인 CLI가 인증을 갱신하면 다음 발급에서 최신 파일을 읽는다. 만료된 경우 운영자가 서버 소유자 계정에서 Codex 인증을 갱신해야 한다. |
| 4. 세션과 게시 | 대화·턴·승인·빌드 검토는 서버에 저장한 작업공간에 결합한다. 승인 대기는 해당 실행 프로세스 수명에 한정한다. 재연결은 저장된 thread를 재개하고 이미 기록한 항목을 중복 저장하지 않는다. 사람의 게시 요청은 개인 MIY 세션으로 처리하고 동일한 요청 ID로 조회·재시도한다. |
| 5. 스트리밍과 대화 기록 | 화면은 [App Server 문서](https://developers.openai.com/codex/app-server)와 설치된 Codex에서 생성한 프로토콜 스키마(`codex app-server generate-ts`)를 기준으로 한다. `item/completed`만 저장 항목의 기준으로 쓰고, 진행 중인 추론 요약·답변·명령 출력·파일 패치·계획·turn diff·토큰 사용량은 실행기 메모리에서 항목별 revision으로 관리한다. 브라우저는 저장 이벤트 커서와 revision을 보내는 대기 요청(최대 25초, 변경 시 즉시 응답)으로 바뀐 항목만 받는다. 저장 이벤트는 크기를 제한한 typed 본문(`assistant`, `reasoning`, `command`, `fileChange`, `tool`, `webSearch`, `plan`, `turn` 등)이며 thread별로 묶는다. 새 대화는 같은 작업공간에서 `thread/start`, 지난 대화 이어가기는 `thread/resume`이다. 작업공간 준비와 CLI·MCP 확인은 서버 작업으로 실행하고 진행 단계를 같은 피드로 보낸다. |

## 운영

콘솔을 같은 플랫폼 소스로 별도 사이트에 설치할 수 있다. 사이트별 DNS·인증서·소유자·표시 이름은 운영 설정으로 관리한다. 각 사이트의 Core·IdP·작업공간과 Codex 인증을 사용한다.

### 사이트 프로필

[예시 프로필](../ops/codex-console/site-profile.example.json)을 사이트 운영 경로에 복사해 채운다. 설치와 갱신에 사용하는 프로필은 root가 관리한다. 브라우저에 공개하는 브랜드 JSON과 운영 프로필은 별도 파일이다.

- `core_state`는 대상 Core의 기존 `server.json`이 있는 디렉터리다. 포털, dev 포털, IdP issuer, 로컬 Keycloak 관리 주소와 게시 CLI 디렉터리는 이 설치의 설정에서 읽는다. 웹 콘솔이 사용하는 앱 UUID·개발 프리뷰·승인 API를 지원하는 Core와 게시 CLI·SDK를 먼저 준비한다.
- `origin`은 `https://codex.<사이트 도메인>`이다. dev 포털은 동일 도메인의 한 단계 아래 호스트를 사용한다. Core 서비스 환경에 `MIY_HOSTED_PREVIEW_DOMAIN=<사이트 도메인>`을 설정한다. DNS와 TLS는 콘솔 호스트와 `preview-<32자리 UUID>.<사이트 도메인>`을 모두 지원해야 한다.
- `local_owner`는 해당 설치에서 허용할 MIY subject UUID다. `owner_email`과 `owner_auth`는 운영자가 선택한 서버 Codex 계정의 이메일과 인증 파일 경로다. systemd는 지정한 파일만 서비스 내부에 읽기 전용으로 연결한다. 비밀번호·토큰 내용은 프로필에 넣지 않는다.
- 도구 경로에는 버전이 고정된 실제 설치를 지정한다. `native_codex_root`는 `bin/codex`와 함께 배포되는 App Server 헬퍼와 리소스를 포함한다. `toolchain`·`node`·`pnpm`은 실행 컨테이너가 읽기 전용으로 붙이는 도구 디렉터리다. `personal_client`를 지정하면 갱신기는 그 개인 CLI의 파일 해시도 비교한다.
- 선택적인 `site_brand_file`은 웹 서버가 읽을 수 있는 공개 JSON 파일이다. 같은 파일을 [플랫폼 브랜딩](SETUP.md#사이트-브랜딩)에도 연결할 수 있다.

프로필 변경으로 기존 콘솔의 주소나 인증 소유자를 이전하려면 이전 설치 상태를 백업하고 별도 전환한다. 파일 갱신기는 설치된 콘솔의 출처와 소유자에 맞는 프로필을 사용한다.

### 배포 경로

- HTTPS와 정적 UI는 `/etc/nginx/conf.d/miy-codex.conf`와 `/var/www/miy-codex`, 루프백 API는 `miy-codex-web`(18148), 격리 실행기는 `miy-codex-runtime`, 기존 로그인 읽기는 `miy-codex-owner.socket`이 담당한다. 서비스·설치 원본은 [ops/codex-console](../ops/codex-console)이다.
- `/etc/miy-codex/allow.json`은 허용할 MIY subject UUID의 JSON 배열이다. 관리 콘솔에서 ID를 확인한다. 변경본을 같은 디렉터리에서 유효성 검사한 후 `root:miy-codex`, `0640`으로 원자 교체한다. 요청마다 다시 확인하고 실행 중 컨트롤러도 10초 주기로 회수한다. 사용자 이름이나 Codex 이메일만으로 MIY 권한을 부여하지 않는다.
- `/etc/miy-codex/config.json`의 `local_owner`와 `owner_email`이 서버 로그인 소유자 한 명을 지정한다. 재설치 시 이 설치에서 승인한 두 값을 사용한다. 이 소유자가 등록한 두 MIY 사용자에게는 브라우저마다 승인한 데모 연결만 유효하다. 등록 정보는 게이트웨이가 생성하는 `/var/lib/miy-codex-demo/testadmin1`과 `testadmin2`에 저장한다. 계정을 재발급해 UUID가 바뀌면 관리자가 기존 연결을 종료하고 운영자가 해당 이름의 등록 파일을 제거한 후 새 UUID를 등록한다.
- `/var/lib/miy-codex`는 사용자별 프로필·MIY 연결·작업공간·대화 DB, `/var/lib/miy-codex-web`은 브라우저 세션·데모 연결 DB다. 두 디렉터리는 각 서비스 계정 전용이다. 실행기의 dev 위임은 최대 24시간이다. 통신이나 인증 잠금 오류가 나면 조회를 한 번 재시도한다. 위임 교체는 별도 CLI 프로필에서 발급 대상과 권한을 확인한 뒤 활성화한다. 콘솔 SQLite에 활성 프로필과 정리할 위임 ID를 기록하므로 재시작 후에도 교체를 마무리할 수 있다. 권한 만료 후 **CLI·MCP 확인**으로 다시 발급한다.
- 콘솔 상태는 기존 Core 일일 백업의 대상 디렉터리 밖에 있다. 콘솔을 복구용으로 보관하려면 두 서비스가 중지된 상태에서 위의 두 상태 디렉터리, 데모 계정 등록 디렉터리 `/var/lib/miy-codex-demo`와 `/etc/miy-codex`를 root 전용 `/srv/miy-backups/codex-console/<UTC시각>`에 `cp -a --parents`로 복사한다. `/var/lib/miy-codex`와 `/etc/miy-codex`는 마지막 이름이 같으므로 원래 경로를 유지해야 섞이지 않는다. 별도 영역에 복원해 해시·소유권·모드와 SQLite `integrity_check`를 확인한 뒤 서비스를 시작한다. 증거 자료에 계정 파일·대화·SQLite 파일을 포함하지 않는다.
- 구독 데모와 개인별 MIY 승인은 [운영 반영 기록](releases/miy-works-codex-demo-2026-11-30.json)에 기록한다. 변경한 게이트웨이·Python 모듈·systemd 설정을 설치하고 정적 파일은 assets 추가 후 `index.html`을 원자 교체한다. 시작할 때 게이트웨이가 `browser.db`에 데모 연결 테이블을, 실행기가 `console.db`에 MIY 승인 상태 테이블을 추가한다. 복구할 파일과 검사는 반영 기록에서 확인한다.
- 운영 중지 또는 첫 도입 롤백은 허용 목록을 빈 배열로 교체한 뒤 `miy-codex-web`, `miy-codex-runtime`, `miy-codex-owner.socket`을 중지한다. 전용 Nginx 설정을 비활성화하고 `nginx -t` 후 reload한다. 전용 Keycloak 클라이언트를 비활성화한다. 사용자 상태는 복구용으로 보존한다.

### 빌드와 검증

개발 작업본에서 다음을 실행한다.

```bash
cargo build --release --locked -p miy-codex-console
pnpm install --frozen-lockfile --filter @miy/codex-console
pnpm --filter @miy/codex-console build
cargo test --release --locked -p miy-codex-console
PYTHONDONTWRITEBYTECODE=1 python3 -m unittest discover -s ops/codex-console
node ops/codex-console/check-browser.mjs
docker build -f ops/codex-console/DocumentPreview.Dockerfile -t miy-codex-document-preview:1 ops/codex-console
setpriv --reuid=miy-codex --regid=miy-codex --groups=docker,miy-codex env PYTHONDONTWRITEBYTECODE=1 python3 ops/codex-console/check-file-workspace.py
docker build -t miy-codex-runner:1 ops/codex-console
```

브라우저 검사는 기본으로 모의 응답을 사용한다. 실제 로그인 진입도 확인하려면 대상 설치의 `MIY_CODEX_TEST_ORIGIN`과 `MIY_CODEX_TEST_IDENTITY_ORIGIN`을 함께 지정한다.

새 설치는 `MIY_CODEX_CLIENT_BIN`에 같은 소스로 `cargo build --release --locked --no-default-features -p miy`를 실행해 만든 웹 전용 CLI 바이너리를 지정한다. 게이트웨이, 웹 빌드와 실행기 이미지를 준비하고 root로 `ops/codex-console/install.sh "$site_profile"`을 실행한다. 운영 중인 콘솔의 파일 갱신은 아래 명령을 사용한다. `$stage`는 실제로 빌드한 게이트웨이·웹 파일·CLI-only 바이너리를 준비할 전용 디렉터리, `$backup`은 root 전용 롤백 디렉터리의 새 경로다.

```bash
python3 ops/codex-console/update_installed.py --site-profile "$site_profile" stage "$stage" --gateway "$gateway" --client "$client" --web "$webdist"
python3 ops/codex-console/update_installed.py --site-profile "$site_profile" preflight "$stage"
ops/codex-console/install.sh "$site_profile" apply "$stage" "$backup"
python3 -I ops/codex-console/check-release-isolation.py --gateway /opt/miy-codex/service/miy-codex-console --service /opt/miy-codex/service
```

갱신기는 실행 중인 대화나 프리뷰가 있으면 그 작업이 끝날 때까지 적용을 보류한다. 기존 브라우저·작업공간 DB를 일관된 SQLite 스냅샷으로 보관하고 웹 실행기, 웹 전용 CLI와 SDK 카탈로그, 정적 자산, Nginx 가상 호스트만 교체한다. 적용 과정에서 오류가 발생하면 이전 파일과 서비스를 복원한다. 이후 수동 복구는 같은 프로필로 `ops/codex-console/install.sh "$site_profile" rollback "$backup"`을 실행한다. 롤백 시에도 이후 생성된 작업공간·대화는 유지된다.

`check-project-mcp.py`는 콘솔 실행 계정으로 실행한다. Docker 내부 테스트 네트워크에서 임시 포털과 위임을 만들어 실제 App Server로 실행·계획 전환, 자격증명 갱신·회수 및 동시에 열린 다른 작업공간의 프로젝트 MCP 호출을 검증한다. Linux CLI 변경 검사에서 실행하며, 기존 설치의 preflight와 apply는 배포 후보 CLI와 실행기 코드로 같은 검사를 통과한 뒤 진행한다.

`check-native.py`는 지명된 계정으로 실제 모델 요청을 보내며 임시 작업공간에 파일 하나를 만든다. 프로젝트 MCP 호출과 대화 재개를 확인하고, 승인되지 않은 다른 사용자의 작업공간과 구독이 분리되는지 검사한 뒤 임시 상태를 제거한다.

```bash
setpriv --reuid=miy-codex --regid=miy-codex --groups=docker,miy-codex \
  env PYTHONDONTWRITEBYTECODE=1 python3 ops/codex-console/check-native.py
```
