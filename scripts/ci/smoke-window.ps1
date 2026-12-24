# GitHub Actions: the built program is started from a folder of its own (portable mode), its window must appear and the
# program must stay; a screenshot is kept. Only the process started here is stopped.
#   ./scripts/ci/smoke-window.ps1 -Exe dist/d256Shell/d256Shell.exe
param([Parameter(Mandatory)][string]$Exe)
$ErrorActionPreference = 'Stop'
$dir = Join-Path $env:RUNNER_TEMP 'd256-smoke'
New-Item -ItemType Directory -Force (Join-Path $dir 'data') | Out-Null
Copy-Item $Exe (Join-Path $dir 'd256Shell.exe')
$p = Start-Process (Join-Path $dir 'd256Shell.exe') -PassThru
try {
  $title = ''
  for ($i = 0; $i -lt 120 -and -not $p.HasExited; $i++) {
    Start-Sleep -Milliseconds 500
    $p.Refresh()
    $title = $p.MainWindowTitle
    if ($title -like '*d256*') { break }
  }
  if ($p.HasExited) { throw "the program ended with code $($p.ExitCode)" }
  if ($title -notlike '*d256*') { throw "no window of the program (title: '$title')" }
  Start-Sleep -Seconds 10
  if ($p.HasExited) { throw "the program ended with code $($p.ExitCode) after its window appeared" }
  # the page is up: WebView2 made its folder, the program its log
  foreach ($d in 'data\webview', 'data\logs') { if (-not (Test-Path (Join-Path $dir $d))) { throw "no $d" } }
  New-Item -ItemType Directory -Force ci-logs | Out-Null
  try { ./scripts/ci/screenshot.ps1 -Path ci-logs/window.png } catch { Write-Host "no screenshot: $_" }
  Write-Host "OK: window '$title'"
} finally {
  if (-not $p.HasExited) { Stop-Process -Id $p.Id -Force }
}
