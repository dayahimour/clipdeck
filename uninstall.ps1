#Requires -Version 5.1
<#
.SYNOPSIS
  ClipDeck 2.0 Windows Uninstaller.
.EXAMPLE
  .\uninstall.ps1
  .\uninstall.ps1 -PurgeData
#>
param(
    [switch]$PurgeData
)

$ErrorActionPreference = "SilentlyContinue"

$InstallDir = Join-Path $env:LOCALAPPDATA "Programs\ClipDeck"
$TargetExe  = Join-Path $InstallDir "clipdeck.exe"
$StartMenu  = Join-Path $env:APPDATA "Microsoft\Windows\Start Menu\Programs\ClipDeck.lnk"
$RunKey     = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Run"

Write-Host "==> Uninstalling ClipDeck..." -ForegroundColor Cyan

if (Test-Path $TargetExe) {
    & $TargetExe --quit 2>$null | Out-Null
    Start-Sleep -Milliseconds 250
}
Get-Process -Name "clipdeck" | Stop-Process -Force

Remove-ItemProperty -Path $RunKey -Name "ClipDeck"
Remove-Item -Force $StartMenu
Remove-Item -Recurse -Force $InstallDir

# Remove from User PATH
$UserPath = [Environment]::GetEnvironmentVariable("Path", "User")
if ($UserPath) {
    $Filtered = ($UserPath -split ";") | Where-Object { $_ -and ($_ -ne $InstallDir) }
    [Environment]::SetEnvironmentVariable("Path", ($Filtered -join ";"), "User")
}

if ($PurgeData) {
    Remove-Item -Recurse -Force (Join-Path $env:LOCALAPPDATA "ClipDeck")
    Remove-Item -Recurse -Force (Join-Path $env:APPDATA "ClipDeck")
    Write-Host "==> Removed all ClipDeck history and settings."
} else {
    Write-Host "==> History & settings preserved in %LOCALAPPDATA%\ClipDeck and %APPDATA%\ClipDeck (pass -PurgeData to delete)."
}

Write-Host "ClipDeck uninstalled cleanly." -ForegroundColor Green
