#Requires -Version 5.1
<#
.SYNOPSIS
  One-command WSL2 Ubuntu 24.04 bootstrap for ReactorGrid on native Windows.
.DESCRIPTION
  Verifies WSL2 is installed (guides install if missing), converts the current
  repo path to /mnt/<drive>/..., configures .wslconfig for cgroups v2 unified
  hierarchy, and executes scripts/setup_wsl2.sh inside Ubuntu-24.04.
#>
param(
  [string]$Distro = "Ubuntu-24.04"
)

$ErrorActionPreference = "Stop"

$RepoRoot = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path
Write-Host "=== ReactorGrid Windows -> WSL2 Bootstrap ===" -ForegroundColor Cyan
Write-Host "Repository: $RepoRoot"

# Ensure .wslconfig enables unified cgroups v2 hierarchy.
$WslConfigPath = Join-Path $env:USERPROFILE ".wslconfig"
if (-not (Test-Path $WslConfigPath)) {
  @"
[wsl2]
kernelCommandLine = cgroup_no_v1=all systemd.unified_cgroup_hierarchy=1
"@ | Set-Content -Path $WslConfigPath -Encoding UTF8
  Write-Host "Created $WslConfigPath with unified cgroups v2 configuration." -ForegroundColor Green
} else {
  $existing = Get-Content $WslConfigPath -Raw
  if ($existing -notmatch "unified_cgroup_hierarchy=1") {
    Write-Host "Note: Consider adding 'kernelCommandLine = cgroup_no_v1=all systemd.unified_cgroup_hierarchy=1' under [wsl2] in $WslConfigPath." -ForegroundColor Yellow
  }
}

# Check WSL availability and installed distros.
$wslInstalled = $false
try {
  $listOut = wsl --list --quiet 2>&1
  if ($LASTEXITCODE -eq 0 -and ($listOut | Out-String).Trim().Length -gt 0) {
    $wslInstalled = $true
  }
} catch {
  $wslInstalled = $false
}

if (-not $wslInstalled) {
  Write-Host ""
  Write-Host "WSL2 / $Distro is not installed yet." -ForegroundColor Yellow
  Write-Host "Run this command in an elevated PowerShell (Run as Administrator):" -ForegroundColor White
  Write-Host "  wsl --install -d $Distro" -ForegroundColor Cyan
  Write-Host "Reboot if prompted, launch Ubuntu once to create your Linux user, then re-run:" -ForegroundColor White
  Write-Host "  powershell -ExecutionPolicy Bypass -File .\scripts\setup_wsl2.ps1" -ForegroundColor Cyan
  exit 1
}

# Convert Windows path (e.g. C:\Users\...) to WSL /mnt/c/... path.
$drive = $RepoRoot.Substring(0, 1).ToLower()
$rest = $RepoRoot.Substring(2).Replace("\", "/")
$wslRepoPath = "/mnt/$drive$rest"

Write-Host "Invoking bootstrap inside $Distro at $wslRepoPath ..." -ForegroundColor Cyan
wsl -d $Distro -- bash -lc "sed -i 's/\r$//' '$wslRepoPath/scripts/setup_wsl2.sh' '$wslRepoPath/scripts/delegate_cgroup.sh' && chmod +x '$wslRepoPath/scripts/setup_wsl2.sh' '$wslRepoPath/scripts/delegate_cgroup.sh' && '$wslRepoPath/scripts/setup_wsl2.sh'"
