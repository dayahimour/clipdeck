#Requires -Version 5.1
<#
.SYNOPSIS
  ClipDeck 2.0 Zero-Admin Windows Installer (x86_64 & ARM64).
.DESCRIPTION
  Installs ClipDeck into %LOCALAPPDATA%\Programs\ClipDeck, adds it to User PATH,
  creates a Start Menu shortcut, optionally enables login autostart, and starts ClipDeck.
.EXAMPLE
  irm https://raw.githubusercontent.com/dayahimour/clipdeck/main/install.ps1 | iex
  .\install.ps1 -NoAutostart
  .\install.ps1 -Bin .\target\release\clipdeck.exe
#>
param(
    [switch]$NoAutostart,
    [switch]$FromSource,
    [string]$Bin = "",
    [string]$Repo = "dayahimour/clipdeck"
)

$ErrorActionPreference = "Stop"

$InstallDir = Join-Path $env:LOCALAPPDATA "Programs\ClipDeck"
$TargetExe  = Join-Path $InstallDir "clipdeck.exe"
$StartMenu  = Join-Path $env:APPDATA "Microsoft\Windows\Start Menu\Programs\ClipDeck.lnk"
$RunKey     = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Run"

$Arch = if ($env:PROCESSOR_ARCHITECTURE -eq "ARM64") { "arm64" } else { "x86_64" }
Write-Host "==> Installing ClipDeck 2.0 for Windows ($Arch)..." -ForegroundColor Cyan

# Stop any running instance cleanly so replacing clipdeck.exe never fails
if (Test-Path $TargetExe) {
    try { & $TargetExe --quit 2>$null | Out-Null } catch {}
    Start-Sleep -Milliseconds 250
}
Get-Process -Name "clipdeck" -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue

New-Item -ItemType Directory -Force -Path $InstallDir | Out-Null

$ScriptDir = if ($PSScriptRoot) { $PSScriptRoot } else { (Get-Location).Path }
$LocalCargo = Join-Path $ScriptDir "Cargo.toml"
$LocalBuilt = Join-Path $ScriptDir "target\release\clipdeck.exe"

if ($Bin -ne "") {
    if (-not (Test-Path $Bin)) { throw "Specified binary not found: $Bin" }
    Copy-Item -Force $Bin $TargetExe
} elseif (-not $FromSource -and (Test-Path $LocalBuilt)) {
    Copy-Item -Force $LocalBuilt $TargetExe
} elseif ($FromSource -or ((Test-Path $LocalCargo) -and (Get-Command cargo -ErrorAction SilentlyContinue))) {
    if (-not (Get-Command cargo -ErrorAction SilentlyContinue)) {
        throw "Rust (cargo) is required for -FromSource. Install from https://rustup.rs"
    }
    Write-Host "==> Building ClipDeck release binary from source..."
    Push-Location $ScriptDir
    try {
        & cargo build --release
        if ($LASTEXITCODE -ne 0) { throw "cargo build failed" }
    } finally {
        Pop-Location
    }
    Copy-Item -Force (Join-Path $ScriptDir "target\release\clipdeck.exe") $TargetExe
} else {
    $Asset = "clipdeck-windows-$Arch.zip"
    $ReleaseUrl = "https://github.com/$Repo/releases/latest/download/$Asset"
    $SumsUrl    = "https://github.com/$Repo/releases/latest/download/SHA256SUMS.txt"
    $TmpDir     = Join-Path ([System.IO.Path]::GetTempPath()) ("clipdeck-install-" + [Guid]::NewGuid().ToString("N"))
    New-Item -ItemType Directory -Force -Path $TmpDir | Out-Null
    try {
        $ZipPath = Join-Path $TmpDir $Asset
        Write-Host "==> Downloading $ReleaseUrl ..."
        Invoke-WebRequest -UseBasicParsing -Uri $ReleaseUrl -OutFile $ZipPath

        # Verify SHA-256 checksum if SHA256SUMS.txt is published
        try {
            $SumsText = (Invoke-WebRequest -UseBasicParsing -Uri $SumsUrl).Content
            $ExpectedLine = ($SumsText -split "`n") | Where-Object { $_ -match [regex]::Escape($Asset) } | Select-Object -First 1
            if ($ExpectedLine) {
                $Expected = ($ExpectedLine.Trim() -split "\s+")[0].ToLowerInvariant()
                $Actual   = (Get-FileHash -Algorithm SHA256 -Path $ZipPath).Hash.ToLowerInvariant()
                if ($Actual -ne $Expected) {
                    throw "SHA-256 mismatch for $Asset! Expected $Expected, got $Actual"
                }
                Write-Host "==> SHA-256 checksum verified." -ForegroundColor Green
            }
        } catch [System.Net.WebException] {
            Write-Warning "Could not fetch SHA256SUMS.txt; continuing."
        }

        Expand-Archive -Force -Path $ZipPath -DestinationPath $TmpDir
        $Extracted = Join-Path $TmpDir "clipdeck.exe"
        if (-not (Test-Path $Extracted)) { throw "clipdeck.exe not found inside $Asset" }
        Copy-Item -Force $Extracted $TargetExe
    } finally {
        Remove-Item -Recurse -Force -ErrorAction SilentlyContinue $TmpDir
    }
}

# Add %LOCALAPPDATA%\Programs\ClipDeck to User PATH if absent
$UserPath = [Environment]::GetEnvironmentVariable("Path", "User")
if (-not $UserPath) { $UserPath = "" }
if (($UserPath -split ";") -notcontains $InstallDir) {
    $NewPath = if ($UserPath.TrimEnd(";") -eq "") { $InstallDir } else { "$($UserPath.TrimEnd(';'));$InstallDir" }
    [Environment]::SetEnvironmentVariable("Path", $NewPath, "User")
    $env:Path = "$InstallDir;$env:Path"
}

# Create Start Menu shortcut (with embedded official icon, --show, and Ctrl+Alt+V relaunch hotkey)
try {
    $Wsh = New-Object -ComObject WScript.Shell
    $Sc  = $Wsh.CreateShortcut($StartMenu)
    $Sc.TargetPath = $TargetExe
    $Sc.Arguments  = "--show"
    $Sc.WorkingDirectory = $InstallDir
    $Sc.IconLocation = "$TargetExe,0"
    $Sc.Hotkey = "CTRL+ALT+V"
    $Sc.Description = "ClipDeck - Fast, private clipboard manager"
    $Sc.Save()
    # Notify Windows Shell so Explorer & Start Menu refresh the icon cache immediately
    try {
        Add-Type -Namespace ClipDeckShell -Name Native -MemberDefinition '[DllImport("shell32.dll")] public static extern void SHChangeNotify(int e, int f, IntPtr i1, IntPtr i2);' -ErrorAction SilentlyContinue
        [ClipDeckShell.Native]::SHChangeNotify(0x08000000, 0x0000, [IntPtr]::Zero, [IntPtr]::Zero)
    } catch {}
} catch {
    Write-Warning "Could not create Start Menu shortcut: $_"
}

# Configure login autostart
if (-not $NoAutostart) {
    if (-not (Test-Path $RunKey)) { New-Item -Path $RunKey -Force | Out-Null }
    Set-ItemProperty -Path $RunKey -Name "ClipDeck" -Value "`"$TargetExe`" --background"
    Write-Host "==> Login autostart enabled (HKCU\...\Run\ClipDeck)"
}

# Start ClipDeck silently in system tray
Start-Process -FilePath $TargetExe -ArgumentList "--background"

Write-Host ""
Write-Host "ClipDeck 2.0 installed successfully!" -ForegroundColor Green
Write-Host "  Binary:   $TargetExe"
Write-Host "  Shortcut: Alt + V (customizable in Settings)"
