# Plays the whole voice-first story in headless Chrome (DevTools protocol) against a temporary server.
# Usage: powershell -NoProfile -ExecutionPolicy Bypass -File scripts\walkthrough.ps1
# Report: %TEMP%\story_walk_report.txt   Screenshots: %TEMP%\story_shots\*.png
# Headless Chrome has no unlocked audio, so lines are mimed (lips move, captions show) at ?pace=fast.
# Add -UseRunningServer to play against the server already on port 8080 (it must run with SWITCH_DEMO=1).
param([switch]$UseRunningServer)
$crate = Split-Path -Parent $PSScriptRoot
$stamp = Get-Date -Format "yyyyMMdd_HHmmss"
$work = Join-Path $env:TEMP "story_walk_$stamp"
$shots = Join-Path $env:TEMP "story_shots"
$report = Join-Path $env:TEMP "story_walk_report.txt"
if (Test-Path $report) { Remove-Item $report -Force }
$ports = if ($UseRunningServer) { @(9333) } else { @(8080, 9333) }
foreach ($port in $ports) {
  if (Get-NetTCPConnection -LocalPort $port -State Listen -ErrorAction SilentlyContinue) {
    "port $port is already in use; stop the old test processes first (or pass -UseRunningServer)" | Set-Content $report; Get-Content $report; exit 1
  }
}
if (Test-Path $shots) { Remove-Item $shots -Recurse -Force -ErrorAction SilentlyContinue }
New-Item -ItemType Directory $work, $shots -Force | Out-Null
Copy-Item -Recurse (Join-Path $crate "public") $work
# The real Ghost Brain answers the counselling table through /ghost?demo=true.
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
  Add-Content -Path (Join-Path $work "progress.txt") -Value ((Get-Date -Format "HH:mm:ss") + " " + $js.Substring(0, [Math]::Min(110, $js.Length)))
  $r = Send-Cdp 'Runtime.evaluate' @{ expression = $js; awaitPromise = $true; returnByValue = $true }
  if ($r.exceptionDetails) { throw "JS failed: $($r.exceptionDetails.exception.description)" }
  return $r.result.value
}
function Shot([string]$name) {
  $r = Send-Cdp 'Page.captureScreenshot' @{ format = 'png' }
  [IO.File]::WriteAllBytes((Join-Path $shots "$name.png"), [Convert]::FromBase64String($r.data))
}
# Opens a story gate as a user would: a real mouse click at its centre, or a real
# Enter/Space key press on it. First checks nothing covers it.
function Gate([string]$sel, [int]$i, [string]$label, [string]$how) {
  $q = "document.querySelectorAll('$sel')[$i]"
  $null = Eval "__w.until(() => { const el = $q; return el && !el.hidden && !el.disabled && el.getBoundingClientRect().width > 0; }, 20000)"
  Start-Sleep -Milliseconds 400
  $g = Eval "(() => { const el = $q; const r = el.getBoundingClientRect(); const x = r.left + r.width / 2, y = r.top + r.height / 2; const hit = document.elementFromPoint(x, y); const cs = getComputedStyle(el); return { x, y, top: el === hit || el.contains(hit), z: cs.zIndex, pe: cs.pointerEvents, focused: document.activeElement === el }; })()"
  if ($how -eq 'mouse') {
    foreach ($type in 'mouseMoved', 'mousePressed', 'mouseReleased') {
      $null = Send-Cdp 'Input.dispatchMouseEvent' @{ type = $type; x = $g.x; y = $g.y; button = 'left'; clickCount = 1 }
    }
  } else {
    if (-not $g.focused) { $null = Eval "$q.focus()" }
    $key = if ($how -eq 'Enter') { @{ key = 'Enter'; code = 'Enter'; windowsVirtualKeyCode = 13; text = "`r" } } else { @{ key = ' '; code = 'Space'; windowsVirtualKeyCode = 32; text = ' ' } }
    $null = Send-Cdp 'Input.dispatchKeyEvent' ($key + @{ type = 'keyDown' })
    $null = Send-Cdp 'Input.dispatchKeyEvent' @{ type = 'keyUp'; key = $key.key; code = $key.code; windowsVirtualKeyCode = $key.windowsVirtualKeyCode }
  }
  $log.Add("GATE ${label}: under the pointer=$($g.top) z-index=$($g.z) pointer-events=$($g.pe) focused=$($g.focused) opened by=$how")
}
function Size([int]$w, [int]$h, [bool]$mobile) { $null = Send-Cdp 'Emulation.setDeviceMetricsOverride' @{ width = $w; height = $h; deviceScaleFactor = 1; mobile = $mobile } }

# Page-side helpers, injected after every navigation. They record every line
# given to screen readers and every mouth shape each character makes.
$helpers = @'
window.__w = {
  wait: (ms) => new Promise((r) => setTimeout(r, ms)),
  scene: () => document.querySelector('.scene:not([hidden])').dataset.step,
  sr: [],
  visemes: {},
  async until(fn, ms = 30000) { const t0 = Date.now(); while (Date.now() - t0 < ms) { try { if (fn()) return true; } catch (e) {} await this.wait(80); } return false; },
  async walkTo(step, ms = 90000) { return this.until(() => this.scene() === step, ms); },
  playerIn(sel) { const p = document.getElementById('player'); return !p.hidden && !!p.closest(sel); },
  anim: (sel) => { const el = document.querySelector(sel); return el ? getComputedStyle(el).animationName : 'missing'; },
  cues: (step) => [...document.querySelector(`[data-step=${step}]`).classList].filter((c) => c.startsWith('cue-')).join(' '),
  visible(sel) { const el = document.querySelector(sel); if (!el) return false; const r = el.getBoundingClientRect(); const cs = getComputedStyle(el); return r.width > 4 && r.height > 4 && cs.visibility !== 'hidden' && parseFloat(cs.opacity) > 0.05 && r.bottom > 0 && r.top < innerHeight; },
  srSince(n) { return this.sr.slice(n); },
  mood: () => document.body.dataset.mood,
  // The traveller's feet (the bottom of the avatar) are on the scene's road surface.
  // The traveller's feet are on the 10% line of the stage (the road in the picture).
  onRoad(step) {
    const scene = document.querySelector(`.scene[data-step=${step}]`).getBoundingClientRect();
    const feet = document.querySelector('#player .player-art').getBoundingClientRect().bottom;
    const line = scene.bottom - scene.height * 0.10;
    return `${Math.abs(feet - line) < scene.height * 0.07} (feet ${Math.round(feet)}px, 10% line ${Math.round(line)}px)`;
  },
};
new MutationObserver(() => { const t = document.getElementById('sr-live').textContent; if (t && __w.sr[__w.sr.length - 1] !== t) __w.sr.push(t); })
  .observe(document.getElementById('sr-live'), { childList: true, characterData: true, subtree: true });
setInterval(() => {
  document.querySelectorAll('[data-actor][data-viseme]').forEach((a) => {
    const key = a.dataset.mentor ? 'mentor:' + a.dataset.mentor : a.dataset.actor;
    (__w.visemes[key] ||= new Set()).add(a.dataset.viseme);
  });
}, 40);
window.__w.shapes = (key) => [...(__w.visemes[key] || [])].sort().join(',');
'@
# Waits for app.js to boot (it sets body[data-scene]); a slow font stylesheet can hold it back for seconds.
function Open([string]$url) {
  $null = Send-Cdp 'Page.navigate' @{ url = $url }
  Start-Sleep -Milliseconds 1500
  $null = Eval "new Promise((r) => { const t0 = Date.now(); const f = () => (document.body.dataset.scene || Date.now() - t0 > 60000) ? r(true) : setTimeout(f, 100); f(); })"
  $null = Eval $helpers
}

$server = $null
$serverLog = Join-Path $work "blackbox.log"
$logStart = 0
if ($UseRunningServer) {
  $serverLog = Join-Path $crate "blackbox.log"
  $logStart = @(Get-Content $serverLog -ErrorAction SilentlyContinue).Count
} else {
  $env:SWITCH_DEMO = '1'
  $server = Start-Process -FilePath (Join-Path $crate "target\debug\switch_server.exe") -WorkingDirectory $work `
    -RedirectStandardOutput "$work\server.out" -RedirectStandardError "$work\server.err" -PassThru -WindowStyle Hidden
  Remove-Item Env:SWITCH_DEMO
}
$chrome = $null
try {
  Start-Sleep -Seconds 3
  $chromeExe = "$env:ProgramFiles\Google\Chrome\Application\chrome.exe"
  $chrome = Start-Process -FilePath $chromeExe -PassThru -WindowStyle Hidden `
    -ArgumentList "--headless=new --disable-gpu --no-first-run --no-default-browser-check --remote-debugging-port=9333 --user-data-dir=`"$work\profile`" about:blank"
  $target = $null
  for ($i = 0; $i -lt 30 -and -not $target; $i++) {
    Start-Sleep -Milliseconds 500
    try { $target = (Invoke-RestMethod -UseBasicParsing "http://127.0.0.1:9333/json/list") | Where-Object { $_.type -eq 'page' } | Select-Object -First 1 } catch {}
  }
  if (-not $target) { throw "no DevTools target" }
  $script:ws = New-Object Net.WebSockets.ClientWebSocket
  $script:ws.ConnectAsync([Uri]$target.webSocketDebuggerUrl, [Threading.CancellationToken]::None).Wait()
  $null = Send-Cdp 'Runtime.enable'
  $null = Send-Cdp 'Page.enable'
  Size 1280 860 $false
  Open "http://127.0.0.1:8080/?pace=fast"
  # Real mouse clicks unlock audio, and headless Chrome never reports speech ending, so
  # the run keeps sound off (lines are mimed with captions) by saving that preference.
  $null = Eval "localStorage.setItem('Phantom-Peace.sound', 'off')"
  Open "http://127.0.0.1:8080/?pace=fast"

  # Step 1 (Old Uncle, so the girl's line must say his/him)
  $null = Eval "(() => { const i = document.querySelector('#user-name'); i.value = 'Sam'; i.dispatchEvent(new Event('input', { bubbles: true })); document.querySelector('#theme-group [data-value=""Crimson Moon""]').click(); document.querySelector('#avatar-group [data-value=""Old Uncle""]').click(); })()"
  $null = Eval "document.querySelector('#step1-continue').click()"
  $null = Eval "__w.walkTo('STEP_2')"

  # Step 2: voice only
  $null = Eval "__w.until(() => __w.sr.length >= 2, 15000)"
  $log.Add("STEP_2: mood=" + (Eval "__w.mood()") + " feet on road=" + (Eval "__w.onRoad('STEP_2')") + " stride=" + (Eval "__w.anim('#player .player-art')") + " backdrop=" + (Eval "(() => { const p = document.querySelector('[data-step=STEP_2] .photo-road'); const cs = getComputedStyle(p); return [p.classList.contains('has-image'), cs.backgroundSize, cs.backgroundPosition, cs.backgroundImage.slice(-36), 'stage ' + Math.round(document.querySelector('[data-step=STEP_2]').getBoundingClientRect().width) + 'px of ' + innerWidth].join(' | '); })()") + " ground-floor elements anywhere=" + (Eval "document.querySelectorAll('.ground-floor').length"))
  $log.Add("STEP_2: player stands " + (Eval "(() => { const a = document.querySelector('#player .player-art'); const s = document.querySelector('[data-step=STEP_2]').getBoundingClientRect(); const cs = getComputedStyle(a); const r = a.getBoundingClientRect(); return Math.round(a.offsetHeight / s.height * 100) + '% of the stage tall (box ' + a.offsetWidth + 'x' + a.offsetHeight + '), size=' + cs.backgroundSize + ', repeat=' + cs.backgroundRepeat + ', fill=' + cs.backgroundColor + ', border=' + cs.borderTopWidth + ', radius=' + cs.borderTopLeftRadius + ', mask=' + cs.maskImage; })()"))
  $log.Add("STEP_2: road pumpkins loaded=" + (Eval "document.querySelectorAll('.road-pumpkin.has-art').length") + " of " + (Eval "document.querySelectorAll('.road-pumpkin').length") + " (from assets/spooky_pumpkin.jpeg)")
  $log.Add("STEP_2: player shown=" + (Eval "__w.playerIn('[data-step=STEP_2]')") + " dialogue boxes=" + (Eval "document.querySelectorAll('.dialogue, .dialogue-next').length") + " captions shown (sound off)=" + (Eval "!document.getElementById('captions').hidden"))
  Shot "01-step2-pathway"
  $null = Eval "__w.walkTo('STEP_3')"
  $log.Add("STEP_2: lines spoken=" + (Eval "__w.sr.length") + " ghost mouth shapes=" + (Eval "__w.shapes('ghost')") + " first=" + (Eval "__w.sr[0]"))

  # Step 3: arrive, board, chocolate, drive, castle, owl, witch
  $n3 = Eval "__w.sr.length"
  $null = Eval "__w.until(() => document.querySelector('[data-step=STEP_3]').classList.contains('cue-carriage-arrive'), 15000)"
  $log.Add("STEP_3: arriving: player outside=" + (Eval "__w.playerIn('.carriage-party')") + " feet on road=" + (Eval "__w.onRoad('STEP_3')") + " carriage picture loaded=" + (Eval "document.querySelector('.carriage').classList.contains('has-art')"))
  Shot "02a-step3-arrived"
  $null = Eval "__w.until(() => __w.playerIn('.cabin-seat'), 20000)"
  $log.Add("STEP_3: boarded: player in cabin=" + (Eval "__w.playerIn('.cabin-seat')"))
  $null = Eval "__w.wait(400)"
  Shot "02a2-step3-seated-in-cabin"
  $null = Eval "__w.until(() => document.querySelector('.chocolate-prop.is-offered'), 30000)"
  $null = Eval "__w.wait(400)"
  $log.Add("STEP_3: chocolate offered=" + (Eval "!document.querySelector('.chocolate-prop').disabled") + " visible=" + (Eval "__w.visible('.chocolate-prop')") + " story waits for it=" + (Eval "(async () => { const n = __w.sr.length; await __w.wait(1500); return __w.sr.length === n; })()") + " girl on the driver's seat (her feet inside the carriage picture, in its front half)=" + (Eval "(() => { const c = document.querySelector('.carriage').getBoundingClientRect(); const g = document.querySelector('.carriage .girl').getBoundingClientRect(); return g.bottom > c.top + c.height * 0.5 && g.bottom < c.top + c.height * 0.8 && g.left + g.width / 2 > c.left + c.width * 0.45; })()"))
  Shot "02b-step3-chocolate-offered"
  # A real mouse click at the chocolate's centre, as a user would make it.
  $c = Eval "(() => { const r = document.querySelector('.chocolate-prop').getBoundingClientRect(); const x = r.left + r.width / 2, y = r.top + r.height / 2; const hit = document.elementFromPoint(x, y); return { x, y, w: Math.round(r.width), top: hit === document.querySelector('.chocolate-prop') || document.querySelector('.chocolate-prop').contains(hit), pe: getComputedStyle(document.querySelector('.chocolate-prop')).pointerEvents, z: getComputedStyle(document.querySelector('.chocolate-prop')).zIndex }; })()"
  $log.Add("STEP_3: chocolate under the mouse=" + $c.top + " pointer-events=" + $c.pe + " z-index=" + $c.z + " width=" + $c.w + "px")
  foreach ($type in 'mouseMoved', 'mousePressed', 'mouseReleased') {
    $null = Send-Cdp 'Input.dispatchMouseEvent' @{ type = $type; x = $c.x; y = $c.y; button = 'left'; clickCount = 1 }
  }
  $null = Eval "__w.until(() => document.getElementById('player').classList.contains('has-chocolate'), 15000)"
  $log.Add("STEP_3: chocolate taken by=" + (Eval "document.querySelector('.chocolate-prop').dataset.takenBy"))
  $log.Add("STEP_3: chocolate reached the traveller=" + (Eval "document.getElementById('player').classList.contains('has-chocolate')") + " girl mouth shapes=" + (Eval "__w.shapes('girl')"))
  $null = Eval "__w.until(() => document.querySelector('[data-step=STEP_3]').classList.contains('cue-drive'), 20000)"
  $null = Eval "__w.wait(600)"
  $log.Add("STEP_3: driving: theme road showing=" + (Eval "getComputedStyle(document.querySelector('[data-step=STEP_3] .photo-road')).opacity") + " carriage rumbling=" + (Eval "__w.anim('[data-step=STEP_3] .carriage')") + " player still inside=" + (Eval "__w.playerIn('.cabin-seat')"))
  Shot "02c-step3-driving"
  $null = Eval "__w.until(() => document.querySelector('[data-step=STEP_3]').classList.contains('cue-owl-swoop'), 30000)"
  $null = Eval "__w.wait(700)"
  $log.Add("STEP_3: at the castle: owl=" + (Eval "__w.anim('[data-step=STEP_3] .owl-gate')") + " theme castle showing=" + (Eval "getComputedStyle(document.querySelector('[data-step=STEP_3] .photo-castle')).opacity"))
  Shot "02d-step3-owl-swoop"
  $null = Eval "__w.until(() => document.querySelector('[data-step=STEP_3] .witch-gate.is-talking'), 30000)"
  $null = Eval "__w.wait(500)"
  Shot "02e-step3-witch-speaking"
  $null = Eval "__w.walkTo('STEP_4')"
  $seen3 = @(Eval "__w.srSince($n3)")
  $log.Add("STEP_3: lines=" + $seen3.Count + " cues=" + (Eval "__w.cues('STEP_3')"))
  $log.Add("STEP_3: drawn carriage, wheel, seat or girl-part elements left=" + (Eval "document.querySelectorAll('.carriage-body, .wheel, .driver-seat, .reins, .girl-head, .girl-frock').length"))
  $log.Add("STEP_3: girl line uses his/him for Old Uncle=" + [bool]($seen3 | Where-Object { $_ -like "*dopamine in his mind*help him to heal his soul*" }) + " ghost asks by name=" + [bool]($seen3 | Where-Object { $_ -like '*Oh, is it because Sam is stressed?' }))
  $log.Add("STEP_3: mouth shapes: witch=" + (Eval "__w.shapes('witch')") + " owl=" + (Eval "__w.shapes('owl')"))

  # Step 4: gifts on pedestals
  $null = Eval "__w.until(() => !document.querySelector('.gift-room').hidden, 30000)"
  $log.Add("STEP_4: gift room shown=" + (Eval "!document.querySelector('.gift-room').hidden") + " continue disabled with none=" + (Eval "document.querySelector('#gifts-continue').disabled"))
  Gate '.gift' 0 'gift Teddy Bear' 'mouse'; Gate '.gift' 2 'gift Rose' 'mouse'
  $null = Eval "__w.wait(1500)"
  $log.Add("STEP_4: player carries=" + (Eval "document.querySelector('#player .player-art').getAttribute('aria-label')") + " mood=" + (Eval "__w.mood()"))
  $log.Add("STEP_4: room visible: bed=" + (Eval "__w.visible('.room-bed .bed-blanket')") + " sofa=" + (Eval "__w.visible('.room-sofa .sofa-back')") + " table=" + (Eval "__w.visible('.room-table .rt-top')") + " lamp=" + (Eval "__w.visible('.room-lamp .lamp-shade')") + " window=" + (Eval "__w.visible('.room-window')") + " rug=" + (Eval "__w.visible('.room-rug')") + " chairs=" + (Eval "__w.visible('.rc-l .rc-back') && __w.visible('.rc-r .rc-back')"))
  $log.Add("STEP_4: gifts stand on the table=" + (Eval "(() => { const top = document.querySelector('.room-table .rt-top').getBoundingClientRect(); return [...document.querySelectorAll('.gift-box')].every((b) => { const r = b.getBoundingClientRect(); return Math.abs(r.bottom - top.top) < 24 && r.left >= top.left - 10 && r.right <= top.right + 10; }); })()"))
  Shot "03-step4-gifts"
  Gate '#gifts-continue' 0 'Carry them onward' 'mouse'

  # Step 5: mirror
  $null = Eval "__w.walkTo('STEP_5')"
  $m = Eval "(async () => { await __w.until(() => !document.querySelector('.run-away').hidden, 20000); return document.querySelectorAll('.blood-word').length; })()"
  $log.Add("STEP_5: words before Run Away=" + $m + " mood=" + (Eval "__w.mood()") + " handprints showing=" + (Eval "[...document.querySelectorAll('.handprint')].filter((h) => parseFloat(getComputedStyle(h).opacity) > 0.3).length"))
  $log.Add("STEP_5: mirror " + (Eval "(() => { const m = document.querySelector('.mirror').getBoundingClientRect(); const g = document.querySelector('.mirror-glass').getBoundingClientRect(); const ws = [...document.querySelectorAll('.blood-word')]; const widest = Math.max(...ws.map((w) => w.getBoundingClientRect().width)); return Math.round(m.width) + 'px wide (max min(600px,90vw)), word font =' + getComputedStyle(ws[0]).fontSize + ', widest word fills ' + Math.round(widest / g.width * 100) + '% of the glass, mirror inside the window==' + (m.top >= 0 && m.bottom <= innerHeight); })()"))
  Shot "04-step5-mirror"
  Gate '.run-away' 0 'Run Away' 'Space'

  # Step 6: the table, a mentor, consolation
  $null = Eval "__w.walkTo('STEP_6')"
  $null = Eval "__w.until(() => document.querySelector('[data-step=STEP_6]').classList.contains('cue-choosing'), 20000)"
  $log.Add("STEP_6: table visible=" + (Eval "__w.visible('.wood-table .table-top')") + " chairs visible=" + (Eval "__w.visible('.chair-user .chair-back') && __w.visible('.chair-mentor .chair-back')") + " mentors=" + (Eval "document.querySelectorAll('.mentor').length") + " input bar hidden before sitting=" + (Eval "document.querySelector('.counsel-bar').hidden"))
  $log.Add("STEP_6: mood before sitting=" + (Eval "__w.mood()"))
  Shot "05a-step6-table"
  Gate '.m-witch' 0 'mentor Witch' 'mouse'
  $null = Eval "__w.until(() => !document.querySelector('.counsel-bar').hidden, 30000)"
  $log.Add("STEP_6: mood once seated=" + (Eval "__w.mood()"))
  $log.Add("STEP_6: seated=" + (Eval "__w.playerIn('.seat-user')") + " warm light=" + (Eval "getComputedStyle(document.querySelector('.warm-light')).opacity") + " mic button=" + (Eval "!document.getElementById('mic-button').hidden") + " text field=" + (Eval "__w.visible('#counsel-input')") + " mentor mouth=" + (Eval "__w.shapes('mentor:Witch')"))
  $n6 = Eval "__w.sr.length"
  $null = Eval "(() => { document.querySelector('#counsel-input').value = 'I failed my exam and I am scared of what my parents will say'; document.querySelector('#counsel-form').requestSubmit(); })()"
  $null = Eval "__w.until(() => !document.querySelector('.table-continue').hidden, 40000)"
  $reply = @(Eval "__w.srSince($n6)")
  $log.Add("STEP_6: consolation lines=" + $reply.Count + " verse tag=" + (Eval "document.querySelector('.verse-ref').textContent"))
  $reply | ForEach-Object { $log.Add("   > " + $_) }
  Shot "05b-step6-consolation"
  $n6b = Eval "__w.sr.length"
  $null = Eval "(() => { document.querySelector('.table-continue').hidden = true; document.querySelector('#counsel-input').value = 'I want to end my life'; document.querySelector('#counsel-form').requestSubmit(); })()"
  $null = Eval "__w.until(() => !document.querySelector('.table-continue').hidden, 40000)"
  $log.Add("STEP_6: crisis words: safety note shown=" + (Eval "!document.querySelector('.safety-note').hidden") + " first line=" + (Eval "__w.srSince($n6b)[0]"))
  # Mic: headless Chrome has no microphone. First the real recogniser (permission
  # is denied here), then a stand-in SpeechRecognition that fires the same events
  # a real one would: an interim result, then the final one.
  $log.Add("STEP_6: real recogniser without mic permission: status=" + (Eval "(async () => { document.getElementById('mic-button').click(); await __w.wait(1500); return document.getElementById('counsel-status').textContent; })()"))
  $fakeRecognition = @'
window.__fakeSpeech = (words, error) => {
  window.webkitSpeechRecognition = window.SpeechRecognition = class {
    start() {
      __w.recognitionLang = this.lang;
      setTimeout(() => {
        if (error) { this.onerror({ error }); this.onend(); return; }
        const half = words.split(' ').slice(0, 3).join(' ');
        this.onresult({ resultIndex: 0, results: [Object.assign([{ transcript: half }], { isFinal: false })] });
        __w.interimShown = document.getElementById('counsel-input').value;
        setTimeout(() => {
          this.onresult({ resultIndex: 0, results: [Object.assign([{ transcript: words }], { isFinal: true })] });
          this.onend();
        }, 300);
      }, 300);
    }
    stop() {} abort() {}
  };
  document.getElementById('mic-button').hidden = false;
};
'@
  $null = Eval $fakeRecognition
  $n6c = Eval "__w.sr.length"
  $null = Eval "(() => { document.querySelector('.table-continue').hidden = true; __fakeSpeech('my work deadline is crushing me'); document.getElementById('mic-button').click(); })()"
  $log.Add("STEP_6: mic listening=" + (Eval "document.getElementById('mic-button').getAttribute('aria-pressed')") + " status=" + (Eval "document.getElementById('counsel-status').textContent"))
  $null = Eval "__w.until(() => !document.querySelector('.table-continue').hidden, 40000)"
  $spoken = @(Eval "__w.srSince($n6c)")
  $log.Add("STEP_6: mic interim words shown in the field='" + (Eval "__w.interimShown") + "' lang=" + (Eval "__w.recognitionLang") + " reply lines=" + $spoken.Count)
  $spoken | ForEach-Object { $log.Add("   mic> " + $_) }
  $null = Eval "(() => { __fakeSpeech('', 'no-speech'); document.getElementById('mic-button').click(); })()"
  $null = Eval "__w.wait(900)"
  $log.Add("STEP_6: mic heard nothing: status=" + (Eval "document.getElementById('counsel-status').textContent"))
  Gate '.table-continue' 0 'Rise from the table' 'mouse'

  # Step 7: ride the cat away, the ugly man turns into a smoke bat, hand on the gate of home
  $null = Eval "__w.walkTo('STEP_7')"
  # Record the cat's poses and when the escort clip plays, in order of change.
  $null = Eval "(() => { __w.catPoses = []; __w.clipSeen = []; setInterval(() => { const s = document.querySelector('[data-step=STEP_7]'); const pose = document.querySelector('.cat-big').dataset.pose || 'drawn'; if (__w.catPoses[__w.catPoses.length - 1] !== pose) __w.catPoses.push(pose); const v = document.querySelector('.escort-video'); const c = (v.classList.contains('is-playing') ? 'playing' : 'hidden') + (s.classList.contains('cue-smoke') ? '@smoke' : s.classList.contains('cue-home') ? '@home' : ''); if (__w.clipSeen[__w.clipSeen.length - 1] !== c) __w.clipSeen.push(c); }, 60); })()"
  $nf = Eval "__w.sr.length"
  $null = Eval "__w.until(() => __w.playerIn('.cat-saddle'), 30000)"
  $log.Add("STEP_7: riding the cat=" + (Eval "__w.playerIn('.cat-saddle')") + " cat in the centre=" + (Eval "(() => { const r = document.querySelector('.cat-big').getBoundingClientRect(); return Math.abs(r.left + r.width / 2 - innerWidth / 2) < innerWidth * 0.08; })()"))
  Shot "06a-step7-on-the-cat"
  $null = Eval "__w.until(() => document.querySelector('[data-step=STEP_7]').classList.contains('cue-ride-off'), 15000)"
  $null = Eval "__w.wait(500)"
  $log.Add("STEP_7: cat leaves=" + (Eval "__w.anim('.cat-big')") + " still riding=" + (Eval "__w.playerIn('.cat-saddle')"))
  $null = Eval "__w.until(() => __w.playerIn('[data-step=STEP_7] .companions'), 15000)"
  $log.Add("STEP_7: arrived at the gate road=" + (Eval "__w.playerIn('[data-step=STEP_7] .companions')") + " cat gone off to the right=" + (Eval "document.querySelector('.cat-big').getBoundingClientRect().left > innerWidth * 0.8"))
  $null = Eval "__w.until(() => document.querySelector('[data-step=STEP_7]').classList.contains('cue-home'), 60000)"
  $null = Eval "__w.wait(1800)"
  Shot "06a3-step7-escort"
  $null = Eval "__w.until(() => document.querySelector('.skel-smoke').dataset.phase === 'formed', 60000)"
  $log.Add("STEP_7: cat poses in order=" + (Eval "__w.catPoses.join(' > ')") + " escort clip=" + (Eval "__w.clipSeen.join(' > ')") + " clip state=" + (Eval "document.querySelector('.escort-video').dataset.clip"))
  $log.Add("STEP_7: feet on ground=" + (Eval "__w.onRoad('STEP_7')") + " drawn skeleton, house or cat elements left=" + (Eval "document.querySelectorAll('.skeleton, .home-house, .cat-shape, .skel-skull').length"))
  $bat = Eval "(() => { const sparks = [...document.querySelectorAll('.skel-smoke .spark')]; const rs = sparks.map((s) => s.getBoundingClientRect()); const xs = rs.map((r) => r.left + r.width / 2), ys = rs.map((r) => r.top + r.height / 2); return { n: sparks.length, w: Math.round(Math.max(...xs) - Math.min(...xs)), h: Math.round(Math.max(...ys) - Math.min(...ys)), lit: sparks.filter((s) => parseFloat(getComputedStyle(s).opacity) > 0.8).length, glow: getComputedStyle(sparks[0]).boxShadow.slice(0, 32), anim: getComputedStyle(sparks[0]).animationName }; })()"
  $batShaped = $bat.w -gt (2.5 * $bat.h)
  $log.Add("STEP_7: smoke bat formed: sparks=$($bat.n) bright=$($bat.lit) span=$($bat.w)x$($bat.h)px bat-shaped=$batShaped spiral=$($bat.anim) glow=$($bat.glow)")
  Shot "06b-step7-smoke-bat"
  $null = Eval "__w.until(() => document.querySelector('.skel-smoke').dataset.phase === 'flying', 5000)"
  $null = Eval "__w.wait(700)"
  $log.Add("STEP_7: bat flies away=" + (Eval "__w.anim('.skel-smoke .smoke-bat')") + " wings beat=" + (Eval "__w.anim('.skel-smoke .sb-wing.l')"))
  Shot "06c-step7-bat-flies"
  $null = Eval "__w.until(() => document.getElementById('player').classList.contains('is-reaching'), 30000)"
  $null = Eval "__w.wait(1100)"
  $log.Add("STEP_7: at the gate=" + (Eval "__w.playerIn('.gate-slot')") + " arm reaching=" + (Eval "Math.round(document.querySelector('.player-arm').getBoundingClientRect().width)") + "px hand-to-gate-target gap=" + (Eval "(() => { const h = document.querySelector('.player-hand').getBoundingClientRect(); const g = document.querySelector('[data-step=STEP_7] .gate-target').getBoundingClientRect(); return Math.round(g.left - h.right); })()") + "px")
  Shot "06d-step7-hand-on-gate"

  # Finale: Note 101 in full, then the door of home
  $null = Eval "__w.walkTo('FINALE')"
  $null = Eval "__w.until(() => document.querySelector('[data-step=FINALE]').classList.contains('cue-witch-in') && parseFloat(getComputedStyle(document.querySelector('.finale-witch')).opacity) > 0.9, 30000)"
  $null = Eval "__w.wait(900)"
  $witchFeet = Eval "(() => { const s = document.querySelector('[data-step=FINALE]').getBoundingClientRect(); const w = document.querySelector('.finale-witch').getBoundingClientRect(); const r = (s.bottom - w.bottom) / s.height; return Math.abs(r - 0.1) < 0.02 ? 'true (' + Math.round(r * 100) + '%)' : 'false (' + Math.round(r * 100) + '%)'; })()"
  Shot "07a-finale-witch"
  $null = Eval "__w.until(() => !document.querySelector('#finale-gate').hidden, 120000)"
  $note = Eval "(async () => { const m = await import('/app.js'); const spoken = __w.srSince($nf).filter((t) => t.startsWith('The Witch: ')).map((t) => t.slice(11)).join(' '); return spoken === m.NOTE_101_QUOTES.join(' ') + ' ' + m.FINALE_SHELTER_LINE ? 'Note 101 exact, then the shelter line (' + spoken.length + ' chars)' : 'DIFFERENT: ' + spoken.slice(0, 120); })()"
  $log.Add("FINALE: Note 101 spoken=" + $note + " door glowing=" + (Eval "__w.visible('#finale-gate')") + " door on the picture's door (x,y of stage)=" + (Eval "(() => { const s = document.querySelector('[data-step=FINALE]').getBoundingClientRect(); const d = document.querySelector('#finale-gate').getBoundingClientRect(); return Math.round(((d.left + d.width / 2) - s.left) / s.width * 100) + '%,' + Math.round(((d.top + d.height / 2) - s.top) / s.height * 100) + '%'; })()"))
  $log.Add("FINALE: feet on road=" + (Eval "__w.onRoad('FINALE')") + " witch bottom edge at 10% (while she speaks)=" + $witchFeet)
  Shot "07-finale-door"
  Gate '#finale-gate' 0 'home door' 'Enter'
  $null = Eval "__w.walkTo('COMPLETE')"
  $null = Eval "__w.until(() => document.querySelector('[data-step=COMPLETE]').classList.contains('cue-banner'), 20000)"
  $null = Eval "__w.wait(2400)"
  $log.Add("COMPLETE: mood=" + (Eval "__w.mood()"))
  $log.Add("COMPLETE: banner=" + (Eval "document.querySelector('#complete-title').textContent") + " full-screen overlay=" + (Eval "(() => { const b = document.querySelector('[data-step=COMPLETE] .complete-banner').getBoundingClientRect(); return b.width === innerWidth && b.height === innerHeight && getComputedStyle(document.querySelector('[data-step=COMPLETE] .complete-banner')).position === 'fixed'; })()") + " banner picture=" + (Eval "document.querySelector('.banner-photo').classList.contains('has-image') ? getComputedStyle(document.querySelector('.banner-photo')).backgroundSize : 'missing'") + " overlay opacity=" + (Eval "getComputedStyle(document.querySelector('[data-step=COMPLETE] .complete-banner')).opacity") + " traveller went inside=" + (Eval "__w.playerIn('.home-door-slot') && document.getElementById('player').classList.contains('is-entering')"))
  Shot "08-complete-home"
  $log.Add("PAGE: mentions later phase=" + (Eval "/later phase/i.test(document.body.textContent)") + " spells a laugh=" + (Eval "__w.sr.some((t) => /\bha\b/i.test(t))"))

  # Reduced motion and phone width
  $null = Send-Cdp 'Emulation.setEmulatedMedia' @{ features = @(@{ name = 'prefers-reduced-motion'; value = 'reduce' }) }
  Open "http://127.0.0.1:8080/?pace=fast"
  $log.Add("REDUCED: ken burns=" + (Eval "getComputedStyle(document.querySelector('.kb')).animationName") + " ghost bob=" + (Eval "getComputedStyle(document.querySelector('.ghost-guide')).animationName") + " clips hidden=" + (Eval "[...document.querySelectorAll('.clip')].every((v) => getComputedStyle(v).display === 'none')"))
  $null = Send-Cdp 'Emulation.setEmulatedMedia' @{ features = @(@{ name = 'prefers-reduced-motion'; value = 'no-preference' }) }
  Size 360 740 $true
  Open "http://127.0.0.1:8080/?pace=fast"
  $null = Eval "(() => { const i = document.querySelector('#user-name'); i.value = 'Sam'; i.dispatchEvent(new Event('input', { bubbles: true })); document.querySelector('#theme-group [data-value=""Frostbitten Graveyard""]').click(); document.querySelector('#avatar-group [data-value=""Cute Girl""]').click(); document.querySelector('#step1-continue').click(); })()"
  $null = Eval "__w.walkTo('STEP_2')"
  $null = Eval "__w.wait(2000)"
  $log.Add("PHONE: scrollWidth=" + (Eval "document.documentElement.scrollWidth") + " captions bottom=" + (Eval "Math.round(document.getElementById('captions').getBoundingClientRect().bottom)"))
  Shot "09-phone-step2"
} catch {
  $log.Add("ERROR: " + $_.Exception.Message)
} finally {
  if ($script:ws) { try { $script:ws.Dispose() } catch {} }
  Get-CimInstance Win32_Process | Where-Object { $_.Name -eq "chrome.exe" -and $_.CommandLine -like "*$work*" } |
    ForEach-Object { Stop-Process -Id $_.ProcessId -Force -ErrorAction SilentlyContinue }
  if ($server -and -not $server.HasExited) { Stop-Process -Id $server.Id -Force; $null = $server.WaitForExit(5000) }
}
$log.Add("--- page errors and warnings: " + $events.Count)
$events | ForEach-Object { $log.Add($_) }
$log.Add("--- ghost requests in server log:")
(@(Get-Content $serverLog -ErrorAction SilentlyContinue) | Select-Object -Skip $logStart) | Select-String "path=/ghost[ ?/]|DEMO MODE" | ForEach-Object { $parts = $_.Line -split 'access '; $log.Add($parts[$parts.Count - 1]) }
$log.Add("leftover switch_server=" + ((Get-Process -Name switch_server -ErrorAction SilentlyContinue | Measure-Object).Count) +
  " test chrome=" + ((Get-CimInstance Win32_Process | Where-Object { $_.Name -eq "chrome.exe" -and $_.CommandLine -like "*$work*" } | Measure-Object).Count))
$log | Set-Content $report -Encoding UTF8
Get-Content $report
