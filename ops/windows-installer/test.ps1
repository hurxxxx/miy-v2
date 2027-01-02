# Native Windows validation of the exact packaged executable and embedded bridge.
# All test configuration lives in an isolated private directory, never evidence.
[CmdletBinding()]
param(
    [Parameter(Mandatory = $true)][string]$InstallerPath,
    [Parameter(Mandatory = $true)][string]$ArchivePath,
    [Parameter(Mandatory = $true)][string]$OutputDirectory,
    [Parameter(Mandatory = $true)][ValidatePattern('^\d+\.\d+\.\d+$')][string]$Version,
    [Parameter(Mandatory = $true)][ValidatePattern('^[a-f0-9]{40}$')][string]$CliCommit,
    [Parameter(Mandatory = $true)][ValidatePattern('^[a-f0-9]{64}$')][string]$CliBinarySha256
)
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
if ([Environment]::OSVersion.Platform -ne [PlatformID]::Win32NT -or -not [Environment]::Is64BitProcess) { throw 'Run native installer validation on Windows x64.' }
$installer = (Resolve-Path -LiteralPath $InstallerPath).Path
$archive = (Resolve-Path -LiteralPath $ArchivePath).Path
$evidence = [IO.Path]::GetFullPath($OutputDirectory)
$null = New-Item -ItemType Directory -Path $evidence -Force
$root = Join-Path ([IO.Path]::GetTempPath()) ('MiySetup-test-' + [Guid]::NewGuid().ToString('N'))
$security = New-Object Security.AccessControl.DirectorySecurity
$identity = [Security.Principal.WindowsIdentity]::GetCurrent().User
$security.SetOwner($identity)
$security.SetAccessRuleProtection($true, $false)
$security.AddAccessRule([Security.AccessControl.FileSystemAccessRule]::new($identity, 'FullControl', 'ContainerInherit,ObjectInherit', 'None', 'Allow'))
$null = [IO.Directory]::CreateDirectory($root, $security)
$savedConfig = $env:MIY_CONFIG_DIR
$savedContext = $env:MIY_CONTEXT
$savedPath = [Environment]::GetEnvironmentVariable('Path', 'User')
$cases = New-Object Collections.Generic.List[object]
$uiStates = [ordered]@{}
$serverA = $null
$serverB = $null
$addressFailures = [ordered]@{}
$failed = $false
$sequence = 0

function Assert-True([bool]$Condition, [string]$Message) { if (-not $Condition) { throw $Message } }
function Write-Json([string]$Path, $Value) { [IO.File]::WriteAllText($Path, ($Value | ConvertTo-Json -Depth 16 -Compress), [Text.UTF8Encoding]::new($false)) }
function Hash([string]$Path) { return (Get-FileHash -LiteralPath $Path -Algorithm SHA256).Hash.ToLowerInvariant() }
function Quote([string]$Value) { return '"' + [regex]::Replace([regex]::Replace($Value, '(\\*)"', '$1$1\"'), '(\\+)$', '$1$1') + '"' }
function Run-Setup([string[]]$Arguments) {
    $start = New-Object Diagnostics.ProcessStartInfo
    $start.FileName = $installer
    $start.Arguments = ($Arguments | ForEach-Object { Quote $_ }) -join ' '
    $start.WorkingDirectory = $root
    $start.UseShellExecute = $false
    $process = New-Object Diagnostics.Process
    $process.StartInfo = $start
    try { $null = $process.Start(); $process.WaitForExit(); return $process.ExitCode }
    finally { $process.Dispose() }
}
function Invoke-Bridge($Request, [int]$ExpectedExit = 0) {
    $script:sequence += 1
    $inputPath = Join-Path $root ('request-' + $script:sequence + '.json')
    $resultPath = Join-Path $root ('result-' + $script:sequence + '.json')
    Write-Json $inputPath $Request
    $code = Run-Setup @('--bridge', $inputPath, $resultPath)
    Assert-True ($code -eq $ExpectedExit) ('Unexpected process exit code: expected ' + $ExpectedExit + ', actual ' + $code)
    Assert-True ([IO.File]::Exists($resultPath)) 'The packaged executable did not write its bridge response.'
    $reply = [IO.File]::ReadAllText($resultPath, [Text.UTF8Encoding]::new($false, $true)) | ConvertFrom-Json
    Assert-True ($reply.ok -eq ($code -eq 0)) 'The response and actual process exit code disagree.'
    if ($code -ne 0) { Assert-True ($reply.error.code -eq $code) 'The public failure code does not match the process exit.' }
    return $reply
}
function Read-UiState([string]$Name, $Request) {
    $script:sequence += 1
    $inputPath = Join-Path $root ('ui-request-' + $script:sequence + '.json')
    $resultPath = Join-Path $root ('ui-result-' + $script:sequence + '.json')
    Write-Json $inputPath $Request
    Assert-True ((Run-Setup @('--render-state', $inputPath, $resultPath)) -eq 0) 'Native UI state inspection failed.'
    $reply = [IO.File]::ReadAllText($resultPath, [Text.UTF8Encoding]::new($false, $true)) | ConvertFrom-Json
    Assert-True $reply.ok 'The native UI did not return its control state.'
    Assert-True ($reply.data.buttonCount -eq 3 -and $reply.data.textBoxCount -eq 1 -and $reply.data.checkBoxCount -eq 0) 'The simplified form contains unexpected login, context, folder or PATH controls.'
    # Only public fixture state is published, never request paths/configuration.
    $uiStates[$Name] = $reply.data
    return $reply.data
}
function Installation-Snapshot([string]$Directory) {
    if (-not [IO.Directory]::Exists($Directory)) { return 'absent' }
    $files = @(Get-ChildItem -LiteralPath $Directory -Force -Recurse -File | Sort-Object FullName | ForEach-Object {
        [ordered]@{ name = $_.FullName.Substring($Directory.Length); hash = (Hash $_.FullName); modified = $_.LastWriteTimeUtc.Ticks }
    })
    return ([ordered]@{ acl = (Get-Acl -LiteralPath $Directory).Sddl; files = $files } | ConvertTo-Json -Depth 6 -Compress)
}
function Case([string]$Name, [scriptblock]$Body) {
    try {
        $null = & $Body
        $cases.Add(@{ name = $Name; passed = $true })
        Write-Output ('PASS ' + $Name)
    } catch {
        $cases.Add(@{ name = $Name; passed = $false })
        # No requests, config, auth data, environment or filesystem paths in CI logs.
        throw ('Native installer case failed: ' + $Name + '. ' + $_.Exception.Message)
    }
}

try {
    Add-Type -TypeDefinition @'
using System;
using System.IO;
using System.Net;
using System.Net.Security;
using System.Net.Sockets;
using System.Security.Authentication;
using System.Security.Cryptography.X509Certificates;
using System.Text;
using System.Threading;
public sealed class MiyInstallerFixture : IDisposable {
    readonly TcpListener listener;
    readonly Thread thread;
    readonly X509Certificate2 certificate; // Serves HTTPS when present.
    volatile bool stopped;
    public volatile string Mode = "good";
    public readonly int Port;
    public MiyInstallerFixture(X509Certificate2 certificate) {
        this.certificate = certificate;
        listener = new TcpListener(IPAddress.Loopback, 0); listener.Start();
        Port = ((IPEndPoint)listener.LocalEndpoint).Port;
        thread = new Thread(Serve); thread.IsBackground = true; thread.Start();
    }
    void Serve() {
        while (!stopped) {
            try {
                using (TcpClient client = listener.AcceptTcpClient()) {
                    client.ReceiveTimeout = 2000; client.SendTimeout = 2000;
                    using (Stream stream = Open(client)) {
                        StringBuilder header = new StringBuilder();
                        while (header.Length < 16384) { int b = stream.ReadByte(); if (b < 0) break; header.Append((char)b); if (header.ToString().EndsWith("\r\n\r\n")) break; }
                        string body = "{\"schemaVersion\":1,\"cliContractVersion\":1,\"features\":[\"auth.device.v1\",\"auth.sessions.v1\"]}";
                        string status = "200 OK"; string extra = "";
                        if (Mode == "wrong") body = "{\"schemaVersion\":99}";
                        if (Mode == "page") body = "<!doctype html><title>Company home page</title>";
                        if (Mode == "missing") { status = "404 Not Found"; body = "<!doctype html><title>Not found</title>"; }
                        if (Mode == "otherApi") body = "{\"status\":\"ok\"}";
                        if (Mode == "unavailable") { status = "503 Service Unavailable"; body = ""; }
                        if (Mode == "forbidden") { status = "403 Forbidden"; body = ""; }
                        if (Mode == "redirect") { status = "302 Found"; extra = "Location: https://foreign.invalid/\r\n"; body = ""; }
                        if (Mode == "large") body = new string('x', 140000);
                        byte[] payload = Encoding.UTF8.GetBytes(body);
                        byte[] response = Encoding.ASCII.GetBytes("HTTP/1.1 " + status + "\r\n" + extra + "Content-Type: application/json\r\nContent-Length: " + payload.Length + "\r\nConnection: close\r\n\r\n");
                        stream.Write(response, 0, response.Length); stream.Write(payload, 0, payload.Length);
                    }
                }
            } catch { if (stopped) return; }
        }
    }
    Stream Open(TcpClient client) {
        if (certificate == null) return client.GetStream();
        SslStream secure = new SslStream(client.GetStream(), false);
        secure.AuthenticateAsServer(certificate, false, SslProtocols.Tls12, false);
        return secure;
    }
    public void Dispose() { stopped = true; listener.Stop(); thread.Join(3000); }
}
// Reads the embedded bridge and the text the GUI shows without opening a window.
public sealed class MiyPackagedInstaller {
    const System.Reflection.BindingFlags Hidden = System.Reflection.BindingFlags.Instance | System.Reflection.BindingFlags.Static | System.Reflection.BindingFlags.NonPublic;
    readonly System.Reflection.Assembly assembly;
    public MiyPackagedInstaller(string path) { assembly = System.Reflection.Assembly.Load(File.ReadAllBytes(path)); }
    public void Extract(string resource, string path) {
        using (Stream input = assembly.GetManifestResourceStream(resource))
        using (FileStream output = File.Create(path)) input.CopyTo(output);
    }
    public string ShownError(string envelope) {
        Type type = assembly.GetType("Miy.Setup.Reply", true);
        object reply = Activator.CreateInstance(type, true);
        object parsed = assembly.GetType("Miy.Setup.Json", true).GetMethod("Parse", Hidden).Invoke(null, new object[] { envelope });
        type.GetField("Envelope", Hidden).SetValue(reply, parsed);
        return (string)type.GetProperty("Error", Hidden).GetValue(reply, null);
    }
}
'@
    $packaged = New-Object MiyPackagedInstaller $installer
    $serverA = [MiyInstallerFixture]::new($null)
    $serverB = [MiyInstallerFixture]::new($null)
    $originA = 'http://127.0.0.1:' + $serverA.Port
    $originB = 'http://127.0.0.1:' + $serverB.Port
    $env:MIY_CONFIG_DIR = Join-Path $root 'settings'
    $env:MIY_CONTEXT = 'irrelevant-inherited-context'
    $config = Join-Path $env:MIY_CONFIG_DIR 'config.json'
    # Exercise an actual non-ASCII Windows username/install path, including spaces.
    $korean = [string][char]0xd55c + [string][char]0xae00
    $installDir = Join-Path $root ('company user ' + $korean + '\miy\bin')
    $binary = Join-Path $installDir 'miy.exe'

    Case 'embedded_archive_and_cli_provenance' {
        $destination = Join-Path $evidence 'embedded-provenance.json'
        Assert-True ((Run-Setup @('--verify', $destination)) -eq 0) 'Embedded verification failed.'
        $metadata = [IO.File]::ReadAllText($destination) | ConvertFrom-Json
        Assert-True ($metadata.archiveSha256 -eq (Hash $archive)) 'The packaged archive differs from the verified build input.'
        Assert-True ($metadata.cliCommit -ceq $CliCommit -and $metadata.version -ceq $Version) 'Unexpected CLI source commit/version.'
        Assert-True ($metadata.cliBinarySha256 -ceq $CliBinarySha256) 'Unexpected native binary hash.'
        Assert-True ($metadata.installerCommit -match '^[a-f0-9]{40}$') 'Missing installer source provenance.'
    }
    Case 'cli_that_windows_cannot_load_is_explained' {
        # The installer refuses any other CLI, so run its embedded bridge next to a copy of the
        # real CLI that imports a DLL this PC does not have. Windows then returns 0xC0000135.
        $broken = Join-Path $root 'unloadable'
        Expand-Archive -LiteralPath $archive -DestinationPath $broken
        $brokenBinary = Join-Path $broken 'miy.exe'
        $latin1 = [Text.Encoding]::GetEncoding(28591)
        $image = $latin1.GetString([IO.File]::ReadAllBytes($brokenBinary))
        Assert-True ($image.Contains('rstrtmgr.dll')) 'The CLI no longer imports the DLL that this case replaces.'
        [IO.File]::WriteAllBytes($brokenBinary, $latin1.GetBytes($image.Replace('rstrtmgr.dll', 'miyabsnt.dll')))
        Copy-Item -LiteralPath $archive -Destination (Join-Path $broken 'cli.zip')
        Write-Json (Join-Path $broken 'installer.json') @{ cliBinarySha256 = (Hash $brokenBinary); archiveSha256 = (Hash $archive) }
        Write-Json (Join-Path $broken 'request.json') @{ action = 'inspect' }
        $packaged.Extract('Miy.Bridge.ps1', (Join-Path $broken 'bridge.ps1'))
        $output = (& powershell.exe -NoLogo -NoProfile -NonInteractive -ExecutionPolicy Bypass -File (Join-Path $broken 'bridge.ps1') -RequestPath (Join-Path $broken 'request.json')) -join ''
        Assert-True ($LASTEXITCODE -eq 7) 'An unloadable CLI did not fail the inspection.'
        $reply = $output | ConvertFrom-Json
        Assert-True (-not $reply.ok -and $reply.error.message.Contains('(0xC0000135)')) 'The bridge did not report the Windows status.'
        $shown = $packaged.ShownError($output)
        Assert-True ($shown.Contains('0xC0000135') -and $shown -match '[\uAC00-\uD7A3]') 'The GUI does not explain the failure in Korean with its status.'
        $shown = $packaged.ShownError('{"ok":false,"error":{"code":42,"message":"An unexpected English message"}}')
        Assert-True ($shown.Contains('42') -and -not $shown.Contains('English') -and $shown -match '[\uAC00-\uD7A3]') 'The GUI shows an unknown failure without Korean guidance or its code.'
    }
    Case 'address_failures_are_told_apart' {
        # A certificate that no PC trusts, kept in memory and never added to a certificate store.
        $key = [Security.Cryptography.RSA]::Create(2048)
        $request = [Security.Cryptography.X509Certificates.CertificateRequest]::new('CN=127.0.0.1', $key,
            [Security.Cryptography.HashAlgorithmName]::SHA256, [Security.Cryptography.RSASignaturePadding]::Pkcs1)
        $selfSigned = $request.CreateSelfSigned([DateTimeOffset]::UtcNow.AddDays(-1), [DateTimeOffset]::UtcNow.AddDays(1))
        $certificate = [Security.Cryptography.X509Certificates.X509Certificate2]::new($selfSigned.Export('Pfx'))
        $secure = [MiyInstallerFixture]::new($certificate)
        $closed = [MiyInstallerFixture]::new($null)
        $closed.Dispose()
        $originSecure = 'https://127.0.0.1:' + $secure.Port
        $notMiy = 'The address answered, but it is not a MIY server.'
        $noConnection = 'Cannot connect to the server.'
        try {
            foreach ($check in @(
                @('not-miy', 'missing', $originA, $notMiy), @('home-page', 'page', $originA, $notMiy),
                @('other-api', 'otherApi', $originA, $notMiy), @('large-page', 'large', $originA, $notMiy),
                @('incompatible', 'wrong', $originA, 'This address does not expose a compatible MIY server'),
                @('redirect', 'redirect', $originA, 'The server did not return its capabilities directly.'),
                @('unavailable', 'unavailable', $originA, 'The server answered with an error (HTTP 503).'),
                @('forbidden', 'forbidden', $originA, 'The server answered with an error (HTTP 403).'),
                @('certificate', 'good', $originSecure, 'This PC does not trust the server certificate.'),
                @('no-connection', 'good', ('http://127.0.0.1:' + $closed.Port), $noConnection),
                @('unknown-name', 'good', 'https://miy-installer-test.invalid', $noConnection),
                @('https-to-http', 'good', ('https://127.0.0.1:' + $serverA.Port), $noConnection))) {
                $serverA.Mode = $check[1]
                $reply = Invoke-Bridge @{ action = 'probe'; server = $check[2] } 4
                Assert-True ($reply.error.message.StartsWith($check[3])) ('The ' + $check[0] + ' address was reported as: ' + $reply.error.message)
                $addressFailures[$check[0]] = $packaged.ShownError(($reply | ConvertTo-Json -Depth 4 -Compress))
                Assert-True ($addressFailures[$check[0]] -match '[\uAC00-\uD7A3]') ('The ' + $check[0] + ' address is not explained in Korean.')
            }
        } finally { $serverA.Mode = 'good'; $secure.Dispose(); $certificate.Dispose(); $selfSigned.Dispose(); $key.Dispose() }
        $shown = @('not-miy', 'incompatible', 'redirect', 'unavailable', 'certificate', 'no-connection' | ForEach-Object { $addressFailures[$_] })
        Assert-True (@($shown | Select-Object -Unique).Count -eq $shown.Count) 'Different address failures show the same guidance.'
        Assert-True ($addressFailures['unavailable'].Contains('HTTP 503')) 'The GUI hides the status that the server returned.'
        Assert-True (-not [IO.Directory]::Exists($installDir) -and -not [IO.File]::Exists($config)) 'A failed address check changed files.'
    }
    Case 'native_winforms_initial_state_is_simple_and_read_only' {
        $destination = Join-Path $evidence 'initial-form.png'
        $state = Read-UiState 'fresh' @{ installDir = $installDir; screenshot = $destination }
        Assert-True ($state.server -eq '' -and -not $state.installEnabled -and -not $state.removeEnabled -and -not $state.present -and -not $state.current) 'Fresh UI enables installation/removal or invents a server/installation.'
        Assert-True ($state.configurationReady -and $state.installationReady) 'Fresh configuration/installation inspection failed.'
        Assert-True ((Get-Item -LiteralPath $destination).Length -gt 5000) 'The rendered installer image is empty.'
        Assert-True (-not [IO.Directory]::Exists($installDir) -and -not [IO.File]::Exists($config)) 'Opening the installer created installation/configuration files.'
    }
    Case 'text_is_never_cut_off_at_any_display_scale' {
        # The window can show an operation, an installation and a settings failure together.
        $failure = @('This PC does not trust the server certificate.', 'The installed binary differs from its ownership record.', 'Windows could not run the bundled CLI (0xC0000135).' |
            ForEach-Object { $packaged.ShownError((@{ ok = $false; error = @{ code = 7; message = $_ } } | ConvertTo-Json -Compress)) }) -join "`r`n`r`n"
        # 1920x1080 and a small laptop screen at each scale, less the taskbar and the part of the
        # enlarged title bar that this 100% desktop does not draw.
        $screens = @(@(100, 'full', 1920, 1040), @(125, 'full', 1920, 1020), @(150, 'full', 1920, 1000), @(200, 'full', 1920, 961),
            @(100, 'small', 1024, 728), @(125, 'small', 1280, 660), @(150, 'small', 1366, 688), @(200, 'small', 1366, 649))
        Add-Type -AssemblyName System.Windows.Forms
        $bounds = [Windows.Forms.Screen]::PrimaryScreen.Bounds
        $resize = $bounds.Width -lt 1920 -or $bounds.Height -lt 1080
        $problems = New-Object Collections.Generic.List[string]
        try {
            # Windows does not let a window grow beyond the real screen, so CI needs a large one.
            if ($resize) { $null = Set-DisplayResolution -Width 1920 -Height 1080 -Force }
            foreach ($screen in $screens) {
                foreach ($view in @('fresh', 'failed', 'busy', 'not-miy', 'certificate', 'no-connection')) {
                    $name = 'scale-{0}-{1}-{2}' -f $screen[0], $screen[1], $view
                    $request = @{ installDir = $installDir; scale = $screen[0]; areaWidth = $screen[2]; areaHeight = $screen[3]; screenshot = (Join-Path $evidence ($name + '.png')) }
                    if ($view -eq 'failed') { $request.failure = $failure }
                    if ($view -eq 'busy') { $request.busy = $true }
                    if ($addressFailures.Contains($view)) { $request.failure = $addressFailures[$view] }
                    foreach ($problem in (Read-UiState $name $request).layoutProblems) { $problems.Add($name + ': ' + $problem) }
                }
            }
        } finally { if ($resize) { $null = Set-DisplayResolution -Width $bounds.Width -Height $bounds.Height -Force } }
        foreach ($problem in $problems) { Write-Warning $problem }
        Assert-True ($problems.Count -eq 0) ([string]$problems.Count + ' layout problems; see the warnings above.')
    }
    Case 'fresh_inspection_does_not_create_settings' {
        $reply = Invoke-Bridge @{ action = 'inspect' }
        Assert-True (-not $reply.data.exists -and $null -eq $reply.data.activeOrigin) 'Fresh installation unexpectedly has a server.'
        Assert-True (-not [IO.File]::Exists($config)) 'Inspection created configuration.'
        $reply = Invoke-Bridge @{ action = 'installation'; installDir = $installDir }
        Assert-True (-not $reply.data.present -and -not $reply.data.current -and -not $reply.data.recoveryRequired) 'Fresh installation state is incorrect.'
        Assert-True (-not [IO.Directory]::Exists($installDir)) 'Installation inspection created its target directory.'
    }
    Case 'missing_server_refuses_install_without_mutation' {
        $null = Invoke-Bridge @{ action = 'install'; installDir = $installDir } 2
        Assert-True (-not [IO.File]::Exists($binary) -and -not [IO.File]::Exists($config)) 'Missing-server install changed files.'
    }
    Case 'invalid_and_credential_bearing_origins_are_rejected' {
        foreach ($bad in @('example.invalid', 'file:///C:/miy', 'http://user:secret@127.0.0.1', ($originA + '/path'), ($originA + '?token=value'))) {
            $null = Invoke-Bridge @{ action = 'probe'; server = $bad } 2
        }
    }
    Case 'failed_probe_does_not_install_or_register' {
        $serverA.Mode = 'wrong'
        try { $null = Invoke-Bridge @{ action = 'install'; server = $originA; installDir = $installDir } 4 }
        finally { $serverA.Mode = 'good' }
        Assert-True (-not [IO.File]::Exists($binary) -and -not [IO.File]::Exists($config)) 'Failed probe changed installation or settings.'
        $state = Read-UiState 'failedInstall' @{ installDir = $installDir; serverOverride = $originA }
        Assert-True ($state.installEnabled -and -not $state.removeEnabled -and -not $state.present) 'A failed install enables removal or prevents retry.'
        Assert-True (-not [IO.Directory]::Exists($installDir) -and -not [IO.File]::Exists($config)) 'Inspecting a failed install created installation/configuration files.'
    }
    Case 'redirects_and_oversized_capabilities_are_rejected' {
        try {
            foreach ($mode in @('redirect', 'large')) { $serverA.Mode = $mode; $null = Invoke-Bridge @{ action = 'probe'; server = $originA } 4 }
        } finally { $serverA.Mode = 'good' }
    }
    Case 'explicit_http_ip_and_port_are_supported' {
        $reply = Invoke-Bridge @{ action = 'probe'; server = $originA }
        Assert-True ($reply.data.compatible -and $reply.data.origin -eq $originA -and $reply.data.transport -eq 'http') 'Explicit HTTP IP server was rejected or changed.'
    }
    Case 'fresh_native_install_unicode_path_and_explicit_server' {
        $reply = Invoke-Bridge @{ action = 'install'; server = $originA; installDir = $installDir; addToPath = $true; autoSelectContext = $true; expectedConfigHash = '' }
        Assert-True ($reply.data.directory -ceq $installDir) 'Unicode installation path was corrupted in the bridge response.'
        Assert-True ($reply.data.context -eq 'default' -and $reply.data.origin -eq $originA) 'The explicit server was not selected.'
        Assert-True ((Hash $binary) -ceq $CliBinarySha256) 'Installed binary hash differs.'
        $installedVersion = & $binary --version
        Assert-True ($LASTEXITCODE -eq 0 -and $installedVersion -ceq ('miy ' + $Version)) 'Installed native CLI did not execute.'
        $userPath = [Environment]::GetEnvironmentVariable('Path', 'User')
        Assert-True (($userPath -split ';') -contains $installDir) 'User PATH was not updated.'
    }
    $original = [IO.File]::ReadAllBytes($config)
    $originalHash = Hash $config
    $originalConfig = [IO.File]::ReadAllText($config) | ConvertFrom-Json
    $sentinel = Join-Path $env:MIY_CONFIG_DIR 'credential-preservation.sentinel'
    [IO.File]::WriteAllText($sentinel, 'Test-only credential sentinel; not a real credential.')
    $sentinelHash = Hash $sentinel
    Case 'installed_ui_disables_install_across_reopen_and_server_edit' {
        $before = Installation-Snapshot $installDir
        $reply = Invoke-Bridge @{ action = 'installation'; installDir = $installDir }
        Assert-True ($reply.data.present -and $reply.data.current -and -not $reply.data.recoveryRequired) 'Installed CLI is not recognized as current.'
        $state = Read-UiState 'installed' @{ installDir = $installDir; screenshot = (Join-Path $evidence 'completed-form.png') }
        Assert-True (-not $state.installEnabled -and $state.removeEnabled -and $state.current -and $state.server -eq $originA) 'Reopened installer does not reflect installed state.'
        $state = Read-UiState 'installedServerEdited' @{ installDir = $installDir; serverOverride = $originB }
        Assert-True (-not $state.installEnabled -and $state.removeEnabled) 'Editing the server enabled reinstall of the current CLI.'
        $state = Read-UiState 'busy' @{ installDir = $installDir; busy = $true }
        Assert-True ($state.busy -and -not $state.installEnabled -and -not $state.removeEnabled -and -not $state.serverEnabled -and -not $state.probeEnabled) 'Busy UI still allows a conflicting user action.'
        Assert-True ((Installation-Snapshot $installDir) -ceq $before) 'Inspection changed installation files, timestamps or ACLs.'
        Assert-True ((Hash $config) -eq $originalHash -and (Hash $sentinel) -eq $sentinelHash) 'Opening the form changed settings or credentials.'
        Assert-True ((Get-Item -LiteralPath (Join-Path $evidence 'completed-form.png')).Length -gt 5000) 'The completed installer screenshot is empty.'
    }
    Case 'different_owned_binary_allows_update' {
        $markerPath = Join-Path $installDir '.miy-install.json'
        $binaryBytes = [IO.File]::ReadAllBytes($binary)
        $markerBytes = [IO.File]::ReadAllBytes($markerPath)
        try {
            [IO.File]::WriteAllBytes($binary, [byte[]]($binaryBytes + [byte]0))
            $marker = [IO.File]::ReadAllText($markerPath) | ConvertFrom-Json
            $marker.binarySha256 = Hash $binary
            Write-Json $markerPath $marker
            $before = Installation-Snapshot $installDir
            $state = Read-UiState 'updateAvailable' @{ installDir = $installDir }
            Assert-True ($state.present -and -not $state.current -and $state.installEnabled -and $state.removeEnabled) 'An owned different binary cannot be updated or removed.'
            Assert-True ((Installation-Snapshot $installDir) -ceq $before) 'Update inspection mutated the existing installation.'
        } finally {
            [IO.File]::WriteAllBytes($binary, $binaryBytes)
            [IO.File]::WriteAllBytes($markerPath, $markerBytes)
        }
    }
    Case 'pending_recovery_is_detected_without_mutation' {
        $journalPath = Join-Path $installDir '.miy-install-journal.json'
        # Detection must leave even an unreadable journal for the transaction engine.
        [IO.File]::WriteAllText($journalPath, '{ interrupted fixture')
        try {
            $before = Installation-Snapshot $installDir
            $reply = Invoke-Bridge @{ action = 'installation'; installDir = $installDir }
            Assert-True ($reply.data.present -and -not $reply.data.current -and $reply.data.recoveryRequired) 'Pending transaction was reported as a completed installation.'
            $state = Read-UiState 'recoveryRequired' @{ installDir = $installDir }
            Assert-True ($state.recoveryRequired -and -not $state.current -and $state.installEnabled) 'Pending recovery cannot be retried through the UI.'
            Assert-True ((Installation-Snapshot $installDir) -ceq $before) 'Inspection repaired or changed a pending transaction.'
        } finally { [IO.File]::Delete($journalPath) }
    }
    Case 'rerun_preserves_existing_config_and_credentials_exactly' {
        $null = Invoke-Bridge @{ action = 'install'; server = $originA; installDir = $installDir; addToPath = $true; autoSelectContext = $true; expectedConfigHash = $originalHash }
        Assert-True ((Hash $config) -eq $originalHash -and (Hash $sentinel) -eq $sentinelHash) 'Existing config or credential sentinel changed.'
        Assert-True (@(([Environment]::GetEnvironmentVariable('Path', 'User') -split ';') | Where-Object { $_ -eq $installDir }).Count -eq 1) 'Rerunning the installer duplicated PATH.'
    }
    Case 'different_server_requires_explicit_context_consent' {
        $null = Invoke-Bridge @{ action = 'install'; server = $originB; installDir = $installDir } 2
        Assert-True ((Hash $config) -eq $originalHash -and (Hash $sentinel) -eq $sentinelHash) 'A different server silently overwrote settings.'
    }
    Case 'existing_context_cannot_be_rebound' {
        $null = Invoke-Bridge @{ action = 'install'; server = $originB; installDir = $installDir; selectContext = $true; contextName = 'default' } 2
        Assert-True ((Hash $config) -eq $originalHash) 'Existing context was rebound.'
    }
    Case 'explicit_context_add_and_select_preserves_other_bindings' {
        $reply = Invoke-Bridge @{ action = 'install'; server = $originB; installDir = $installDir; selectContext = $true; contextName = 'company-b' }
        $current = [IO.File]::ReadAllText($config) | ConvertFrom-Json
        Assert-True ($reply.data.context -eq 'company-b' -and $current.active -eq 'company-b' -and $current.contexts.default.origin -eq $originA) 'Explicit selection lost the original server.'
        Assert-True ($current.clientId -eq $originalConfig.clientId -and (Hash $sentinel) -eq $sentinelHash) 'Existing client identity or credential sentinel changed.'
        $reply = Invoke-Bridge @{ action = 'install'; server = $originA; installDir = $installDir; selectContext = $true; contextName = 'default' }
        Assert-True ($reply.data.context -eq 'default') 'An existing matching context could not be selected.'
    }
    Case 'automatic_context_selection_reuses_matching_binding' {
        $reply = Invoke-Bridge @{ action = 'install'; server = $originB; installDir = $installDir; autoSelectContext = $true; expectedConfigHash = (Hash $config) }
        $current = [IO.File]::ReadAllText($config) | ConvertFrom-Json
        Assert-True ($reply.data.context -eq 'company-b' -and $current.active -eq 'company-b') 'Automatic selection did not reuse an existing server binding.'
        Assert-True (@($current.contexts.PSObject.Properties).Count -eq 2 -and $current.contexts.default.origin -eq $originA) 'Automatic selection duplicated or changed existing contexts.'
        Assert-True ($current.clientId -eq $originalConfig.clientId -and (Hash $sentinel) -eq $sentinelHash) 'Automatic selection changed identity or credentials.'
        $null = Invoke-Bridge @{ action = 'install'; server = $originA; installDir = $installDir; autoSelectContext = $true }
    }
    Case 'automatic_context_names_avoid_collisions_and_preserve_bindings' {
        $current = [IO.File]::ReadAllText($config) | ConvertFrom-Json
        $current.contexts = [pscustomobject]@{
            default = $current.contexts.default
            work = [pscustomobject]@{ origin = 'https://preserved-one.invalid'; caFile = $null; userId = 'fixture-one' }
            'work-2' = [pscustomobject]@{ origin = 'https://preserved-two.invalid'; caFile = $null; userId = 'fixture-two' }
        }
        Write-Json $config $current
        $reply = Invoke-Bridge @{ action = 'install'; server = $originB; installDir = $installDir; autoSelectContext = $true; expectedConfigHash = (Hash $config) }
        $current = [IO.File]::ReadAllText($config) | ConvertFrom-Json
        Assert-True ($reply.data.context -eq 'work-3' -and $current.active -eq 'work-3' -and $current.contexts.'work-3'.origin -eq $originB) 'Automatic selection did not allocate the next unused context name.'
        Assert-True ($current.contexts.work.origin -eq 'https://preserved-one.invalid' -and $current.contexts.work.userId -eq 'fixture-one' -and $current.contexts.'work-2'.origin -eq 'https://preserved-two.invalid' -and $current.contexts.'work-2'.userId -eq 'fixture-two') 'Automatic naming overwrote an existing server or authentication binding.'
        Assert-True ($current.contexts.default.origin -eq $originA -and $current.clientId -eq $originalConfig.clientId -and (Hash $sentinel) -eq $sentinelHash) 'Automatic naming changed original context, identity or credentials.'
        $null = Invoke-Bridge @{ action = 'install'; server = $originA; installDir = $installDir; autoSelectContext = $true }
    }
    Case 'changed_config_snapshot_is_rejected_before_install' {
        $before = Hash $config
        $null = Invoke-Bridge @{ action = 'install'; server = $originA; installDir = $installDir; expectedConfigHash = ('0' * 64) } 6
        Assert-True ((Hash $config) -eq $before) 'Stale GUI settings changed configuration.'
    }
    Case 'installer_has_no_browser_login_action' {
        $before = Hash $config
        $null = Invoke-Bridge @{ action = 'login'; server = $originA; installDir = $installDir; contextName = 'default' } 2
        Assert-True ((Hash $config) -eq $before -and (Hash $sentinel) -eq $sentinelHash) 'Removed login action changed settings or credentials.'
    }
    Case 'existing_empty_configuration_supports_automatic_context' {
        $emptyRoot = Join-Path $root 'empty-settings'
        $saved = $env:MIY_CONFIG_DIR
        try {
            $env:MIY_CONFIG_DIR = $emptyRoot
            $null = Invoke-Bridge @{ action = 'install'; server = $originA; installDir = $installDir }
            $emptyPath = Join-Path $emptyRoot 'config.json'
            $empty = [IO.File]::ReadAllText($emptyPath) | ConvertFrom-Json
            $empty.active = $null; $empty.contexts = [pscustomobject]@{}
            Write-Json $emptyPath $empty
            $emptyHash = Hash $emptyPath
            $null = Invoke-Bridge @{ action = 'install'; server = $originB; installDir = $installDir } 2
            Assert-True ((Hash $emptyPath) -eq $emptyHash) 'Empty existing configuration was overwritten.'
            $reply = Invoke-Bridge @{ action = 'install'; server = $originB; installDir = $installDir; autoSelectContext = $true; expectedConfigHash = $emptyHash }
            $updated = [IO.File]::ReadAllText($emptyPath) | ConvertFrom-Json
            Assert-True ($reply.data.context -eq 'work' -and $updated.active -eq 'work' -and $updated.clientId -eq $empty.clientId) 'Empty configuration could not be populated automatically without changing client identity.'
        } finally { $env:MIY_CONFIG_DIR = $saved }
    }
    Case 'relative_config_override_survives_temporary_package_cleanup' {
        $saved = $env:MIY_CONFIG_DIR
        try {
            $env:MIY_CONFIG_DIR = 'relative-settings'
            $null = Invoke-Bridge @{ action = 'install'; server = $originA; installDir = $installDir }
            $relativePath = Join-Path $root 'relative-settings\config.json'
            Assert-True ([IO.File]::Exists($relativePath)) 'Relative config was created inside disposable package extraction.'
            $reply = Invoke-Bridge @{ action = 'inspect' }
            Assert-True ($reply.data.activeOrigin -eq $originA) 'Relative config did not survive installer exit.'
        } finally { $env:MIY_CONFIG_DIR = $saved }
    }
    Case 'uninstall_preserves_even_broken_config_and_unmanaged_files' {
        [IO.File]::WriteAllText($config, '{ intentionally broken configuration')
        $brokenHash = Hash $config
        $unmanaged = Join-Path $installDir 'keep-user-file.txt'
        [IO.File]::WriteAllText($unmanaged, 'This is not owned by the installer.')
        $state = Read-UiState 'brokenConfiguration' @{ installDir = $installDir }
        Assert-True (-not $state.configurationReady -and $state.installationReady -and $state.removeEnabled -and -not $state.installEnabled) 'Invalid configuration prevents removal or enables installation.'
        Assert-True ($state.error -match '[\uAC00-\uD7A3]' -and $state.error -match '\([a-z0-9_]+, exit \d+\)') 'The GUI does not explain broken settings in Korean with the CLI error code.'
        $reply = Invoke-Bridge @{ action = 'uninstall'; installDir = $installDir; removeFromPath = $true }
        Assert-True ($reply.data.removed -and -not [IO.File]::Exists($binary)) 'Owned CLI was not removed.'
        Assert-True ((Hash $config) -eq $brokenHash -and (Hash $sentinel) -eq $sentinelHash -and [IO.File]::Exists($unmanaged)) 'Uninstall changed config, credentials or unmanaged files.'
        Assert-True (-not (([Environment]::GetEnvironmentVariable('Path', 'User') -split ';') -contains $installDir)) 'Uninstall left its user PATH entry.'
        [IO.File]::WriteAllBytes($config, $original)
    }
    Case 'removed_ui_disables_remove_and_allows_install_again' {
        $before = Installation-Snapshot $installDir
        $reply = Invoke-Bridge @{ action = 'installation'; installDir = $installDir }
        Assert-True (-not $reply.data.present -and -not $reply.data.current -and -not $reply.data.recoveryRequired) 'Removed CLI still reports installed.'
        $state = Read-UiState 'removed' @{ installDir = $installDir }
        Assert-True (-not $state.removeEnabled -and $state.installEnabled -and -not $state.present -and $state.server -eq $originA) 'Removed UI does not allow reinstallation with the preserved server.'
        Assert-True ((Installation-Snapshot $installDir) -ceq $before -and (Hash $config) -eq $originalHash) 'Opening the removed UI changed installation remnants or preserved settings.'
    }
} catch {
    $failed = $true
    Write-Warning ('Native Windows installer validation failed in case ' + $(if ($cases.Count -gt 0) { $cases[$cases.Count - 1].name } else { 'fixture_setup' }) + '. ' + $_.Exception.Message)
} finally {
    if ($null -ne $serverA) { $serverA.Dispose() }
    if ($null -ne $serverB) { $serverB.Dispose() }
    $env:MIY_CONFIG_DIR = $savedConfig
    $env:MIY_CONTEXT = $savedContext
    [Environment]::SetEnvironmentVariable('Path', $savedPath, 'User')
    try { Remove-Item -LiteralPath $root -Recurse -Force }
    catch { $failed = $true; $cases.Add(@{ name = 'isolated_fixture_cleanup'; passed = $false }) }
    Write-Json (Join-Path $evidence 'summary.json') ([ordered]@{ schemaVersion = 1; passed = (-not $failed); powershellVersion = $PSVersionTable.PSVersion.ToString(); cases = @($cases.ToArray()) })
    Write-Json (Join-Path $evidence 'ui-state.json') ([ordered]@{ schemaVersion = 1; passed = (-not $failed); states = $uiStates })
}
if ($failed) { throw 'Native installer validation failed; inspect the sanitized summary.json and initial-form.png artifacts.' }
Write-Output ('Native Windows installer validation passed: ' + $cases.Count + ' cases.')
