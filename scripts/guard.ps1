# Runs cargo below normal priority on as many threads as memory allows, half of them at most.
# If memory runs low it stops and carries on with fewer threads; what was finished stays finished.
# Writes each crate's peak compiler memory to target\memory.txt.
$min = 600
Set-Location (Split-Path $PSScriptRoot)
function Get-Room { $o = Get-CimInstance Win32_PerfFormattedData_PerfOS_Memory; [int][math]::Min($o.AvailableMBytes, ($o.CommitLimit - $o.CommittedBytes) / 1MB) }
# Give another app that just started a moment to settle.
for ($i = 0; $i -lt 10 -and (Get-Room) -lt 1800; $i++) { Start-Sleep -Seconds 3 }
# The largest crates need about 1 GB each, most far less.
$jobs = [int][math]::Max(1, [math]::Min([Environment]::ProcessorCount / 2, [math]::Floor(((Get-Room) - 800) / 600)))
if ($env:CARBON_JOBS) { $jobs = [int]$env:CARBON_JOBS }
$peak = @{}; $lowest = 1e9; $said = @()
while ($true) {
  $env:CARGO_BUILD_JOBS = [string]$jobs; $said += $jobs
  $p = Start-Process cargo -ArgumentList $args -NoNewWindow -PassThru
  $null = $p.Handle
  $p.PriorityClass = 'BelowNormal'
  $low = 0; $stop = $false
  while (-not $p.HasExited) {
    Start-Sleep -Milliseconds 1000
    $room = Get-Room
    if ($room -lt $lowest) { $lowest = $room }
    foreach ($r in Get-CimInstance Win32_Process -Filter "Name='rustc.exe' or Name='link.exe'") {
      $n = if ($r.CommandLine -match '--crate-name (\S+)') { $matches[1] } else { $r.Name }
      $mb = [int]($r.PrivatePageCount / 1MB)
      if ($mb -gt $peak[$n]) { $peak[$n] = $mb }
    }
    if ($room -lt $min) { $low++ } else { $low = 0 }
    if ($low -ge 3) { $stop = $true; taskkill /T /F /PID $p.Id | Out-Null; $p.WaitForExit(); break }
  }
  if (-not $stop) { $p.WaitForExit(); $code = $p.ExitCode; break }
  if ($jobs -eq 1) { "GUARD: memory low ($room MB left) even on one thread, NOT BUILT"; $code = 77; break }
  "GUARD-NOTE: memory low ($room MB left), going on with fewer threads"
  $jobs = [int][math]::Max(1, [math]::Floor($jobs / 2)); Start-Sleep -Seconds 3
}
"lowest available: $lowest MB, threads: $($said -join ' then ')" | Set-Content target\memory.txt
$peak.GetEnumerator() | Sort-Object Value -Descending | ForEach-Object { "{0,6} MB  {1}" -f $_.Value, $_.Key } | Add-Content target\memory.txt
exit $code
