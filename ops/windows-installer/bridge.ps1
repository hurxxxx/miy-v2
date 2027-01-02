# Private implementation resource embedded in MiySetup. The archive's verified
# installation engine remains responsible for ownership, transactions and PATH.
[CmdletBinding()]
param([Parameter(Mandatory = $true)][string]$RequestPath)
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
[Console]::OutputEncoding = [Text.UTF8Encoding]::new($false)
$OutputEncoding = [Console]::OutputEncoding
. (Join-Path $PSScriptRoot 'windows-cli-common.ps1')

function Get-Option($Object, [string]$Name, $Default = $null) {
    if ($null -eq $Object) { return $Default }
    $property = $Object.PSObject.Properties[$Name]
    if ($null -eq $property) { return $Default }
    return $property.Value
}

function Quote-Native([string]$Value) {
    # CommandLineToArgvW quoting, including a final backslash before the quote.
    return '"' + [regex]::Replace([regex]::Replace($Value, '(\\*)"', '$1$1\"'), '(\\+)$', '$1$1') + '"'
}

function Stop-ClientStart([int]$Status) {
    Stop-MiyInstall ('Windows could not run the bundled CLI (0x' + $Status.ToString('X8') + '). Existing settings were not reset. Download the installer again, and give this code to your administrator if it still fails.')
}

function Invoke-Client([string]$Binary, [string[]]$Arguments) {
    $start = New-Object Diagnostics.ProcessStartInfo
    $start.FileName = $Binary
    $start.Arguments = (@('--output', 'json', '--no-input') + $Arguments | ForEach-Object { Quote-Native $_ }) -join ' '
    $start.WorkingDirectory = $PSScriptRoot
    $start.UseShellExecute = $false
    $start.CreateNoWindow = $true
    $start.RedirectStandardOutput = $true
    $start.RedirectStandardError = $true
    $start.StandardOutputEncoding = [Text.UTF8Encoding]::new($false)
    $start.StandardErrorEncoding = [Text.UTF8Encoding]::new($false)
    $start.EnvironmentVariables.Remove('MIY_CONTEXT')
    $process = New-Object Diagnostics.Process
    $process.StartInfo = $start
    try {
        try { $null = $process.Start() }
        catch {
            $cause = $_.Exception.GetBaseException()
            if ($cause -isnot [ComponentModel.Win32Exception]) { throw }
            Stop-ClientStart $cause.NativeErrorCode
        }
        $stdout = $process.StandardOutput.ReadToEndAsync()
        $stderr = $process.StandardError.ReadToEndAsync()
        # These are local config operations, never the installer transaction.
        if (-not $process.WaitForExit(30000)) {
            $process.Kill()
            Stop-MiyInstall 'The CLI configuration operation timed out. Close other CLI processes and retry.' 6
        }
        $body = $stdout.GetAwaiter().GetResult()
        $null = $stderr.GetAwaiter().GetResult()
        $code = $process.ExitCode
        # The CLI never exits with a negative code. Windows reports its own failures this way,
        # such as 0xC0000135 for a missing DLL, and the CLI has printed nothing to parse.
        if ($code -lt 0) { Stop-ClientStart $code }
        if ($body.Length -gt 1048576) { Stop-MiyInstall 'The CLI returned an oversized configuration response.' }
        try { $reply = $body | ConvertFrom-Json -ErrorAction Stop }
        catch { Stop-MiyInstall 'The CLI configuration response could not be read.' }
        if ((Get-Option $reply 'schemaVersion') -ne 1 -or (Get-Option $reply 'ok') -ne ($code -eq 0)) {
            Stop-MiyInstall 'The CLI configuration response could not be verified.'
        }
        if ($code -ne 0) {
            $errorCode = Get-Option (Get-Option $reply 'error') 'code' 'unknown'
            if ($errorCode -notmatch '^[a-z0-9_]+$') { $errorCode = 'unknown' }
            Stop-MiyInstall ('CLI configuration failed (' + $errorCode + ', exit ' + $code + '). Existing settings were not reset.') $code
        }
        return $reply.data
    } finally { $process.Dispose() }
}

function Get-ConfigPath {
    if (-not [string]::IsNullOrEmpty($env:MIY_CONFIG_DIR)) { return Join-Path $env:MIY_CONFIG_DIR 'config.json' }
    return Join-Path ([Environment]::GetFolderPath('ApplicationData')) 'miy\config.json'
}

function Get-Settings([string]$Binary) {
    $configPath = Get-ConfigPath
    $null = Assert-MiyPath $configPath
    $contexts = @{}
    $cursor = $null
    $active = $null
    do {
        $arguments = @('--limit', '200', 'context', 'list')
        if ($null -ne $cursor) { $arguments += @('--cursor', $cursor) }
        $page = Invoke-Client $Binary $arguments
        $active = $page.active
        foreach ($property in $page.contexts.PSObject.Properties) {
            # Only public context bindings leave this bridge. Never read the vault.
            $contexts[$property.Name] = @{ origin = $property.Value.origin }
        }
        if ($contexts.Count -gt 10000) { Stop-MiyInstall 'Too many server contexts to display. Use miy context list to manage them.' }
        $cursor = $page.nextCursor
    } while ($null -ne $cursor)
    $origin = $null
    if ($null -ne $active -and $contexts.ContainsKey($active)) { $origin = $contexts[$active].origin }
    return @{ exists = [IO.File]::Exists($configPath); configHash = (Get-MiyHash $configPath);
        active = $active; activeOrigin = $origin; contexts = $contexts }
}

function Get-Installation([string]$Directory, $Metadata) {
    $root = (Assert-MiyPath $Directory).TrimEnd('\')
    if ($root -eq [IO.Path]::GetPathRoot($root).TrimEnd('\')) { Stop-MiyInstall 'Use the dedicated per-user MIY installation directory.' 6 }
    if (-not [IO.Directory]::Exists($root)) {
        return @{ present = $false; current = $false; recoveryRequired = $false }
    }
    $ownership = Join-Path $root '.miy-install-root.json'
    if (-not [IO.File]::Exists($ownership)) {
        if (@(Get-ChildItem -LiteralPath $root -Force).Count -eq 0) {
            return @{ present = $false; current = $false; recoveryRequired = $false }
        }
        Stop-MiyInstall 'The MIY install directory contains unmanaged files. Preserve them before installing.' 6
    }
    $identity = [Security.Principal.WindowsIdentity]::GetCurrent().User
    $owner = Read-MiyJson $ownership
    if ($owner.schemaVersion -ne 1 -or $owner.application -ne 'miy-cli' -or $owner.ownerSid -ne $identity.Value -or
        -not $root.Equals([string]$owner.directory, [StringComparison]::OrdinalIgnoreCase)) {
        Stop-MiyInstall 'Installation ownership does not match this user and directory.' 6
    }
    $acl = Get-Acl -LiteralPath $root
    if ($acl.GetOwner([Security.Principal.SecurityIdentifier]).Value -ne $identity.Value) { Stop-MiyInstall 'The install directory is owned by another user.' 6 }
    $writeRights = [Security.AccessControl.FileSystemRights]'Write, Delete, ChangePermissions, TakeOwnership'
    foreach ($rule in $acl.Access) {
        if ($rule.AccessControlType -eq [Security.AccessControl.AccessControlType]::Allow -and
            ($rule.FileSystemRights -band $writeRights) -ne 0 -and
            $rule.IdentityReference.Translate([Security.Principal.SecurityIdentifier]).Value -ne $identity.Value) {
            Stop-MiyInstall 'The install directory permits another identity to modify its files.' 6
        }
    }
    # Inspection does not create a lock, change ACLs, repair a journal or create
    # a directory. Only an explicit install/remove operation may mutate files.
    $recovery = [IO.File]::Exists((Assert-MiyPath (Join-Path $root '.miy-install-journal.json')))
    $binary = Join-Path $root 'miy.exe'
    if (-not $recovery) { Assert-MiyOwnedBinary $root }
    $present = [IO.File]::Exists($binary)
    return @{ present = $present; current = ($present -and -not $recovery -and (Get-MiyHash $binary) -eq $Metadata.cliBinarySha256);
        recoveryRequired = $recovery }
}

function Get-Origin([string]$Value) {
    if ([string]::IsNullOrWhiteSpace($Value)) { Stop-MiyInstall 'Enter your company server URL. No default server is selected.' 2 }
    $value = $Value.Trim()
    $uri = $null
    if (-not [Uri]::TryCreate($value, [UriKind]::Absolute, [ref]$uri) -or
        $uri.Scheme -notin @('http', 'https') -or [string]::IsNullOrEmpty($uri.Host) -or
        -not [string]::IsNullOrEmpty($uri.UserInfo) -or $uri.AbsolutePath -ne '/' -or
        -not [string]::IsNullOrEmpty($uri.Query) -or -not [string]::IsNullOrEmpty($uri.Fragment) -or
        $value.Contains('\') -or $value -match '[\x00-\x20\x7f]') {
        Stop-MiyInstall 'Use a complete http:// or https:// server address, with an optional port and no credentials, path, query or fragment.' 2
    }
    return $uri.GetLeftPart([UriPartial]::Authority).TrimEnd('/')
}

function Stop-NotMiyServer {
    Stop-MiyInstall 'The address answered, but it is not a MIY server. Enter the server address shown on the installation page of your MIY portal. No settings were changed.' 4
}

function Stop-ServerCheck($ErrorRecord) {
    # A wrong address, an untrusted certificate and a broken connection each need a different fix.
    $cause = $ErrorRecord.Exception
    while ($null -ne $cause -and $cause -isnot [Net.WebException]) { $cause = $cause.InnerException }
    if ($null -ne $cause) {
        if ($cause.Status -eq [Net.WebExceptionStatus]::TrustFailure) {
            Stop-MiyInstall 'This PC does not trust the server certificate. Check the server address, the clock of this PC and the company certificate. No settings were changed.' 4
        }
        if ($null -ne $cause.Response) {
            $status = [int]$cause.Response.StatusCode
            $cause.Response.Dispose()
            # Every MIY server has this path. Other statuses can also come from a gateway in front of one.
            if ($status -in @(404, 405, 410)) { Stop-NotMiyServer }
            Stop-MiyInstall ('The server answered with an error (HTTP ' + $status + '). Check the server address and retry later. No settings were changed.') 4
        }
    }
    Stop-MiyInstall 'Cannot connect to the server. Check its address, the HTTP/HTTPS scheme and your network. No settings were changed.' 4
}

function Test-Server([string]$Server) {
    $origin = Get-Origin $Server
    $response = $null
    $stream = $null
    $memory = $null
    try {
        # Windows certificate validation is never replaced or disabled.
        [Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12
        $request = [Net.HttpWebRequest]::Create($origin + '/api/v1/capabilities')
        $request.Method = 'GET'
        $request.AllowAutoRedirect = $false
        $request.Timeout = 8000
        $request.ReadWriteTimeout = 8000
        $request.Accept = 'application/json'
        $request.UserAgent = 'MiySetup'
        $response = $request.GetResponse()
        if ([int]$response.StatusCode -ne 200) { Stop-MiyInstall 'The server did not return its capabilities directly. Enter the final server address (redirects are not followed).' 4 }
        if ($response.ContentLength -gt 131072) { Stop-NotMiyServer }
        $stream = $response.GetResponseStream()
        $memory = New-Object IO.MemoryStream
        $buffer = New-Object byte[] 4096
        $deadline = [DateTime]::UtcNow.AddSeconds(8)
        while (($read = $stream.Read($buffer, 0, $buffer.Length)) -gt 0) {
            if ($memory.Length + $read -gt 131072) { Stop-NotMiyServer }
            if ([DateTime]::UtcNow -gt $deadline) { throw 'The server sent its reply too slowly.' }
            $memory.Write($buffer, 0, $read)
        }
        $payload = $null
        try { $payload = [Text.UTF8Encoding]::new($false, $true).GetString($memory.ToArray()) | ConvertFrom-Json -ErrorAction Stop }
        catch { Stop-NotMiyServer } # Websites answer any path with a page.
        # MIY servers of every version state their schema, so a mismatch below means another version.
        if ($null -eq (Get-Option $payload 'schemaVersion')) { Stop-NotMiyServer }
        if ((Get-Option $payload 'schemaVersion') -ne 1 -or (Get-Option $payload 'cliContractVersion') -ne 1 -or
            'auth.device.v1' -notin (Get-Option $payload 'features' @()) -or
            'auth.sessions.v1' -notin (Get-Option $payload 'features' @())) {
            Stop-MiyInstall 'This address does not expose a compatible MIY server and browser login API.' 4
        }
        return @{ origin = $origin; compatible = $true; transport = ([Uri]$origin).Scheme }
    } catch {
        $known = Get-MiyInstallFailure $_
        if ($known.Known) { throw }
        Stop-ServerCheck $_
    } finally {
        if ($null -ne $memory) { $memory.Dispose() }
        if ($null -ne $stream) { $stream.Dispose() }
        if ($null -ne $response) { $response.Dispose() }
    }
}

function Get-Selection($Settings, [string]$Origin, $Request) {
    if ($Settings.activeOrigin -eq $Origin -and -not [string]::IsNullOrEmpty($Settings.active)) {
        return @{ name = $Settings.active; action = 'keep' }
    }
    if (-not $Settings.exists) { return @{ name = 'default'; action = 'initialize' } }
    if ((Get-Option $Request 'autoSelectContext' $false) -eq $true) {
        # The user explicitly entered this origin and selected Install. Names
        # are internal; reuse an existing binding or allocate without overwrite.
        foreach ($existing in @($Settings.contexts.Keys | Sort-Object)) {
            if ($Settings.contexts[$existing].origin -eq $Origin) { return @{ name = $existing; action = 'select' } }
        }
        $name = 'work'
        $suffix = 2
        while ($Settings.contexts.ContainsKey($name)) { $name = 'work-' + $suffix; $suffix += 1 }
        return @{ name = $name; action = 'add' }
    }
    if ((Get-Option $Request 'selectContext' $false) -ne $true) {
        Stop-MiyInstall 'Existing settings are preserved. Explicitly approve adding or selecting a context for this server.' 2
    }
    $name = [string](Get-Option $Request 'contextName' '')
    if ($name -notmatch '^[a-z][a-z0-9-]{0,47}$') { Stop-MiyInstall 'Enter a context name: 1-48 lowercase letters, digits or hyphens, starting with a letter.' 2 }
    if ($Settings.contexts.ContainsKey($name)) {
        if ($Settings.contexts[$name].origin -ne $Origin) {
            Stop-MiyInstall 'That context already points to a different server. Choose a new name; existing contexts are never overwritten.' 2
        }
        return @{ name = $name; action = 'select' }
    }
    return @{ name = $name; action = 'add' }
}

try {
    Assert-MiyWindows
    $request = Read-MiyJson $RequestPath
    $metadata = Read-MiyJson (Join-Path $PSScriptRoot 'installer.json')
    $bundledBinary = Join-Path $PSScriptRoot 'miy.exe'
    if ((Get-MiyHash $bundledBinary) -ne $metadata.cliBinarySha256 -or
        (Get-MiyHash (Join-Path $PSScriptRoot 'cli.zip')) -ne $metadata.archiveSha256) {
        Stop-MiyInstall 'The embedded CLI archive or executable failed its integrity check.'
    }
    $action = [string](Get-Option $request 'action' '')
    $result = switch ($action) {
        'inspect' { Get-Settings $bundledBinary; break }
        'installation' { Get-Installation ([string](Get-Option $request 'installDir' '')) $metadata; break }
        'probe' { Test-Server ([string](Get-Option $request 'server' '')); break }
        'install' {
            $probe = Test-Server ([string](Get-Option $request 'server' ''))
            $before = Get-Settings $bundledBinary
            if ($null -ne $request.PSObject.Properties['expectedConfigHash'] -and
                [string]$request.expectedConfigHash -ne [string]$before.configHash) {
                Stop-MiyInstall 'Server settings changed while this window was open. Reopen the installer before continuing.' 6
            }
            $selection = Get-Selection $before $probe.origin $request
            $directory = [string](Get-Option $request 'installDir' '')
            if ([string]::IsNullOrWhiteSpace($directory)) { Stop-MiyInstall 'Choose a per-user installation directory.' 2 }
            $installed = Invoke-MiyInstall -InstallDir $directory -InstallerDirectory $PSScriptRoot `
                -ArchivePath (Join-Path $PSScriptRoot 'cli.zip') -Sha256 $metadata.archiveSha256 `
                -Server $probe.origin -NonInteractive -AddToPath:([bool](Get-Option $request 'addToPath' $false))
            $binary = Join-Path $installed.directory 'miy.exe'
            if ($before.exists -and [string](Get-MiyHash (Get-ConfigPath)) -ne [string]$before.configHash) {
                Stop-MiyInstall 'The binary is installed, but server settings changed concurrently. Reopen the installer before selecting a context; existing settings were not reset.' 6
            }
            # The core command never overwrites an existing configuration. Context
            # changes happen only after the explicit selection above, through CLI.
            if ($selection.action -eq 'add') { $null = Invoke-Client $binary @('context', 'add', $selection.name, '--url', $probe.origin) }
            if ($selection.action -in @('add', 'select')) { $null = Invoke-Client $binary @('context', 'use', $selection.name) }
            $after = Get-Settings $binary
            if ($after.active -ne $selection.name -or $after.activeOrigin -ne $probe.origin) {
                Stop-MiyInstall 'The binary is installed, but server selection changed concurrently. Inspect miy context list; no settings were reset.' 6
            }
            @{ installed = $true; directory = $installed.directory; version = $installed.version;
                context = $selection.name; origin = $probe.origin; userPathChanged = $installed.userPathChanged }
            break
        }
        'uninstall' {
            $directory = [string](Get-Option $request 'installDir' '')
            if ([string]::IsNullOrWhiteSpace($directory)) { Stop-MiyInstall 'Choose the existing installation directory.' 2 }
            Invoke-MiyUninstall -InstallDir $directory -InstallerDirectory $PSScriptRoot -RemoveFromPath:([bool](Get-Option $request 'removeFromPath' $false))
            break
        }
        default { Stop-MiyInstall 'Unknown installer action.' 2 }
    }
    @{ ok = $true; data = $result } | ConvertTo-Json -Depth 12 -Compress
    exit 0
} catch {
    $failure = Get-MiyInstallFailure $_
    @{ ok = $false; error = @{ code = $failure.Code; message = $failure.Message } } | ConvertTo-Json -Depth 5 -Compress
    exit $failure.Code
}
