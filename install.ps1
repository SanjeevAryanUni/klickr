<#
.SYNOPSIS
    Installs or uninstalls Klickr for Windows 10/11 (x64) without admin rights.

.EXAMPLE
    irm https://raw.githubusercontent.com/SanjeevAryanUni/klickr/v2.4.0/install.ps1 | iex

.EXAMPLE
    & ([scriptblock]::Create((irm https://raw.githubusercontent.com/SanjeevAryanUni/klickr/main/install.ps1))) -Latest

.EXAMPLE
    & ([scriptblock]::Create((irm https://raw.githubusercontent.com/SanjeevAryanUni/klickr/main/install.ps1))) -Uninstall
#>
[CmdletBinding()]
param(
    [switch]$Uninstall,
    [switch]$Latest,
    [string]$Version = ''
)

# Release this copy of the installer belongs to. A script downloaded from a
# release tag installs THAT release by default (not whatever is latest when
# it runs). The main-branch copy behaves the same; pass -Latest (or
# -Version latest) to track the newest release. Bump together with the
# version in the Cargo.toml files / CHANGELOG.
$EmbeddedVersion = '2.4.0'

$ErrorActionPreference = 'Stop'

# Ensure TLS 1.2+ for GitHub Releases on Windows PowerShell 5.1.
try {
    [Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12
} catch {
    # Ignore if runtime manages TLS protocols exclusively.
}

$Repo = 'SanjeevAryanUni/klickr'
$AssetName = 'Klickr-Windows-x64.zip'
$InstallDir = Join-Path $env:LOCALAPPDATA 'Klickr'
$ExePath = Join-Path $InstallDir 'klickr.exe'
$StartMenuDir = Join-Path $env:APPDATA 'Microsoft\Windows\Start Menu\Programs'
$ShortcutPath = Join-Path $StartMenuDir 'Klickr.lnk'
$RunKeyPath = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run'
$RunValueName = 'Klickr'
$ConfigPath = Join-Path $env:APPDATA 'Klickr\config.json'

function Send-WmCloseToProcess {
    param([int]$ProcessId)

    if (-not ('KlickrWin32' -as [type])) {
        Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;

public static class KlickrWin32 {
    public delegate bool EnumWindowsProc(IntPtr hWnd, IntPtr lParam);

    [DllImport("user32.dll")]
    public static extern bool EnumWindows(EnumWindowsProc lpEnumFunc, IntPtr lParam);

    [DllImport("user32.dll")]
    public static extern uint GetWindowThreadProcessId(IntPtr hWnd, out uint lpdwProcessId);

    [DllImport("user32.dll")]
    public static extern bool PostMessage(IntPtr hWnd, uint Msg, IntPtr wParam, IntPtr lParam);

    private const uint WM_CLOSE = 0x0010;

    public static void CloseProcessWindows(uint targetPid) {
        EnumWindows((hWnd, lParam) => {
            uint pid = 0;
            GetWindowThreadProcessId(hWnd, out pid);
            if (pid == targetPid) {
                PostMessage(hWnd, WM_CLOSE, IntPtr.Zero, IntPtr.Zero);
            }
            return true;
        }, IntPtr.Zero);
    }
}
'@ -ErrorAction SilentlyContinue | Out-Null
    }

    if ('KlickrWin32' -as [type]) {
        [KlickrWin32]::CloseProcessWindows([uint32]$ProcessId)
    }
}

function Stop-KlickrProcess {
    $procs = Get-Process -Name 'klickr' -ErrorAction SilentlyContinue
    if ($procs) {
        Write-Host 'Stopping running Klickr instance gracefully...'
        foreach ($proc in $procs) {
            try {
                [void]$proc.CloseMainWindow()
            } catch {
                # Ignore if the process exited or has no main window.
            }
            Send-WmCloseToProcess -ProcessId $proc.Id
        }

        for ($i = 0; $i -lt 10; $i++) {
            Start-Sleep -Milliseconds 200
            if (-not (Get-Process -Name 'klickr' -ErrorAction SilentlyContinue)) {
                return
            }
        }

        Get-Process -Name 'klickr' -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue
        Start-Sleep -Milliseconds 200
    }
}

function Invoke-Uninstall {
    Stop-KlickrProcess

    if (Test-Path $RunKeyPath) {
        $existingRun = Get-ItemProperty -Path $RunKeyPath -Name $RunValueName -ErrorAction SilentlyContinue
        if ($null -ne $existingRun) {
            Remove-ItemProperty -Path $RunKeyPath -Name $RunValueName -ErrorAction Stop
            Write-Host "Removed startup entry '$RunValueName'."
        }
    }

    if (Test-Path $ShortcutPath) {
        Remove-Item -Path $ShortcutPath -Force
        Write-Host "Removed Start Menu shortcut: $ShortcutPath"
    }

    if (Test-Path $InstallDir) {
        Remove-Item -Path $InstallDir -Recurse -Force
        Write-Host "Removed installation folder: $InstallDir"
    } else {
        Write-Host "Klickr is not installed at $InstallDir."
    }

    Write-Host ''
    Write-Host "Done. Your settings ($ConfigPath) and custom sound packs were kept intact."
}

function Get-ExpectedSha256 {
    param(
        [string]$SumsFile,
        [string]$TargetName
    )

    foreach ($line in Get-Content -Path $SumsFile) {
        $trimmed = $line.Trim()
        if (-not $trimmed) { continue }
        $parts = $trimmed -split '\s+', 2
        if ($parts.Length -lt 2) { continue }
        $hash = $parts[0].ToLowerInvariant()
        $file = $parts[1].Trim()
        if ($file.StartsWith('*')) { $file = $file.Substring(1) }
        if ($file.StartsWith('./')) { $file = $file.Substring(2) }
        if ($file -ceq $TargetName) {
            if ($hash -notmatch '^[0-9a-f]{64}$') {
                throw "Invalid SHA-256 digest format for '$TargetName'."
            }
            return $hash
        }
    }

    throw "No SHA-256 checksum entry found for '$TargetName' in SHA256SUMS.txt."
}

function Invoke-Install {
    if (-not [Environment]::Is64BitOperatingSystem) {
        throw 'Klickr for Windows requires a 64-bit (x64) version of Windows 10 or 11.'
    }

    if ($Latest -or $Version -eq 'latest') {
        $baseUrl = "https://github.com/$Repo/releases/latest/download"
        $label = 'latest'
    } else {
        if (-not $Version) { $Version = $EmbeddedVersion }
        if ($Version -notmatch '^v?[0-9]+\.[0-9]+\.[0-9]+([-.][A-Za-z0-9.]+)?$') {
            throw "Invalid version tag '$Version'. Expected format like v2.4.0 or 2.4.0-rc.1."
        }
        $normalized = $Version.TrimStart('v')
        $tag = "v$normalized"
        $baseUrl = "https://github.com/$Repo/releases/download/$tag"
        $label = $tag
    }

    $tempDir = Join-Path ([System.IO.Path]::GetTempPath()) ("klickr-install-" + [Guid]::NewGuid().ToString('N'))
    $stagingDir = $null
    $backupDir = $null
    New-Item -ItemType Directory -Path $tempDir -Force | Out-Null

    try {
        $sumsPath = Join-Path $tempDir 'SHA256SUMS.txt'
        $zipPath = Join-Path $tempDir $AssetName
        $extractDir = Join-Path $tempDir 'extract'

        Write-Host "Downloading $AssetName ($label)..."
        Invoke-WebRequest -Uri "$baseUrl/SHA256SUMS.txt" -OutFile $sumsPath -UseBasicParsing
        Invoke-WebRequest -Uri "$baseUrl/$AssetName" -OutFile $zipPath -UseBasicParsing

        $expectedHash = Get-ExpectedSha256 -SumsFile $sumsPath -TargetName $AssetName
        $actualHash = (Get-FileHash -Path $zipPath -Algorithm SHA256).Hash.ToLowerInvariant()
        if ($actualHash -ne $expectedHash) {
            throw "SHA-256 checksum mismatch for '$AssetName'! Expected $expectedHash, got $actualHash. Aborting installation."
        }
        Write-Host "Verified SHA-256 checksum for $AssetName."

        Write-Host "Extracting $AssetName..."
        Expand-Archive -Path $zipPath -DestinationPath $extractDir -Force

        $sourceRoot = $null
        if (Test-Path (Join-Path $extractDir 'klickr.exe')) {
            $sourceRoot = $extractDir
        } else {
            $foundExe = Get-ChildItem -Path $extractDir -Filter 'klickr.exe' -File -Recurse | Select-Object -First 1
            if ($null -ne $foundExe) {
                $sourceRoot = $foundExe.Directory.FullName
            }
        }

        if ($null -eq $sourceRoot) {
            throw 'Extracted archive does not contain klickr.exe.'
        }

        $signature = Get-AuthenticodeSignature -LiteralPath (Join-Path $sourceRoot 'klickr.exe')
        if ($signature.Status -eq 'NotSigned') {
            Write-Warning 'This release is unsigned. Verify the publisher and release provenance before opening it.'
        } elseif ($signature.Status -ne 'Valid') {
            throw "Unexpected Authenticode result: $($signature.Status). Installation cancelled."
        }

        Stop-KlickrProcess

        $parentDir = Split-Path -Path $InstallDir -Parent
        if (-not (Test-Path $parentDir)) {
            New-Item -ItemType Directory -Path $parentDir -Force | Out-Null
        }

        $stagingDir = Join-Path $parentDir (".Klickr.staging.$PID")
        $backupDir = Join-Path $parentDir (".Klickr.old.$PID")
        if (Test-Path -LiteralPath $stagingDir) { Remove-Item -LiteralPath $stagingDir -Recurse -Force }
        New-Item -ItemType Directory -Path $stagingDir -Force | Out-Null
        Get-ChildItem -LiteralPath $sourceRoot -Force | Copy-Item -Destination $stagingDir -Recurse -Force

        if (Test-Path -LiteralPath $InstallDir) {
            if (Test-Path -LiteralPath $backupDir) { Remove-Item -LiteralPath $backupDir -Recurse -Force }
            Move-Item -LiteralPath $InstallDir -Destination $backupDir
            try {
                Move-Item -LiteralPath $stagingDir -Destination $InstallDir
                Remove-Item -LiteralPath $backupDir -Recurse -Force -ErrorAction SilentlyContinue
            } catch {
                if ((Test-Path -LiteralPath $backupDir) -and -not (Test-Path -LiteralPath $InstallDir)) {
                    Move-Item -LiteralPath $backupDir -Destination $InstallDir -ErrorAction SilentlyContinue
                }
                if (Test-Path -LiteralPath $stagingDir) {
                    Remove-Item -LiteralPath $stagingDir -Recurse -Force -ErrorAction SilentlyContinue
                }
                throw
            }
        } else {
            Move-Item -LiteralPath $stagingDir -Destination $InstallDir
        }

        if (-not (Test-Path $StartMenuDir)) {
            New-Item -ItemType Directory -Path $StartMenuDir -Force | Out-Null
        }
        $shell = New-Object -ComObject WScript.Shell
        try {
            $shortcut = $shell.CreateShortcut($ShortcutPath)
            $shortcut.TargetPath = $ExePath
            $shortcut.WorkingDirectory = $InstallDir
            $shortcut.Description = 'Klickr - Mechanical Keyboard Acoustics'
            $shortcut.IconLocation = "$ExePath,0"
            $shortcut.Save()
        } finally {
            [void][System.Runtime.InteropServices.Marshal]::ReleaseComObject($shell)
        }

        Write-Host "Installed Klickr to $InstallDir."
        Write-Host "Created Start Menu shortcut: $ShortcutPath"

        Write-Host "Open Klickr from the Start menu when ready. It listens for key presses to play sounds locally."
        Write-Host ''
        Write-Host 'After launch, find Klickr in the system tray.'
        Write-Host '  - Left-click the tray icon to open the Klickr popover (right-click for quick menu).'
        Write-Host '  - Windows 11 tip: if you do not see the icon, check the "^" tray overflow menu and drag Klickr onto the taskbar.'
        Write-Host '  - Press Ctrl+Shift+M to mute or resume anytime.'
        Write-Host '  - Exclude sensitive apps in Rules. Windows password fields do not automatically mute sounds.'
    } finally {
        if ($null -ne $stagingDir -and (Test-Path -LiteralPath $stagingDir)) {
            Remove-Item -LiteralPath $stagingDir -Recurse -Force -ErrorAction SilentlyContinue
        }
        if (Test-Path -LiteralPath $tempDir) {
            Remove-Item -LiteralPath $tempDir -Recurse -Force -ErrorAction SilentlyContinue
        }
    }
}

if ($Uninstall) {
    Invoke-Uninstall
} else {
    Invoke-Install
}
