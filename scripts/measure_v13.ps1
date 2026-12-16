# Measures the running FlashCal v1.3 (read-only): private and working-set MB of FlashCal.exe and
# its whole WebView2 process tree, plus install size. Never starts, stops or touches the process.
param([string]$Out = "v13-metrics.json", [string]$V13Dir = "")
$ErrorActionPreference = "SilentlyContinue"
$all = Get-CimInstance Win32_Process | Select-Object ProcessId, ParentProcessId, Name, CommandLine
$root = $all | Where-Object { $_.Name -eq "FlashCal.exe" } | Select-Object -First 1
if (-not $root) { @{ running = $false } | ConvertTo-Json | Set-Content $Out; exit }
$ids = New-Object System.Collections.Generic.HashSet[int]
[void]$ids.Add([int]$root.ProcessId)
do {
  $added = $false
  foreach ($p in $all) { if ($ids.Contains([int]$p.ParentProcessId) -and -not $ids.Contains([int]$p.ProcessId)) { [void]$ids.Add([int]$p.ProcessId); $added = $true } }
} while ($added)
$rows = @()
foreach ($id in $ids) {
  $gp = Get-Process -Id $id
  if (-not $gp) { continue }
  $cmd = ($all | Where-Object { $_.ProcessId -eq $id }).CommandLine
  $type = "host"
  if ($cmd -match "--type=([a-z\-]+)") { $type = $Matches[1] } elseif ($gp.ProcessName -eq "msedgewebview2") { $type = "browser" }
  $rows += [pscustomobject]@{ pid = $id; name = $gp.ProcessName; type = $type; privateMB = [math]::Round($gp.PrivateMemorySize64 / 1MB, 1); workingSetMB = [math]::Round($gp.WorkingSet64 / 1MB, 1) }
}
$exe = (Get-Process -Id $root.ProcessId).Path
$dir = Split-Path $exe
$size = (Get-ChildItem $dir -Recurse -File | Measure-Object Length -Sum).Sum
$res = [pscustomobject]@{
  running = $true
  exePath = "<v1.3 install>\" + (Split-Path $exe -Leaf)
  exeMB = [math]::Round((Get-Item $exe).Length / 1MB, 2)
  installFolderMB = [math]::Round($size / 1MB, 1)
  processCount = $rows.Count
  totalPrivateMB = [math]::Round(($rows | Measure-Object privateMB -Sum).Sum, 1)
  totalWorkingSetMB = [math]::Round(($rows | Measure-Object workingSetMB -Sum).Sum, 1)
  hostPrivateMB = ($rows | Where-Object { $_.name -eq "FlashCal" }).privateMB
  processes = $rows
  measuredAt = (Get-Date).ToString("s")
}
$res | ConvertTo-Json -Depth 4 | Set-Content -Encoding UTF8 $Out
