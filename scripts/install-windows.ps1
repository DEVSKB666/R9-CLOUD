# Installs or updates R9 CLOUD on Windows from GitHub Releases, in one command
# (PowerShell):
#
#   irm https://raw.githubusercontent.com/DEVSKB666/R9-CLOUD/main/scripts/install-windows.ps1 | iex
#
# The installer is fetched directly, so it carries no "downloaded from the
# internet" mark and SmartScreen does not stop it. It installs for the current
# user (no administrator rights needed).
# $env:R9_CHANNEL = "stable" installs the newest stable release; the default is
# the newest build of any channel (beta builds come out on every change).
$ErrorActionPreference = "Stop"
$ProgressPreference = "SilentlyContinue"
[Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12

$repo = "DEVSKB666/R9-CLOUD"
$api = "https://api.github.com/repos/$repo/releases"
$headers = @{ "Accept" = "application/vnd.github+json"; "User-Agent" = "R9-CLOUD-installer" }
if ($env:R9_CHANNEL -eq "stable") {
    $releases = @(Invoke-RestMethod -Uri "$api/latest" -Headers $headers)
} else {
    # Newest first.
    $releases = @(Invoke-RestMethod -Uri "$api`?per_page=10" -Headers $headers)
}
$asset = $releases | ForEach-Object { $_.assets } | Where-Object { $_.name -like "*_x64-setup.exe" } | Select-Object -First 1
if (-not $asset) { throw "No Windows installer found in $repo releases." }

$setup = Join-Path $env:TEMP $asset.name
Write-Host "Downloading $($asset.name)"
Invoke-WebRequest -Uri $asset.browser_download_url -OutFile $setup -UseBasicParsing -Headers $headers
Unblock-File -LiteralPath $setup

Write-Host "Installing R9 CLOUD"
$process = Start-Process -FilePath $setup -Wait -PassThru
Remove-Item -LiteralPath $setup -Force -ErrorAction SilentlyContinue
if ($process.ExitCode -ne 0) { throw "The installer stopped (code $($process.ExitCode))." }
Write-Host "R9 CLOUD is installed. It updates itself from now on."
