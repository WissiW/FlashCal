param(
    [ValidateSet("win-x64", "win-arm64")]
    [string]$Runtime = $(if ([Environment]::GetEnvironmentVariable("PROCESSOR_ARCHITECTURE", "Machine") -eq "ARM64") { "win-arm64" } else { "win-x64" }),
    [switch]$SelfContained,
    [switch]$NoLaunch
)

$ErrorActionPreference = "Stop"

$repoRoot = Split-Path -Parent $PSScriptRoot
$testProj = Join-Path $repoRoot "tests\FlashCal.Core.Tests\FlashCal.Core.Tests.csproj"
$appProj  = Join-Path $repoRoot "src\FlashCal.App\FlashCal.App.csproj"
$distDir  = Join-Path $repoRoot "dist\FlashCal"

Write-Host "[1/4] Stopping running FlashCal instances (if any)..."
Get-Process -Name "FlashCal" -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue
Start-Sleep -Milliseconds 600

Write-Host "[2/4] Running unit tests..."
dotnet test $testProj -c Release
if ($LASTEXITCODE -ne 0) { throw "Unit tests failed." }

Write-Host "[3/4] Publishing FlashCal ($Runtime)..."
if (Test-Path $distDir) {
    for ($attempt = 1; $attempt -le 5; $attempt++) {
        try {
            Remove-Item -Recurse -Force $distDir -ErrorAction Stop
            break
        } catch {
            if ($attempt -eq 5) { throw }
            Start-Sleep -Milliseconds 600
        }
    }
}
$scArg = if ($SelfContained) { "true" } else { "false" }
dotnet publish $appProj -c Release -r $Runtime --self-contained $scArg -o $distDir
if ($LASTEXITCODE -ne 0) { throw "Publish failed." }

$exePath = Join-Path $distDir "FlashCal.exe"
$icoPath = Join-Path $distDir "Assets\flashcal.ico"

if (-not (Test-Path $exePath)) { throw "Published executable not found at $exePath" }

Write-Host "[4/4] Creating Desktop and Start Menu shortcuts..."
$wsh = New-Object -ComObject WScript.Shell

$desktopDir = [Environment]::GetFolderPath("Desktop")

$shortcuts = @(
    (Join-Path $desktopDir "FlashCal.lnk"),
    (Join-Path $env:APPDATA "Microsoft\Windows\Start Menu\Programs\FlashCal.lnk")
)

foreach ($lnkPath in $shortcuts) {
    $sc = $wsh.CreateShortcut($lnkPath)
    $sc.TargetPath = $exePath
    $sc.WorkingDirectory = $distDir
    $sc.Description = "FlashCal - Compact Windows 11 Calendar Companion"
    if (Test-Path $icoPath) {
        $sc.IconLocation = "$icoPath,0"
    }
    $sc.Save()
    Write-Host "  Created shortcut: $lnkPath"
}

Write-Host "Published cleanly to: $exePath"

if (-not $NoLaunch) {
    Start-Process -FilePath $exePath -WorkingDirectory $distDir
}
