# Runs the WebView2 baseline (same stack as FlashCal v1.3) N times off-screen and measures
# start -> first rendered timeline, plus private MB of the whole process tree 3 s after render.
param([string]$Exe, [string]$Html, [string]$State, [string]$Out = "webview2-baseline.json", [int]$Runs = 5)
$ErrorActionPreference = "Stop"
$udf = Join-Path $env:LOCALAPPDATA "FlashCal-Rust\wv2-baseline-profile"
if (Test-Path $udf) { Remove-Item -Recurse -Force $udf }
$results = @()
for ($i = 1; $i -le $Runs; $i++) {
  $m = Join-Path $env:TEMP "wv2-metrics-$i.json"
  if (Test-Path $m) { Remove-Item $m }
  $p = Start-Process -FilePath $Exe -ArgumentList @("`"$Html`"", "`"$State`"", "`"$m`"", "`"$udf`"", "6000") -PassThru
  $t = 0
  while (-not (Test-Path $m) -and $t -lt 300) { Start-Sleep -Milliseconds 100; $t++ }
  Start-Sleep -Seconds 3
  $all = Get-CimInstance Win32_Process | Select-Object ProcessId, ParentProcessId
  $ids = New-Object System.Collections.Generic.HashSet[int]; [void]$ids.Add($p.Id)
  do { $added = $false; foreach ($x in $all) { if ($ids.Contains([int]$x.ParentProcessId) -and -not $ids.Contains([int]$x.ProcessId)) { [void]$ids.Add([int]$x.ProcessId); $added = $true } } } while ($added)
  $priv = 0; $ws = 0; $n = 0
  foreach ($id in $ids) { $g = Get-Process -Id $id -ErrorAction SilentlyContinue; if ($g) { $priv += $g.PrivateMemorySize64; $ws += $g.WorkingSet64; $n++ } }
  $hostPriv = [math]::Round((Get-Process -Id $p.Id).PrivateMemorySize64 / 1MB, 1)
  $r = Get-Content $m | ConvertFrom-Json
  $r | Add-Member treePrivateMB ([math]::Round($priv / 1MB, 1))
  $r | Add-Member treeWorkingSetMB ([math]::Round($ws / 1MB, 1))
  $r | Add-Member hostPrivateMB $hostPriv
  $r | Add-Member processes $n
  $r | Add-Member run $i
  $results += $r
  $p.WaitForExit(15000) | Out-Null
  Start-Sleep -Seconds 1
}
$results | ConvertTo-Json -Depth 3 | Set-Content -Encoding UTF8 $Out
