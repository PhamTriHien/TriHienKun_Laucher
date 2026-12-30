param([Parameter(Mandatory = $true)][string]$ConfigPath)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
$config = Get-Content -LiteralPath $ConfigPath -Raw -Encoding UTF8 | ConvertFrom-Json
$log = "$ConfigPath.log"
$replaced = $false
$staged = $false
$lock = $null

function Write-UpdateLog([string]$Message) {
    try {
        Add-Content -LiteralPath $log -Encoding UTF8 -Value "$(Get-Date -Format o) $Message"
    } catch {
        [Console]::Error.WriteLine("Could not write update log: $($_.Exception.Message)")
    }
}

try {
    Write-UpdateLog 'Waiting for launcher exit.'
    $parent = Get-Process -Id $config.parent_id -ErrorAction Ignore
    if ($null -ne $parent) {
        try {
            if (-not $parent.WaitForExit(20000)) {
                throw 'Launcher did not exit; update was not applied.'
            }
        } finally {
            $parent.Dispose()
        }
    }

    $lock = [System.IO.File]::Open($config.lock, [System.IO.FileMode]::CreateNew, [System.IO.FileAccess]::Write, [System.IO.FileShare]::None)
    if ((Test-Path -LiteralPath $config.staged) -or (Test-Path -LiteralPath $config.backup)) {
        throw 'Update staging or backup path already exists; refusing to overwrite recovery data.'
    }
    $copyAttempt = 0
    while ($true) {
        try {
            [System.IO.File]::Copy($config.source, $config.staged, $false)
            break
        } catch [System.IO.IOException], [System.UnauthorizedAccessException] {
            $copyAttempt++
            if ($copyAttempt -ge 15) {
                throw
            }
            Start-Sleep -Milliseconds 250
        }
    }
    $staged = $true
    $sha256 = [System.Security.Cryptography.SHA256]::Create()
    try {
        $stream = [System.IO.File]::OpenRead($config.staged)
        try {
            $hashBytes = $sha256.ComputeHash($stream)
        } finally {
            $stream.Dispose()
        }
    } finally {
        $sha256.Dispose()
    }
    $actual = [System.BitConverter]::ToString($hashBytes).Replace('-', '')
    if (-not [string]::Equals($actual, [string]$config.sha256, [System.StringComparison]::OrdinalIgnoreCase)) {
        throw 'Staged update SHA-256 does not match the verified download.'
    }

    $replaceAttempt = 0
    while ($true) {
        try {
            [System.IO.File]::Replace($config.staged, $config.destination, $config.backup)
            break
        } catch [System.IO.IOException], [System.UnauthorizedAccessException] {
            $replaceAttempt++
            if ($replaceAttempt -ge 25) {
                throw
            }
            Start-Sleep -Milliseconds 250
        }
    }
    $staged = $false
    $replaced = $true
    $workDir = [System.IO.Path]::GetDirectoryName($config.destination)
    $process = Start-Process -FilePath $config.destination -WorkingDirectory $workDir -PassThru
    $replaced = $false
    try {
        if (Test-Path -LiteralPath $config.backup) {
            [System.IO.File]::SetAttributes($config.backup, [System.IO.FileAttributes]::Hidden)
        }
    } catch {}
    Write-UpdateLog "Update applied; started process $($process.Id). Backup: $($config.backup)"
    $process.Dispose()
    try {
        if (Test-Path -LiteralPath $config.source) {
            [System.IO.File]::Delete($config.source)
        }
    } catch {
        Write-UpdateLog "Could not remove downloaded source file: $($_.Exception.Message)"
    }
    exit 0
} catch {
    $failure = $_.Exception.Message
    if ($replaced) {
        try {
            [System.IO.File]::Replace($config.backup, $config.destination, $config.failed)
            Write-UpdateLog 'Original executable restored.'
        } catch {
            $failure += " Rollback failed: $($_.Exception.Message). Recovery backup: $($config.backup)"
        }
    }
    Write-UpdateLog "ERROR: $failure"
    [Console]::Error.WriteLine($failure)
    exit 1
} finally {
    if ($staged) {
        try {
            [System.IO.File]::Delete($config.staged)
        } catch {
            Write-UpdateLog "Could not remove staging file: $($_.Exception.Message)"
        }
    }
    if ($null -ne $lock) {
        $lock.Dispose()
        try {
            [System.IO.File]::Delete($config.lock)
        } catch {
            Write-UpdateLog "Could not release update lock: $($_.Exception.Message)"
        }
    }
}
