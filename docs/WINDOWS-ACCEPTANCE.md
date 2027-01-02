# Windows 설치와 사용자 인수

- 작성일: 2026-11-03 · 정리일: 2027-01-02
- 대상: [후보 파일](releases/windows-candidate.json)에 고정한 현재 게시 후보. 지금은 CLI **0.37.0** / SDK 번들 **0.24.0**, CLI source `caf7968417fdcf8b7e6d8f1130cdbd8c72ae36f2`, 설치기 source `d2980b92485ad315d856dd680f107c2ad9db9069`
- 상태: 0.36.0에서 실패한 두 가지(Visual C++ 런타임이 없는 PC의 실행, 높은 화면 배율의 글자 잘림)를 고친 [0.37.0](CLI-RELEASE.md#miyworks-개인-cli-0370)을 게시했다. 아래 절차로 인수한다. Windows 11 ARM64 가상 머신에서는 바로 전 설치기(`009f8d9`)로 [새 설치와 실행을 확인했다](releases/windows-runtime-2027-01-02.md#windows-11에서-0370-설치). 지금 설치기는 Windows 11에서 아직 실행하지 않았다. **사용자 Windows 11 x64 실행은 `NOT_RUN`이다.** 사용자가 실행한 뒤 실행별 기록은 `docs/releases/`에 남기고 아래 결과표의 현재 상태를 갱신한다.

Windows 사용자의 GUI·수동 설치, 갱신·제거와 실제 PC 인수는 이 문서에서 관리한다. 설치 파일의 빌드·출처 검증·서버 게시는 [CLI 릴리스](CLI-RELEASE.md)가 담당한다. 이전 후보의 [0.10.0 게시·다운로드 확인](releases/pilot-0.10.0-2026-11-15-deployment.json), [0.6.3 인수 절차](archive/results/WINDOWS-0.6.3-ACCEPTANCE.md), [버전별 검증 기록](archive/results/WINDOWS-VALIDATION.md), [설치기 도입 기록](archive/cli/WINDOWS-INSTALLER.md)은 보관 이력이다. Windows Server CI와 과거 Windows PASS를 현재 후보의 Windows 11 통과로 옮기지 않는다.

이 절차는 **현재 게시된 0.37.0**을 대상으로 한다. 서버의 [사내 최소 계약](APP-BOUNDARIES.md#확정-결정)은 업무 앱 프레임 실행과 단일 IP HTTPS의 prod 포털·dev 포털·관리/로그인 콘솔 세 출처다. Keycloak과 device CLI 승인은 콘솔에 두며 도메인·내부 DNS·추가 IP는 필수가 아니다. 현재 서버 반영 여부와 주소는 [운영 안내](SERVER-OPERATIONS.md)를 따른다. 아래 Windows 검사는 사용자 수행 NOT_RUN이며 Linux·기존 HTTP IP 결과를 이 인수로 이월하지 않는다. 게시 설치기 바이트는 변경하지 않는다.

## 설치기 동작과 일반 설치

일반 사용자는 [설치 화면](https://portal.miy.works/cli/install#cli-setup)에서 직접 다운로드 목록을 열고 Windows x64 GUI 설치 파일을 받는다. 설치 파일에는 CLI와 설치 스크립트가 포함되어 있어 설치 중 GitHub에서 다시 받을 필요가 없다. 서버 주소는 파일에 내장하지 않으므로 같은 검증 파일을 여러 회사가 배포할 수 있다. Windows에 포함된 .NET Framework를 사용하는 GUI이며, 현재 후보는 Authenticode 미서명 상태다. 출처·해시를 확인하고 조직 정책에 따라 실행한다.

1. 아래 [후보와 출처](#후보와-출처)를 대조한 파일을 연다. 사용자 인수 결과를 남길 때는 [공개 파일 준비](#공개-파일-준비-두-powershell에서-각각-실행)를 먼저 수행한다.
2. 회사의 **prod 포털** HTTPS 주소를 입력하고 연결을 확인한다. 주소는 포털 설치 페이지의 **Windows 설치 파일 다운로드** 버튼 아래 ‘설치에 입력할 서버 주소’에 복사 버튼과 함께 나온다. 기본 도메인·IP는 없으며 [HTTPS 확인 항목](#세-https-출처의-windows-확인-항목)의 사설 CA·IP SAN 조건을 따른다.
3. **설치**를 누른다. GUI는 `%LOCALAPPDATA%\Programs\miy\bin`과 사용자 PATH를 관리한다. 폴더·연결 이름·PATH 선택란은 제공하지 않는다.
4. 설치 후 같은 버전의 설치 버튼은 비활성화되고 **CLI 제거**가 활성화된다. 새 버전 파일에서는 갱신할 수 있다.
5. 새 PowerShell에서 `miy auth login`을 실행해 브라우저에서 승인하고 `miy auth status`로 확인한다. GUI에는 로그인 버튼이 없다. 앱 개발은 [실행 안내](RUNNING.md)를 따른다.

기존 연결·인증정보는 보존한다. 같은 서버 주소는 기존 연결을 재사용하고 새 주소의 연결 이름은 충돌 없이 정한다. 관리자로 승격하거나 시스템 PATH를 바꾸지 않는다. 실행 파일이 사용 중이면 CLI/MCP를 정상 종료한 뒤 재시도하며 강제 종료하지 않는다. 제거 대상은 GUI가 설치한 CLI와 그 사용자 PATH 항목이며 설정·인증정보·프로젝트·앱 데이터는 남긴다. 사용자 지정 경로의 기존 스크립트 설치는 아래 수동 경로로 관리한다.

## 수동 ZIP 설치·갱신·제거

사용자 지정 경로나 진단을 위한 보조 경로다. 수동 설치의 실행 결과는 GUI 인수와 별도로 기록한다. 아래 GUI용 사전·후검사만으로 사용자 지정 경로의 수동 설치를 검증했다고 판단하지 않는다.

ZIP을 신뢰한 배포 위치에서 받고 게시된 SHA-256과 대조한 다음 별도 디렉터리에 풀어 설치 스크립트를 실행한다. ZIP 내부에는 `miy.exe`, `release.json`, 설치·갱신·제거 스크립트와 공통 라이브러리가 있다. 설치 스크립트 자체도 검증한 ZIP 또는 확인한 소스 checkout에서 사용한다.

일반 사용자 계정의 Windows x64 PowerShell 5.1/7에서 다음과 같이 실행한다. 기본 설치 위치는 `%LOCALAPPDATA%\Programs\miy\bin`이다. 예제의 파일명과 SHA-256은 [miy.works에 게시한 0.36.0 Windows x64 ZIP](#후보와-출처)의 값이다. 다른 후보를 검사할 때는 해당 후보의 파일명과 해시를 함께 확인한다.

```powershell
$ExpectedSha256 = 'd5c9a87a698c2af8c9e6e9b4d539cf4bb2dbc8bb88559be47e81654432306918'
$Archive = (Resolve-Path '.\miy-0.36.0-x86_64-pc-windows-msvc.zip').Path
if ((Get-FileHash -LiteralPath $Archive -Algorithm SHA256).Hash -ne $ExpectedSha256) { throw 'ZIP checksum mismatch' }
Expand-Archive -LiteralPath $Archive -DestinationPath '.\miy-release-0.36.0'
powershell.exe -NoProfile -ExecutionPolicy Bypass -File '.\miy-release-0.36.0\install-cli.ps1' -ArchivePath $Archive -Sha256 $ExpectedSha256
if ($LASTEXITCODE -ne 0) { throw "Install failed: $LASTEXITCODE" }
& "$env:LOCALAPPDATA\Programs\miy\bin\miy.exe" --version
if ($LASTEXITCODE -ne 0) { throw "CLI failed: $LASTEXITCODE" }
```

`-ExecutionPolicy Bypass`는 위 자식 PowerShell 프로세스에만 적용된다. 설치기는 시스템/사용자 실행 정책이나 profile을 변경하지 않는다. PowerShell 7에서는 `powershell.exe` 대신 `pwsh`를 사용할 수 있다. 조직의 적용 정책으로 스크립트 실행이 제한된 환경은 그 정책에 맞는 실행 방식을 사용한다.

설치기에 `-AddToPath`를 명시한 경우에만 사용자 PATH에 설치 경로를 추가한다. 현재 터미널의 PATH는 자동으로 바꾸지 않는다. 다른 드라이브나 한글/공백이 있는 경로는 `-InstallDir 'D:\도구 모음\miy'`로 지정한다. 기존 사용자 파일이 있는 미관리 디렉터리, junction/symlink를 통과하는 경로, 다른 사용자가 수정할 수 있는 설치 디렉터리는 거부한다.

업데이트는 검증한 새 배포물의 외부 스크립트로 실행한다.

```powershell
pwsh -NoProfile -ExecutionPolicy Bypass -File '.\miy-release-0.36.0\update-cli.ps1' -ArchivePath $Archive -Sha256 $ExpectedSha256
if ($LASTEXITCODE -ne 0) { throw "Update failed: $LASTEXITCODE" }
pwsh -NoProfile -ExecutionPolicy Bypass -File '.\miy-release-0.36.0\uninstall-cli.ps1'
if ($LASTEXITCODE -ne 0) { throw "Uninstall failed: $LASTEXITCODE" }
```

사용자 PATH 항목도 제거하려면 제거 명령에 `-RemoveFromPath`를 명시한다. 사용자 지정 설치 경로는 갱신·제거에서도 같은 `-InstallDir`를 전달한다. 명시적인 `-Version VERSION`을 사용하면 신뢰한 기존 설치기가 명시 버전의 ZIP과 체크섬을 GitHub Releases에서 받아 검증한다. `latest`를 자동 선택하지 않는다. 공개 릴리스가 아직 없으면 이 원격 경로는 사용할 수 없다.

설치기는 SHA-256, ZIP 경로, PE x64 header, 내부 binary hash, 실제 `--version`을 먼저 검사한다. Windows가 CLI를 실행하지 못하면 0.37.0부터 `0xC0000135` 같은 오류 코드를 보여 주고 종료 코드 7로 끝낸다. 이때 기존 파일과 설정은 그대로 둔다. 실행 중인 CLI/MCP 때문에 파일을 교체할 수 없으면 종료 코드 6으로 거부한다. 프로세스를 강제로 종료하거나 실행 중인 CLI가 자기 파일을 덮어쓰게 하지 않는다. 실행 파일 교체와 제거는 설치 디렉터리의 소유한 `miy.exe`와 metadata를 대상으로 한다. `-Server`를 전달한 설치는 사용자 설정이 없을 때만 기본 연결을 추가하며, 기존 설정·인증·프로젝트·앱 데이터와 사용자 파일은 보존한다. 이전 버전 backup도 남긴다.

중단 기록은 `.miy-install-journal.json`, backup은 `.miy-backups/ID/`에 있다. 다음 외부 설치/갱신/제거가 기록을 확인해 회복한다. 다른 프로세스의 파일 잠금이나 사용자 수정·backup 변조로 복구가 불가능하면 journal과 backup을 유지하고 오류를 반환한다. 그 경우 설치 디렉터리를 지우지 말고 원인을 해결한 뒤 재실행한다. PowerShell 5.1은 native 명령의 실패만으로 자동 중단하지 않으므로 각 명령 직후 `$LASTEXITCODE`를 검사한다.

## 세 HTTPS 출처의 Windows 확인 항목

검증할 서버의 세 출처와 CA 경로를 운영 담당자가 확인한 값으로 바꾼다. 아래 IP 예시는 실제 운영 도메인과 별개인 사설 CA 환경이다. 회사 CA의 공개 인증서만 사용하고 서버 개인 키를 PC로 복사하지 않는다.

```powershell
# 조직에서 확인한 CA 인증서를 현재 사용자의 신뢰 저장소에 등록
Import-Certificate -FilePath C:\miy-certs\company-ca.cer -CertStoreLocation Cert:\CurrentUser\Root
miy context add internal --url https://192.168.10.20:8443 --ca-file C:\miy-certs\company-ca.pem
miy --context internal auth login
```

- 브라우저에서 prod 포털 :8443, dev 포털 :9444, 콘솔 :9443 모두 인증서 경고 없이 열린다. IP 배치라면 실제 IP가 SAN에 있어야 한다. 브라우저를 재시작해 CA 신뢰를 적용하며 경고 무시·`--insecure`를 사용하지 않는다.
- CLI가 여는 포털의 `/cli/authorize/{id}`와 기기 코드의 `/cli/device/{id}`에서 설정된 콘솔로 이동한다. CLI 0.37.0부터는 `miy auth login`이 기본 브라우저를 열고, 승인하면 코드 입력 없이 명령이 끝나는지 PowerShell과 코딩 에이전트에서 각각 확인한다. 거절, Ctrl-C, `--device-code`와 WSL의 기기 코드 전환도 확인한다. Windows 방화벽 허용 창이 뜨면 기록한다(로컬 주소만 쓰므로 뜨지 않아야 한다). Keycloak 로그인과 승인은 콘솔에서 처리되고 prod/dev/console은 각각 목적별 세션을 만든다.
- 명시적 use가 없는 prod 배포자는 콘솔에서 관리할 수 있지만 포털에서 그 앱에 입장하지 못한다. dev develop 미리보기는 dev 포털에서만 동작하고 prod 포털의 dev 경로는 dev 포털로 이동한다. 각 환경 앱의 직접 링크/reload를 확인한다.
- 콘솔 개인 CLI 화면에서 device와 legacy 연결을 확인하고 자기 연결만 회수한다. 브라우저 logout으로 독립 CLI가 자동 회수됐다고 판단하지 않는다.
- 새 CA·인증서로 수동 교체한 뒤 브라우저와 `miy --context internal auth status`를 다시 확인한다. 만료·다른 IP 인증서는 거부돼야 한다. 원래 CA/인증서로 복구한 결과도 기록한다.

이 항목은 사용자 Windows 실행 `NOT_RUN`이다. Linux의 격리 TLS·브라우저 결과를 Windows 통과로 옮기지 않는다.

## 후보와 출처

[검사기](../scripts/check-windows-published-installer.ps1)는 후보 파일의 값을 기대값으로 쓴다. 공개 API·`.sha256`·실제 파일이 서로 맞는지에 더해, 게시 파일이 **CI가 만든 파일과 같은지**를 서버와 무관하게 대조한다.

| 항목 | 후보 파일 값 | 출처 |
| --- | --- | --- |
| 설치 파일 | `MiySetup-0.37.0-windows-x64.exe`, 8,673,280 bytes, SHA-256 `bb96cb0fb6b18b747323e52ec5c7ccf315bb5ec20b1f05e258c8e5a0a160bdfc` | Windows 설치 파일 CI run `53226194233` |
| CLI ZIP | `miy-0.37.0-x86_64-pc-windows-msvc.zip`, SHA-256 `ecedba4de4a0a6bc173b06a859bc99ab360d10d190fcc3f5bad3f60deb54b779` | CLI 후보 CI run `53215180074` |
| ZIP 안 `miy.exe` | SHA-256 `b7538c3f0e78576f9e82fb43bd9893b78f83665ebbeeb59ffa394917fb7a0123` | 같은 run |
| 기록 | [0.37.0 배포 기록](releases/miy-works-0.37.0-2027-01-02.json) | CLI는 2027-01-01 UTC, 지금 설치기는 2027-01-02 UTC에 다운로드 서버 게시 |

2027-01-02에 macOS에서 포털의 공개 API, EXE·ZIP과 각 `.sha256`을 내려받아 버전·출처·해시를 대조했다. Windows Server 2022 CI는 설치·갱신·보존·제거·주소 오류 구분·화면 배율 등 27항목을 통과했다(PowerShell 5.1.20348.6016). Windows 11 사용자 인수는 `NOT_RUN`이다.

검사기는 실행할 때마다 API를 다시 읽고 다음을 모두 확인한다. API가 다른 후보로 바뀌었거나 후보 파일과 다르면 중단한다.

- 버전과 source commit
- EXE와 ZIP의 관계, 각 `.sha256`
- 실제 파일 해시와 CI 고정 해시
- ZIP 안 `release.json`과 내장 CLI 해시
- EXE 안의 provenance, 동일 ZIP 포함 여부

해시와 provenance는 Authenticode 서명이나 독립 서명 attestation을 대신하지 않는다. 현재 후보는 서명되지 않아 게시자 경고가 날 수 있으며, 보안 정책을 일괄 해제하지 않는다.

**새 릴리스로 바꿀 때:**
1. 배포 기록의 CI 해시로 `docs/releases/windows-candidate.json`을 갱신한다.
2. Linux의 `pwsh`로 문법 검사를 하고, 공개 API와 대조한다.
3. 이 문서의 후보 표를 갱신한다.

## 준비와 범위

- **세션:** Windows 11 x64의 **관리자가 아닌 사용자 세션**에서 실행한다. 관리자 PowerShell, Windows Server, ARM64는 검사기가 거부한다.
- **TLS:** 회사 TLS 신뢰가 정상인 환경에서 HTTPS로 접근하고, 인증서 검사를 끄지 않는다.
- **PowerShell:** Windows PowerShell 5.1(`powershell.exe`)과 PowerShell 7 x64(`pwsh.exe`)를 각각 준비한다. 검사기는 PowerShell 설치·PATH·실행 정책·프로필·Git 전역 설정을 바꾸지 않는다. 실행 정책에 막히면 조직 정책에 맞는 별도 프로세스 실행을 쓰고, 전역 `Set-ExecutionPolicy`로 우회하지 않는다.
- **checkout 위치:** 저장소는 로컬 디스크에 checkout한다. 한글·공백 경로는 괜찮다. 심볼릭 링크·junction·UNC 경로는 쓰지 않는다. 검사기는 checkout 안의 후보 파일을 읽으므로 이 문서와 같은 commit을 쓴다.
- **설치 환경:**
  - 새 설치는 기존 MIY 설치가 없는 별도 일반 사용자 프로필이나 시험 PC에서 한다.
  - 갱신은 이전 버전이 이미 설치된 환경에서 한다. 같은 버전 재실행은 중복 설치 방지 확인일 뿐 갱신 통과가 아니다.
  - 이전 버전 환경이 없으면 갱신은 `NOT_RUN`으로 둔다. 검사하려고 현재 설치를 자동 downgrade하지 않는다.

검사기가 하는 일은 다음뿐이다.
- 공개 EXE/ZIP을 내려받아 출처를 검증한다. 내려받은 코드·GUI·CLI는 실행하지 않는다.
- OS·CPU·PowerShell 환경, 단계, 종료코드, 파일 해시, 보존 비교 결과를 기록한다.
- 기존 config의 context 항목, 암호화 credential 파일과 marker, 선택한 프로젝트의 전후 지문을 비교한다. 기존 context는 보존돼야 하고, 설치 때 새 context·활성 선택이 바뀌는 것은 허용한다. 제거 때는 config 바이트도 같아야 한다.

**보존 비교의 한계:**
- Windows Credential Manager의 값은 읽지 않는다. credential 파일 지문이 같다고 vault 인증정보를 쓸 수 있다는 뜻은 아니므로, 기존 로그인 사용성은 사용자가 따로 확인한다.
- context·credential 파일이 없거나 프로젝트를 지정하지 않았으면 해당 보존 항목은 `NOT_RUN`이다.
- 프로젝트의 `.git`, `node_modules`, `target`, `dist`, `.local`은 비교에서 뺀다. 나머지 파일이 10,000개를 넘거나 파일 하나가 512MiB를 넘으면 중단한다.
- 이 비교를 디스크 전체·앱 DB·원격 데이터의 보존 증거로 넓히지 않는다.

## 공개 파일 준비: 두 PowerShell에서 각각 실행

저장소 루트에서 실행한다. PowerShell 5.1에서는 네이티브 프로그램 실패가 예외가 되지 않으므로 **호출 직후마다** `$LASTEXITCODE`를 확인한다.

```powershell
$checker = '.\scripts\check-windows-published-installer.ps1'
$portalOrigin = Read-Host '설치 파일을 게시한 포털의 HTTPS 주소'
$shell = (Get-Process -Id $PID).Path
$PSVersionTable.PSVersion.ToString()
& $shell -NoLogo -NoProfile -NonInteractive -File $checker -Origin $portalOrigin -Phase Prepare
if ($LASTEXITCODE -ne 0) { throw 'Prepare failed; do not run the downloaded installer.' }
```

성공 출력의 `run=run-...` 값을 `$run`에 넣는다. 실패한 Prepare 폴더는 재사용하지 않고 다시 Prepare한다.

```powershell
$run = 'run-YYYYMMDDTHHMMSSZ-32자리GUID' # 실제 성공 출력으로 교체
$evidenceRoot = Join-Path '.local\windows-published-acceptance' $run
$candidate = [IO.File]::ReadAllText((Join-Path $evidenceRoot 'candidate.json')) | ConvertFrom-Json
$installer = Join-Path $evidenceRoot ('downloads\' + $candidate.installerFile)
```

**증거 폴더:**
- 위치는 `.gitignore`에 포함된 `.local/windows-published-acceptance/<run>/`이다.
- 새 실행 폴더에는 데이터를 쓰기 전에 현재 사용자만 허용하는 보호 ACL을 설정한다.
- 각 단계는 `step-...` 하위 폴더의 `result.json` 또는 `failure.json`에 기록한다.
- 환경·ACL 선행 검사에서 멈추면 고정된 실패 단계와 종료코드만 출력하므로, 이를 수동 결과표에 적는다.

**`candidate.json`:**
- 이번 다운로드의 출처이며, 후보 파일과 CI run 번호를 함께 기록한다.
- 도구는 내장 번들을 실행하지 않으므로, `expectedBundleVersion`에는 `bundleVersionVerification=NOT_RUN`이 함께 기록된다.
- `public-api.json`에 있는 설치 명령 문자열은 실행하지 않는다.

**기록하지 않는 것:**
- context·토큰·쿠키·SID·사용자 이름·프로필 경로·프로젝트 경로의 원문은 저장하지 않는다. 보존 비교는 실행마다 임의 키로 만든 HMAC 지문을 쓴다.
- 공유할 때는 검토한 `candidate.json`, `result.json`, 수동 결과표만 복사한다. 전체 폴더·PowerShell history·transcript·인증 응답은 올리지 않는다.

## GUI 새 설치

새 설치가 가능한 환경에서만 한다.
- **보존할 프로젝트:** 보존할 작은 프로젝트가 있으면 선택하고, 없으면 `-ProjectPath`를 빼서 그 항목을 `NOT_RUN`으로 둔다.
- **검사 사이:** 프로젝트 편집, CLI 로그인·refresh, MCP 작업을 하지 않는다.
- **`MIY_CONFIG_DIR`:** 이 변수를 쓰는 환경이면 GUI와 검사기가 같은 설정 루트를 쓰는지 먼저 확인한다. 이를 맞추려고 전역 환경변수나 기존 설정 위치를 바꾸지 않는다.

```powershell
$project = 'D:\한글 작업\보존할 프로젝트' # 로컬에서만 사용; 결과표에 원문을 적지 않는다
& $shell -NoLogo -NoProfile -NonInteractive -File $checker -Origin $portalOrigin -Phase BeforeInstall -RunId $run -ProjectPath $project
if ($LASTEXITCODE -ne 0) { throw 'BeforeInstall failed.' }
$beforeInstall = 'step-실제성공출력'
```

사용자가 탐색기에서 `$installer`에 해당하는 **검증된 파일을 직접 열고** 다음을 확인한다. 검사기는 GUI를 열거나 버튼을 누르지 않는다.

1. 설치 전 서버 주소 입력란, 연결 확인, 설치, CLI 제거 상태를 관찰한다.
2. 설치 대상 포털의 실제 HTTPS 주소를 입력하고 표시된 버전과 파일 해시를 확인한다.
3. 완료 화면을 확인한다. 같은 버전의 설치 버튼이 비활성화되고 CLI 제거가 활성화되는지 보고, 창을 다시 열어도 같은지 기록한다.

```powershell
& $shell -NoLogo -NoProfile -NonInteractive -File $checker -Origin $portalOrigin -Phase AfterInstall -RunId $run -BaselineStep $beforeInstall -ProjectPath $project
if ($LASTEXITCODE -ne 0) { throw 'AfterInstall failed; preserve the evidence and inspect before retrying.' }
```

새 PowerShell 창에서 `miy --version`이 후보 버전(`miy 0.36.0`)인지, 새 사용자 PATH로 실행되는지 확인하고 종료코드만 기록한다. 원본 PATH는 저장하지 않는다.

## GUI 갱신과 기존 연결·인증·프로젝트 보존

이전 버전이 설치된 환경에서 Prepare부터 별도 run으로 수행한다.
- `AfterUpdate`는 이전 바이너리 해시와 후보 해시가 달라야 통과한다.
- 기존 MIY 창·MCP·CLI 작업은 정상 종료하고, 강제 종료하지 않는다.
- 갱신 전에 사용자가 `miy auth status`를 실행하고 성공 여부·종료코드만 기록한다. 로그인이나 refresh가 필요했다면 그 뒤에 BeforeUpdate를 찍는다.

```powershell
& $shell -NoLogo -NoProfile -NonInteractive -File $checker -Origin $portalOrigin -Phase BeforeUpdate -RunId $run -ProjectPath $project
if ($LASTEXITCODE -ne 0) { throw 'BeforeUpdate failed.' }
$beforeUpdate = 'step-실제성공출력'
# 사용자가 검증된 EXE를 열고 기존 서버 표시를 확인한 뒤 GUI에서 갱신한다.
& $shell -NoLogo -NoProfile -NonInteractive -File $checker -Origin $portalOrigin -Phase AfterUpdate -RunId $run -BaselineStep $beforeUpdate -ProjectPath $project
if ($LASTEXITCODE -ne 0) { throw 'AfterUpdate failed; do not erase the old state or journal.' }
```

갱신 후 확인:
- 새 셸에서 `miy --version`, `miy auth status`를 실행하고 각각 `$LASTEXITCODE`를 확인한다.
- 기존 context가 남았는지, 기존 인증을 재로그인 없이 쓸 수 있는지 따로 기록한다. 파일 보존 성공과 인증 사용성 실패는 합치지 않는다.
- 기존 앱은 `miy app upgrade`로 번들 0.24.0으로 전환할 수 있는지 별도로 확인한다.

파일 잠금, 중단·복구, 변조 거부 같은 파괴적 실패를 실제 사용자 설치에 주입하지 않는다.

## GUI 제거

해당 시험 설치를 제거하기로 한 경우에만 진행한다. 업무용 기존 설치를 자동으로 제거하거나 덮어쓰지 않는다.

```powershell
& $shell -NoLogo -NoProfile -NonInteractive -File $checker -Origin $portalOrigin -Phase BeforeRemove -RunId $run -ProjectPath $project
if ($LASTEXITCODE -ne 0) { throw 'BeforeRemove failed.' }
$beforeRemove = 'step-실제성공출력'
# 사용자가 같은 GUI의 CLI 제거를 직접 누르고 완료를 확인한다.
& $shell -NoLogo -NoProfile -NonInteractive -File $checker -Origin $portalOrigin -Phase AfterRemove -RunId $run -BaselineStep $beforeRemove -ProjectPath $project
if ($LASTEXITCODE -ne 0) { throw 'AfterRemove failed; retain evidence.' }
```

새 셸에서 GUI가 관리하던 PATH 항목이 정리됐는지 확인하되, 원본 PATH는 기록하지 않는다. 검사기는 GUI 기본 경로의 `miy.exe` 부재와 기존 config·credential 파일·선택 프로젝트의 보존을 검사한다.

## 결과

두 셸의 실행은 별도 run으로 기록한다. GUI 조작은 눈으로 본 결과와 도구 결과를 구분하고, 같은 GUI 사건을 두 셸에서 중복 집계하지 않는다.

2027-01-02에 [포털](https://portal.miy.works/cli/install#cli-setup)의 EXE·ZIP·체크섬을 CI 결과와 대조했다. [출처와 검사 범위](#후보와-출처)를 확인한다. 실제 Windows 11 PC에서 실행할 항목은 아래 표에 남긴다.

| 항목 | 현재 상태 | 근거 |
|---|---|---|
| 현재 후보 공개 API·파일·CI 고정 해시 대조 | PASS (2027-01-02, macOS에서 읽기만) | [후보와 출처](#후보와-출처), [0.37.0 게시 기록](releases/miy-works-0.37.0-2027-01-02.json). Windows에서 파일을 실행한 결과가 아님 |
| Windows Server 2022 CI 설치·보존·제거·화면 검사 | PASS (2027-01-02, 27항목) | CI run `53226194233`, PowerShell 5.1.20348.6016. Windows 11 사용자 인수와 별도 |
| 새로 설치한 Windows 11에서 CLI와 GUI 실행 | 0.37.0 ARM64 PASS, x64 NOT_RUN. 0.36.0 ARM64 FAIL (2027-01-02, 패러렐즈) | 0.37.0은 바로 전 설치기(`009f8d9`)로 Visual C++ 런타임 없이 설치되고 새 명령 창에서 실행됨. 0.36.0은 `miy.exe`가 `0xC0000135`로 끝나고 GUI의 설치 버튼이 켜지지 않음. ARM64는 인수 대상이 아니지만 원인은 x64 실행 파일에 있음. [기록](releases/windows-runtime-2027-01-02.md) |
| 높은 화면 배율에서 GUI 글자와 버튼 | 0.37.0 200% PASS, 125%·150% NOT_RUN. 0.36.0 FAIL (2027-01-02) | 0.36.0은 사용자가 보낸 화면에서 제목·버튼·안내가 잘림. 0.37.0은 바로 전 설치기가 같은 PC의 200% 화면에서 잘림이 없었음. 지금 설치기는 CI에서 배율을 흉내 낸 검사만 통과함. [기록](releases/windows-runtime-2027-01-02.md#설치-화면의-글자-잘림) |
| Windows 11 PS5.1 다운로드·출처 검사 | NOT_RUN | run/step, PS·OS build, exit code |
| Windows 11 PS7 다운로드·출처 검사 | NOT_RUN | 별도 run/step |
| 새 GUI 설치·같은 버전 재실행 | NOT_RUN | Before/AfterInstall, 버튼 상태, 새 셸 버전 |
| 사용자 기존 설치 버전에서 현재 후보로 GUI 갱신 | NOT_RUN | Before/AfterUpdate. 검사를 위한 자동 downgrade 없음 |
| 기존 context·인증 사용성·프로젝트 보존 | NOT_RUN | 지문 비교와 사용자 auth 결과, vault 미검사 구분 |
| GUI 제거·PATH 정리·기존 자료 보존 | NOT_RUN | Before/AfterRemove와 사용자 관찰 |
| 원격 앱 DB 보존·단일 IP/사설 CA HTTPS 접속 | NOT_RUN | 해당 환경에서 별도 확인. 이전 HTTP IP 결과를 이월하지 않음 |

실행별 기록은 아래 형식으로 `docs/releases/`의 새 결과 파일에 남기고 위 표에는 현재 후보의 상태만 반영한다. 실패나 미실행 기록을 나중 성공으로 덮어쓰지 않는다.

```text
실행 UTC / 로컬 시간:
절차·검사기 checkout commit (git rev-parse HEAD):
후보 파일 version / source / installer SHA-256:
OS edition/build / CPU / PowerShell / 일반 사용자 여부:
run ID / step ID / 단계 / baseline step:
종료코드 / 결과: PASS | FAIL | NOT_RUN
GUI 사건: 독립 실행 | same GUI event | 실행 안 함
버튼 상태 / 버전 결과 / PATH 확인 (원문 경로 없이):
context 보존 / credential 파일 보존 / vault 사용성 / project 보존:
증거: 검토한 candidate.json/result.json 상대 파일명
실패 코드·재현 단계 또는 NOT_RUN 이유:
```
