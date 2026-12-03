# Runs public/selftest.html in headless Chrome against a temporary server.
# Usage: powershell -NoProfile -ExecutionPolicy Bypass -File scripts\selftest.ps1
#        add -UseRunningServer to test the server already listening on port 8080 instead
# Writes the result to %TEMP%\story_selftest_report.txt and prints it.
param([switch]$UseRunningServer)
$crate = Split-Path -Parent $PSScriptRoot
$work = Join-Path $env:TEMP ("story_selftest_" + (Get-Date -Format "yyyyMMdd_HHmmss"))
$report = Join-Path $env:TEMP "story_selftest_report.txt"
if (Test-Path $report) { Remove-Item $report -Force }
$lines = New-Object System.Collections.Generic.List[string]
$useRunning = [bool]$UseRunningServer
$BaseUrl = "http://127.0.0.1:8080"

if (-not $useRunning -and (Get-NetTCPConnection -LocalPort 8080 -State Listen -ErrorAction SilentlyContinue)) {
  "port 8080 is already in use; stop the other server first, or pass -UseRunningServer" | Set-Content $report
  Get-Content $report
  exit 1
}

New-Item -ItemType Directory $work | Out-Null
$server = $null
if (-not $useRunning) {
  Copy-Item -Recurse (Join-Path $crate "public") $work
  $server = Start-Process -FilePath (Join-Path $crate "target\debug\switch_server.exe") -WorkingDirectory $work `
    -RedirectStandardOutput "$work\server.out" -RedirectStandardError "$work\server.err" -PassThru -WindowStyle Hidden
}
try {
  if ($server) { Start-Sleep -Seconds 3 }
  $chrome = "$env:ProgramFiles\Google\Chrome\Application\chrome.exe"
  $args = "--headless=new --disable-gpu --no-first-run --no-default-browser-check --user-data-dir=`"$work\profile`" " +
          "--enable-logging=stderr --v=0 --virtual-time-budget=30000 --dump-dom $BaseUrl/selftest.html"
  $p = Start-Process -FilePath $chrome -ArgumentList $args -RedirectStandardOutput "$work\dom.html" `
    -RedirectStandardError "$work\chrome.err" -PassThru -WindowStyle Hidden
  if (-not $p.WaitForExit(90000)) { Stop-Process -Id $p.Id -Force; $lines.Add("chrome timed out") }
  $dom = [string](Get-Content "$work\dom.html" -Raw -Encoding UTF8)
  $lines.Add("summary: " + [regex]::Match($dom, 'id="summary">([^<]*)<').Groups[1].Value)
  $lines.Add("pass lines: " + ([regex]::Matches($dom, 'class="pass"')).Count)
  [regex]::Matches($dom, 'class="fail">([^<]*)<') | ForEach-Object { $lines.Add("FAILED: " + [Net.WebUtility]::HtmlDecode($_.Groups[1].Value)) }
  Get-Content "$work\chrome.err" -ErrorAction SilentlyContinue | Select-String "Uncaught|SyntaxError|ReferenceError|TypeError" |
    ForEach-Object { $lines.Add("CONSOLE: " + ($_.Line -replace '^\[[^\]]*\]\s*', '')) }
} finally {
  if ($server -and -not $server.HasExited) { Stop-Process -Id $server.Id -Force; $null = $server.WaitForExit(5000) }
  Get-CimInstance Win32_Process | Where-Object { $_.Name -eq "chrome.exe" -and $_.CommandLine -like "*$work*" } |
    ForEach-Object { Stop-Process -Id $_.ProcessId -Force -ErrorAction SilentlyContinue }
}
if (-not $useRunning) { $lines.Add("leftover switch_server: " + ((Get-Process -Name switch_server -ErrorAction SilentlyContinue | Measure-Object).Count)) }
$lines | Set-Content $report
Get-Content $report
