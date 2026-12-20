# Memory measurement of d256 Shell on Windows (run by hand, PowerShell 5.1+):
#   powershell -ExecutionPolicy Bypass -File scripts\measure-memory.ps1 -Label before
#   powershell -ExecutionPolicy Bypass -File scripts\measure-memory.ps1 -Label after
# Start the program yourself first (d256shell.exe), unlock the vault. The script asks you to bring the program into three
# states one after another (empty window, 1 tab, 5 tabs) and, after you press Enter, adds up the PRIVATE memory of the
# program and of every process of its WebView2 (msedgewebview2.exe whose parent chain leads to the program, or that was
# started with the program's WebView2 data folder). Nothing is sent anywhere; the result is printed and appended to
# memory-<Label>.csv next to the script.
param(
    [string]$Label = 'run',
    [string]$ProcessName = 'd256shell',
    [int]$SettleSeconds = 20
)
$ErrorActionPreference = 'Stop'

function Get-Tree([int]$rootPid) {
    $all = Get-CimInstance Win32_Process | Select-Object ProcessId, ParentProcessId, Name, CommandLine
    $byParent = $all | Group-Object ParentProcessId -AsHashTable -AsString
    $found = New-Object System.Collections.Generic.List[object]
    $queue = New-Object System.Collections.Generic.Queue[int]
    $queue.Enqueue($rootPid)
    $seen = @{}
    while ($queue.Count -gt 0) {
        $p = $queue.Dequeue()
        if ($seen.ContainsKey($p)) { continue }
        $seen[$p] = $true
        $me = $all | Where-Object { $_.ProcessId -eq $p } | Select-Object -First 1
        if ($me) { $found.Add($me) }
        if ($byParent.ContainsKey("$p")) { foreach ($c in $byParent["$p"]) { $queue.Enqueue([int]$c.ProcessId) } }
    }
    return $found
}

function Measure-App {
    $roots = @(Get-Process -Name $ProcessName -ErrorAction SilentlyContinue)
    if ($roots.Count -eq 0) { throw "The process '$ProcessName' is not running: start the program first." }
    $ids = New-Object System.Collections.Generic.HashSet[int]
    foreach ($r in $roots) { foreach ($p in (Get-Tree $r.Id)) { [void]$ids.Add([int]$p.ProcessId) } }
    $rows = @()
    foreach ($id in $ids) {
        $proc = Get-Process -Id $id -ErrorAction SilentlyContinue
        if (-not $proc) { continue }
        $rows += [pscustomobject]@{ Id = $id; Name = $proc.ProcessName; PrivateMB = [math]::Round($proc.PrivateMemorySize64 / 1MB, 1); WorkingSetMB = [math]::Round($proc.WorkingSet64 / 1MB, 1) }
    }
    return $rows
}

$states = @(
    @{ Key = 'empty'; Ask = 'Only the Home tab is open (close all other tabs).' },
    @{ Key = 'tab1'; Ask = 'Exactly ONE SSH tab is open (connected, prompt shown).' },
    @{ Key = 'tab5'; Ask = 'FIVE tabs are open (e.g. 5 SSH tabs to the test server).' }
)
$csv = Join-Path $PSScriptRoot "memory-$Label.csv"
$results = @()
foreach ($s in $states) {
    Write-Host ''
    Write-Host ("State '{0}': {1}" -f $s.Key, $s.Ask) -ForegroundColor Cyan
    [void](Read-Host 'Press Enter when ready')
    Write-Host ("Waiting {0} s for the memory to settle..." -f $SettleSeconds)
    Start-Sleep -Seconds $SettleSeconds
    $rows = Measure-App
    $total = ($rows | Measure-Object PrivateMB -Sum).Sum
    $web = ($rows | Where-Object { $_.Name -like 'msedgewebview2*' } | Measure-Object PrivateMB -Sum).Sum
    $app = ($rows | Where-Object { $_.Name -notlike 'msedgewebview2*' } | Measure-Object PrivateMB -Sum).Sum
    $count = ($rows | Measure-Object).Count
    $rows | Sort-Object PrivateMB -Descending | Format-Table -AutoSize
    Write-Host ("Private total: {0} MB  (program {1} MB, WebView2 {2} MB, {3} processes)" -f $total, $app, $web, $count) -ForegroundColor Green
    $results += [pscustomobject]@{ Label = $Label; State = $s.Key; PrivateTotalMB = $total; ProgramMB = $app; WebView2MB = $web; Processes = $count; When = (Get-Date -Format 's') }
}
$results | Export-Csv -Path $csv -NoTypeInformation -Encoding UTF8
Write-Host ''
$results | Format-Table -AutoSize
Write-Host "Saved: $csv"
