# Plays BookMyFlight end to end in headless Chrome (DevTools protocol) against its own
# temporary Switch Server (SWITCH_DEMO=1, its own data folder), so no booking touches your real ledger.
# Usage: powershell -NoProfile -ExecutionPolicy Bypass -File scripts\flight_walkthrough.ps1
# Port 8080 must be free: stop the running server first. Needs target\debug\switch_server.exe (cargo build).
# Report: %TEMP%\flight_walk_report.txt   Screenshots: %TEMP%\flight_shots\*.png
$crate = Split-Path -Parent $PSScriptRoot
$stamp = Get-Date -Format "yyyyMMdd_HHmmss"
$work = Join-Path $env:TEMP "flight_walk_$stamp"
$shots = Join-Path $env:TEMP "flight_shots"
$report = Join-Path $env:TEMP "flight_walk_report.txt"
if (Test-Path $report) { Remove-Item $report -Force }
foreach ($port in 8080, 9334) {
  if (Get-NetTCPConnection -LocalPort $port -State Listen -ErrorAction SilentlyContinue) {
    "port $port is already in use; stop the running server (and old test browsers) first" | Set-Content $report; Get-Content $report; exit 1
  }
}
if (Test-Path $shots) { Remove-Item $shots -Recurse -Force -ErrorAction SilentlyContinue }
New-Item -ItemType Directory $work, $shots -Force | Out-Null
Copy-Item -Recurse (Join-Path $crate "public") $work
Copy-Item (Join-Path $crate "ghost_dataset.json") $work

$log = New-Object System.Collections.Generic.List[string]
$events = New-Object System.Collections.Generic.List[string]
$script:ws = $null
$script:id = 0

function Send-Cdp([string]$method, $params = @{}) {
  $script:id++
  $msg = @{ id = $script:id; method = $method; params = $params } | ConvertTo-Json -Depth 10 -Compress
  $bytes = [Text.Encoding]::UTF8.GetBytes($msg)
  $script:ws.SendAsync([ArraySegment[byte]]::new($bytes), [Net.WebSockets.WebSocketMessageType]::Text, $true, [Threading.CancellationToken]::None).Wait()
  $buffer = New-Object byte[] 1048576
  while ($true) {
    $ms = New-Object IO.MemoryStream
    do {
      $task = $script:ws.ReceiveAsync([ArraySegment[byte]]::new($buffer), [Threading.CancellationToken]::None)
      if (-not $task.Wait(120000)) { throw "CDP $method got no reply within 120 s" }
      $res = $task.Result
      $ms.Write($buffer, 0, $res.Count)
    } while (-not $res.EndOfMessage)
    $reply = [Text.Encoding]::UTF8.GetString($ms.ToArray()) | ConvertFrom-Json
    if ($reply.id -eq $script:id) {
      if ($reply.error) { throw "CDP $method failed: $($reply.error.message)" }
      return $reply.result
    }
    if ($reply.method -eq 'Runtime.exceptionThrown') { $events.Add("EXCEPTION: " + $reply.params.exceptionDetails.exception.description) }
    if ($reply.method -eq 'Runtime.consoleAPICalled' -and $reply.params.type -in @('error', 'warning')) {
      $events.Add("console." + $reply.params.type + ": " + (($reply.params.args | ForEach-Object { $_.value }) -join ' '))
    }
  }
}
function Eval([string]$js) {
  $r = Send-Cdp 'Runtime.evaluate' @{ expression = $js; awaitPromise = $true; returnByValue = $true }
  if ($r.exceptionDetails) { throw "JS failed: $($r.exceptionDetails.exception.description) in: $($js.Substring(0, [Math]::Min(120, $js.Length)))" }
  return $r.result.value
}
function Shot([string]$name) {
  $r = Send-Cdp 'Page.captureScreenshot' @{ format = 'png' }
  [IO.File]::WriteAllBytes((Join-Path $shots "$name.png"), [Convert]::FromBase64String($r.data))
}
function Size([int]$w, [int]$h, [bool]$mobile) { $null = Send-Cdp 'Emulation.setDeviceMetricsOverride' @{ width = $w; height = $h; deviceScaleFactor = 1; mobile = $mobile } }

# Page-side helpers, injected after every navigation.
$helpers = @'
window.__f = {
  wait: (ms) => new Promise((r) => setTimeout(r, ms)),
  async until(fn, ms = 20000) { const t0 = Date.now(); while (Date.now() - t0 < ms) { try { if (fn()) return true; } catch (e) {} await this.wait(60); } return false; },
  text: (sel) => { const e = document.querySelector(sel); return e ? e.textContent.trim() : null; },
  vis: (sel) => { const e = document.querySelector(sel); return !!e && !e.hidden && e.getBoundingClientRect().width > 0; },
  set(sel, value) { const e = document.querySelector(sel); e.value = value; e.dispatchEvent(new Event("input", { bubbles: true })); },
  pillar: (name) => document.querySelector('[data-pillar="' + name + '"]').dataset.state + " | " + document.querySelector('[data-pillar="' + name + '"] .pillar-live').textContent,
};
'@
function Open([string]$url) {
  $null = Send-Cdp 'Page.navigate' @{ url = $url }
  Start-Sleep -Milliseconds 1200
  $null = Eval "new Promise((r) => { const t0 = Date.now(); const f = () => (document.readyState === 'complete' || Date.now() - t0 > 30000) ? r(true) : setTimeout(f, 100); f(); })"
  $null = Eval $helpers
}
# A real mouse click at the centre of an element.
function Click([string]$sel) {
  $g = Eval ('(() => { const el = document.querySelector("' + $sel + '"); el.scrollIntoView({ block: "center" }); const r = el.getBoundingClientRect(); const x = r.left + r.width / 2, y = r.top + r.height / 2; const hit = document.elementFromPoint(x, y); return { x, y, top: el === hit || el.contains(hit) }; })()')
  if (-not $g.top) { $events.Add("CLICK COVERED: $sel") }
  foreach ($type in 'mouseMoved', 'mousePressed', 'mouseReleased') {
    $null = Send-Cdp 'Input.dispatchMouseEvent' @{ type = $type; x = $g.x; y = $g.y; button = 'left'; clickCount = 1 }
  }
}
# After a click that navigates, the old page's JavaScript context disappears; poll until the new path is up.
function WaitPath([string]$path, [int]$seconds = 20) {
  for ($i = 0; $i -lt $seconds * 4; $i++) {
    Start-Sleep -Milliseconds 250
    try { if ((Eval 'location.pathname') -eq $path -and (Eval 'document.readyState') -eq 'complete') { $null = Eval $helpers; return $true } } catch { }
  }
  return $false
}
function Master { $p = Join-Path $work 'master.dat'; if (-not (Test-Path $p)) { return @() }; $fs = [IO.File]::Open($p, 'Open', 'Read', 'ReadWrite'); try { $r = New-Object IO.StreamReader $fs; return @(($r.ReadToEnd() -split "`n") | Where-Object { $_ -ne '' }) } finally { $fs.Dispose() } }
function Check([string]$label, $ok, [string]$detail = '') { $log.Add(("{0}: {1}{2}" -f $label, $(if ($ok) { 'PASS' } else { 'FAIL' }), $(if ($detail) { " ($detail)" } else { '' }))) }

$server = $null
$chrome = $null
try {
  $env:SWITCH_DEMO = '1'
  $server = Start-Process -FilePath (Join-Path $crate "target\debug\switch_server.exe") -WorkingDirectory $work `
    -RedirectStandardOutput "$work\server.out" -RedirectStandardError "$work\server.err" -PassThru -WindowStyle Hidden
  Remove-Item Env:SWITCH_DEMO
  Start-Sleep -Seconds 3
  $chromeExe = "$env:ProgramFiles\Google\Chrome\Application\chrome.exe"
  $chrome = Start-Process -FilePath $chromeExe -PassThru -WindowStyle Hidden `
    -ArgumentList "--headless=new --disable-gpu --no-first-run --no-default-browser-check --remote-debugging-port=9334 --user-data-dir=`"$work\profile`" about:blank"
  $target = $null
  for ($i = 0; $i -lt 30 -and -not $target; $i++) {
    Start-Sleep -Milliseconds 500
    try { $target = (Invoke-RestMethod -UseBasicParsing "http://127.0.0.1:9334/json/list") | Where-Object { $_.type -eq 'page' } | Select-Object -First 1 } catch {}
  }
  if (-not $target) { throw "no DevTools target" }
  $script:ws = New-Object Net.WebSockets.ClientWebSocket
  $script:ws.ConnectAsync([Uri]$target.webSocketDebuggerUrl, [Threading.CancellationToken]::None).Wait()
  $null = Send-Cdp 'Runtime.enable'
  $null = Send-Cdp 'Page.enable'
  Size 1280 900 $false
  $utc = (Get-Date).ToUniversalTime()
  $inv = [Globalization.CultureInfo]::InvariantCulture
  $isoDate = $utc.AddDays(7).ToString('yyyy-MM-dd', $inv)
  # ---- 1. A clean customer page: no internals on screen ----
  Open "http://127.0.0.1:8080/flight/ui"
  $null = Eval '__f.until(() => document.querySelectorAll("#search-results .flight-card").length === 12 && document.querySelector("#bookings-status").dataset.tone === "ok", 30000)'
  Shot "f01-landing"
  Check "PAGE: served at /flight/ui, titled BookMyFlight, system fonts only" ((Eval 'document.title') -eq 'BookMyFlight' -and (Eval '__f.text(".brand-name")') -eq 'BookMyFlight' -and (Eval '[...document.querySelectorAll("link[href], script[src]")].every((e) => (e.getAttribute("href") || e.getAttribute("src")).startsWith("/"))'))
  $visible = Eval 'document.body.innerText'
  $leaks = @('Guard', 'Gateway', 'Translator', 'Black Box', 'Connector', 'Brain', 'X-App-Id', 'master.dat', 'write access', 'read-only', 'Range Map', 'offset', 'forged', 'No header', 'Switch Server', 'WAL', 'Acting as') | Where-Object { $visible -match [regex]::Escape($_) }
  Check "CLEAN: no pillars, Guard, policy, header, master.dat, Brain, log or probe text on screen" ($leaks.Count -eq 0) ("found: " + ($leaks -join ', '))
  Check "CLEAN: none of the old debug panels exist in the page" ((Eval 'document.querySelectorAll(".pillar, #probes-body, #proof, #trans-body, #log-list, #identity-group, #policy-badge, .tiles, #token-manual").length') -eq 0)
  Check "SWITCH: header has the Phantom Peace | BookMyFlight pill, current marked" ((Eval '(() => { const l = [...document.querySelectorAll(".app-switch-link")]; return l.length === 2 && l[0].getAttribute("href") === "/" && l[1].getAttribute("href") === "/flight/ui" && l[1].classList.contains("is-current"); })()'))
  Check "TICKETS: a fresh server shows Booked Tickets (Total: 0) and an empty message" ((Eval '__f.text("#tickets-title")') -eq 'Booked Tickets (Total: 0)' -and (Eval '__f.text("#tickets-list .empty")') -like 'No tickets*')
  # ---- 2. Search really filters ----
  function Search([string]$from, [string]$to) {
    $null = Eval ('__f.set("#search-from", "' + $from + '"); __f.set("#search-to", "' + $to + '"); true')
    Click '#search-form button[type=submit]'
    return (Eval 'document.querySelectorAll("#search-results .flight-card").length')
  }
  Check "SEARCH: all 12 flights are listed before filtering" ((Eval 'document.querySelectorAll("#search-results .flight-card").length') -eq 12)
  $counts = [ordered]@{ 'DEL->'= (Search 'DEL' ''); 'BOM (to)' = (Search '' 'BOM'); 'DEL->BOM' = (Search 'DEL' 'BOM'); 'BLR (from)' = (Search 'blr' ''); 'MAA' = (Search 'MAA' ''); 'HYD' = (Search 'HYD' ''); 'CCU (to)' = (Search '' 'CCU'); 'XXX' = (Search 'XXX' '') }
  $counts.GetEnumerator() | ForEach-Object { $log.Add("    search $($_.Key) = $($_.Value)") }
  Check "SEARCH: typing DEL, BOM, BLR, MAA, HYD or CCU filters to the matching flights" ($counts['DEL->'] -eq 5 -and $counts['BOM (to)'] -eq 5 -and $counts['DEL->BOM'] -eq 3 -and $counts['BLR (from)'] -eq 2 -and $counts['MAA'] -eq 1 -and $counts['HYD'] -eq 1 -and $counts['CCU (to)'] -eq 1) (($counts.GetEnumerator() | ForEach-Object { "$($_.Key)=$($_.Value)" }) -join ' ')
  Check "SEARCH: an unknown airport says so politely" ((Eval '__f.text("#search-results .empty")') -like 'No flights match*')
  $null = Search 'DEL' 'BOM'
  Check "SEARCH: every result row matches the typed route" ((Eval '[...document.querySelectorAll("#search-results .flight-route")].every((e) => e.textContent === "DEL \u2192 BOM")'))
  Click '#search-reset'
  Check "SEARCH: Show All Flights clears the boxes and lists all 12 again" ((Eval 'document.querySelectorAll("#search-results .flight-card").length') -eq 12 -and (Eval 'document.querySelector("#search-from").value') -eq '' -and (Eval 'document.querySelector("#search-to").value') -eq '')
  $null = Search 'DEL' 'BOM'
  Click '#search-results .flight-card:first-child button'
  Check "SEARCH: Select pre-fills flight number, route, date and amount" (((Eval 'document.querySelector("#f-flightNumber").value') -eq 'BM402') -and ((Eval 'document.querySelector("#f-origin").value') -eq 'DEL') -and ((Eval 'document.querySelector("#f-destination").value') -eq 'BOM') -and ((Eval 'document.querySelector("#f-date").value') -eq $isoDate) -and ((Eval 'document.querySelector("#f-amount").value') -eq '129'))
  # ---- 3. A family books on one flight ----
  function Book([string]$name, [string]$seat) {
    $null = Eval ('__f.set("#f-name", "' + $name + '"); __f.set("#f-seat", "' + $seat + '"); document.querySelector("#banner").hidden = true; true')
    Click '#book-button'
    $null = Eval '__f.until(() => !document.querySelector("#banner").hidden && !document.querySelector("#book-button").disabled, 20000)'
    $null = Eval '__f.until(() => document.querySelector("#bookings-status").dataset.tone === "ok" || document.querySelector("#banner").dataset.tone !== "ok", 20000)'
    Start-Sleep -Milliseconds 300
  }
  Book 'Asha Rao' '14A'
  Shot "f02-first-ticket"
  Check "BOOK: first booking succeeds and the banner names the booking ref" ((Eval '(() => { const b = document.querySelector("#banner"); return !b.hidden && b.dataset.tone === "ok" && b.textContent.includes("Booking ref #1") && b.textContent.includes("Asha Rao"); })()'))
  Check "FAMILY: only name and seat cleared; flight, route, date and amount stay filled" (((Eval 'document.querySelector("#f-name").value') -eq '') -and ((Eval 'document.querySelector("#f-seat").value') -eq '') -and ((Eval 'document.querySelector("#f-flightNumber").value') -eq 'BM402') -and ((Eval 'document.querySelector("#f-origin").value') -eq 'DEL') -and ((Eval 'document.querySelector("#f-destination").value') -eq 'BOM') -and ((Eval 'document.querySelector("#f-date").value') -eq $isoDate) -and ((Eval 'document.querySelector("#f-amount").value') -eq '129'))
  Check "FAMILY: focus returns to Passenger name" ((Eval 'document.activeElement.id') -eq 'f-name')
  $file = Master
  Check "BOOK: the ticket is really in master.dat on disk" ($file -contains "[1] | [flight] | [Asha Rao -> Seat 14A, flight BM402 DEL-BOM on $isoDate]") ("lines: " + $file.Count)
  Book 'Meera Iyer' '14B'
  Book 'Kabir Rao' '14C'
  Shot "f03-family"
  Check "FAMILY: three passengers booked on the same flight, master.dat has three lines" ((Master).Count -eq 3)
  Check "TICKETS: the heading reads Booked Tickets (Total: 3)" ((Eval '__f.text("#tickets-title")') -eq 'Booked Tickets (Total: 3)')
  Check "TICKETS: three boarding passes, newest first, each with ref, name, seat, flight, route, date and amount" ((Eval ('(() => { const p = [...document.querySelectorAll("#tickets-list .pass")]; if (p.length !== 3) return false; const t = p[0].textContent; return p[0].querySelector(".pass-ref").textContent === "#3" && p[2].querySelector(".pass-ref").textContent === "#1" && t.includes("KABIR RAO") === false && /Kabir Rao/i.test(t) && t.includes("14C") && t.includes("BM402") && t.includes("DEL") && t.includes("BOM") && t.includes("' + $isoDate + '") && t.includes("$129.00"); })()')))
  Check "MY BOOKINGS: the same three tickets are listed as rows" ((Eval 'document.querySelectorAll("#bookings-list .booking-row").length') -eq 3 -and (Eval '__f.text("#bookings-list .booking-row .who")') -eq 'Kabir Rao')
  Check "CLEAN: the booking screens still show no internals after booking" ((Eval 'document.body.innerText') -notmatch 'master\.dat|Brain|Range Map|offset|X-App-Id|raw_file_data|Guard')
  # ---- 4. A bad booking: polite banner, nothing written ----
  $before = (Master).Count
  $null = Eval '__f.set("#f-name","Test Person"); __f.set("#f-seat","99Z"); document.querySelector("#banner").hidden = true; true'
  Click '#book-button'
  $null = Eval '__f.until(() => !document.querySelector("#banner").hidden && !document.querySelector("#book-button").disabled, 20000)'
  Shot "f04-invalid"
  Check "ERROR: a bad seat gets a plain banner with no codes, HTTP numbers or internals" ((Eval '(() => { const b = document.querySelector("#banner"); return !b.hidden && b.dataset.tone === "warn" && /check the booking details/i.test(b.textContent) && !/BOOKING_INVALID|HTTP|Translator|Guard|request/i.test(b.textContent); })()'))
  Check "ERROR: nothing was written and the entered name and seat are kept for fixing" ((Master).Count -eq $before -and ((Eval 'document.querySelector("#f-name").value') -eq 'Test Person') -and (Eval '__f.text("#tickets-title")') -eq 'Booked Tickets (Total: 3)')
  $null = Eval '__f.set("#f-name",""); __f.set("#f-seat",""); document.querySelector("#banner").hidden = true; true'
  # ---- 5. Refresh really re-fetches ----
  $null = Eval ('(async () => { const t = (await (await fetch("/flight/demo-tokens")).json()).tokens.flight; const r = await fetch("/flight/book", { method: "POST", headers: { "X-App-Id": t, "Content-Type": "application/json" }, body: JSON.stringify({ passenger_name: "Walk In", seat: "20D", amount: 99, flight_number: "BM418", origin: "DEL", destination: "BOM", date: "' + $isoDate + '" }) }); return r.status; })()')
  Check "REFRESH: a booking made behind the page's back is not shown yet" ((Eval 'document.querySelectorAll("#bookings-list .booking-row").length') -eq 3)
  Click '#bookings-refresh'
  $loading = Eval '(() => document.querySelector("#bookings-status").textContent + "|" + document.querySelector("#bookings-refresh").disabled + "|" + document.querySelector("#bookings-list").classList.contains("is-loading"))()'
  Check "REFRESH: pressing it shows a loading state at once" ($loading -like 'Refreshing*|true|true') $loading
  $null = Eval '__f.until(() => /^Updated/.test(document.querySelector("#bookings-status").textContent), 20000)'
  Check "REFRESH: then it says Updated, and the new booking appears in both lists" ((Eval '__f.text("#bookings-status")') -like 'Updated *' -and (Eval 'document.querySelectorAll("#bookings-list .booking-row").length') -eq 4 -and (Eval 'document.querySelectorAll("#tickets-list .pass").length') -eq 4 -and (Eval '__f.text("#tickets-title")') -eq 'Booked Tickets (Total: 4)')
  $null = Eval '(async () => { const t = (await (await fetch("/flight/demo-tokens")).json()).tokens.flight; await fetch("/flight/book", { method: "POST", headers: { "X-App-Id": t, "Content-Type": "application/json" }, body: JSON.stringify({ passenger_name: "Late Guest", seat: "21A", amount: 80 }) }); })()'
  Click '#tickets-refresh'
  $null = Eval '__f.until(() => document.querySelectorAll("#tickets-list .pass").length === 5, 20000)'
  Check "REFRESH: the Refresh button beside the tickets works too (a legacy booking shows with dashes, not blanks)" ((Eval 'document.querySelectorAll("#tickets-list .pass").length') -eq 5 -and (Eval '__f.text("#tickets-list .pass:first-child .pass-facts")') -match '\u2014')
  Shot "f05-refreshed"
  # ---- 6. A reload: the tickets are the server's, not the page's ----
  Open "http://127.0.0.1:8080/flight/ui"
  $null = Eval '__f.until(() => document.querySelectorAll("#tickets-list .pass").length === 5, 30000)'
  Check "RELOAD: a fresh page lists all five tickets" ((Eval 'document.querySelectorAll("#tickets-list .pass").length') -eq 5 -and (Eval '__f.text("#tickets-title")') -eq 'Booked Tickets (Total: 5)')
  Shot "f06-reloaded"
  # ---- 7. Responsive ----
  Size 820 1000 $false
  Start-Sleep -Milliseconds 400
  Check "RESPONSIVE: no sideways scrolling at 820 px" ((Eval 'document.documentElement.scrollWidth') -le 820)
  Shot "f08-tablet"
  Size 360 740 $true
  Start-Sleep -Milliseconds 400
  $sw = Eval 'document.documentElement.scrollWidth'
  Check "RESPONSIVE: no sideways scrolling at 360 px" ($sw -le 360) "scrollWidth=$sw"
  Check "RESPONSIVE: the Book Flight button is full width and tall enough to tap" ((Eval '(() => { const r = document.querySelector("#book-button").getBoundingClientRect(); return r.height >= 44 && r.width > 280; })()'))
  Shot "f09-phone"
  Size 1280 900 $false
  # ---- 10. Switching apps, both ways, on the same server ----
  Open "http://127.0.0.1:8080/"
  $null = Eval '__f.until(() => document.querySelector(".scene-choose.is-visible"), 20000)'
  $pill = Eval '(() => { const p = document.querySelector(".app-switch-pill"); const r = p.getBoundingClientRect(); const panel = document.querySelector(".choose-panel").getBoundingClientRect(); const cc = document.querySelector("#cc-toggle").getBoundingClientRect(); return JSON.stringify({ w: Math.round(r.width), h: Math.round(r.height), href: p.getAttribute("href"), hit: Math.round(Math.max(r.height, 44)), overlapsPanel: r.bottom > panel.top && r.right > panel.left && r.left < panel.right, overlapsCC: r.right > cc.left && r.left < cc.right && r.bottom > cc.top && r.top < cc.bottom, topRight: r.right > innerWidth * 0.6 && r.top < 60 }); })()'
  $pillInfo = $pill | ConvertFrom-Json
  Shot "f10-phantom-peace-with-pill"
  Check "SWITCH: Phantom Peace has a tiny pill in the top-right corner linking to /flight/ui" ($pillInfo.href -eq '/flight/ui' -and $pillInfo.w -le 160 -and $pillInfo.h -le 34 -and $pillInfo.topRight) $pill
  Check "SWITCH: the pill covers neither the Phantom Peace panel nor the CC and Sound controls" (-not $pillInfo.overlapsPanel -and -not $pillInfo.overlapsCC)
  Check "SWITCH: Phantom Peace itself is unchanged (Step 1 shown, Enter the night present)" ((Eval '__f.vis(".scene-choose.is-visible .choose-panel") && !!document.querySelector("#step1-continue")'))
  Click '.app-switch-pill'
  $landed = WaitPath '/flight/ui'
  Check "SWITCH: clicking it lands on BookMyFlight" ($landed -and (Eval 'document.title') -eq 'BookMyFlight')
  Click '.app-switch-link:first-child'
  $back = WaitPath '/'
  Check "SWITCH: and the pill on BookMyFlight leads back to Phantom Peace" ($back -and (Eval '!!document.querySelector("#step1-continue")'))
  Size 360 740 $true
  Open "http://127.0.0.1:8080/"
  Start-Sleep -Milliseconds 600
  $pillPhone = (Eval '(() => { const p = document.querySelector(".app-switch-pill").getBoundingClientRect(); const c = document.querySelector("#audio-toggle").getBoundingClientRect(); const k = document.querySelector("#cc-toggle").getBoundingClientRect(); return JSON.stringify({ w: Math.round(p.width), inView: p.left >= 0 && p.right <= innerWidth, noOverlap: p.right <= k.left + 1 && k.right <= c.left + 1, scroll: document.documentElement.scrollWidth }); })()') | ConvertFrom-Json
  Check "SWITCH: on a 360 px phone the pill shrinks to an icon, stays on screen, overlaps nothing, and the page does not scroll sideways" ($pillPhone.inView -and $pillPhone.noOverlap -and $pillPhone.scroll -le 360) ($pillPhone | ConvertTo-Json -Compress)
  Shot "f11-phone-phantom-peace"
  Size 1280 900 $false

  # ---- 11. The Ghost app on the same server still answers ----
  Open "http://127.0.0.1:8080/flight/ui"
  $ghost = Eval '(async () => { const r = await fetch("/ghost?demo=true", { method: "POST", headers: { "Content-Type": "application/json" }, body: JSON.stringify({ query: "I was bullied at school" }) }); const j = await r.json(); return JSON.stringify({ s: r.status, theme: j.theme, verse: j.chapter + "." + j.verse, chant: typeof j.chant === "string" && j.healing_message.endsWith(j.chant) }); })()'
  $g = $ghost | ConvertFrom-Json
  Check "GHOST: on the same server, Phantom Peace still answers (cruelty, 2.23, with the chant)" ($g.s -eq 200 -and $g.theme -eq 'cruelty' -and $g.verse -eq '2.23' -and $g.chant) $ghost
  $nodemo = Eval '(async () => { const r = await fetch("/ghost", { method: "POST", headers: { "Content-Type": "application/json" }, body: "{}" }); return r.status; })()'
  Check "GHOST: without the demo flag or a token it is still 401" ($nodemo -eq 401)
} catch {
  $log.Add("ERROR: " + $_.Exception.Message)
} finally {
  if ($script:ws) { try { $script:ws.Dispose() } catch {} }
  Get-CimInstance Win32_Process | Where-Object { $_.Name -eq "chrome.exe" -and $_.CommandLine -like "*$work*" } |
    ForEach-Object { Stop-Process -Id $_.ProcessId -Force -ErrorAction SilentlyContinue }
  if ($server -and -not $server.HasExited) { Stop-Process -Id $server.Id -Force; $null = $server.WaitForExit(5000) }
  $log.Add("--- page errors and warnings: " + $events.Count)
  $events | ForEach-Object { $log.Add("    " + $_) }
  $fails = @($log | Where-Object { $_ -match ': FAIL' }).Count
  $log.Add("--- checks failed: $fails")
  $log | Set-Content $report
  Get-Content $report
}
