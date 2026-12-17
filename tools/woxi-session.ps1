# Test-harness helper for the Woxi notebook app on the device.
#
# The device's WebView sometimes comes up without a working renderer (the page
# reports "finished" but never runs JavaScript), so a session is only considered
# live once the in-page test hook has answered.
#
# Usage: . .\tools\woxi-session.ps1
#     Start-WoxiSession
#     Invoke-WoxiAction 'swipe' 'left'    # fire an woxi_action intent
#     Wait-WoxiLog 'kb: page='            # wait for the reply, returns the text
#     Get-WoxiLog 'kb: ' 10               # last matching lines

. (Join-Path $PSScriptRoot 'adbfunc.ps1')

$script:WoxiPackage = 'com.woctordho.woximobile'
$script:WoxiLogCursor = 0

function Get-WoxiLogCursor {
  $tail = Invoke-Adb -Arguments @('logcat', '-d', '-t', '1', '-s', 'Woxi:*')
  if ($tail -match '(\d{2}-\d{2}\s+\d{2}:\d{2}:\d{2}\.\d{3})') {
    return $Matches[1]
  }
  $now = (Invoke-Adb -Arguments @('shell', "date '+%m-%d %H:%M:%S.000'")).Trim()
  if ($now -match '^\d{2}-\d{2}\s+\d{2}:\d{2}:\d{2}\.\d{3}$') { return $now }
  return ''
}

function Get-WoxiLogRaw([string]$since = '') {
  # adb returns one multi-line string. Split it so Select-String matches lines (the lines
  # end in CRLF on Windows, and a stray CR breaks an anchored pattern).
  $args = if ($since) {
    @('logcat', '-d', '-T', $since, '-s', 'Woxi:*')
  } else {
    @('logcat', '-d', '-s', 'Woxi:*')
  }
  return @((Invoke-Adb -Arguments $args) -split '\r?\n' | Where-Object { $_ -and $_ -notmatch '^--------- beginning of ' })
}

# All logcat lines (every tag), split, for diagnosing the WebView.
function Get-AllLogLines {
  return ((Invoke-Adb -Arguments @('logcat', '-d')) -split "`n")
}

# `Get-WoxiLogRaw` hands back plain strings. `Select-String` hands back MatchInfo.
# Both shapes reach the helpers below, and reading `.Line` off a string silently
# yields $null, which made every wait look like an empty reply.
function ConvertTo-WoxiText($entry) {
  $text = if ($entry -is [string]) { $entry } elseif ($entry.Line) { $entry.Line } else { [string]$entry }
  return ($text -replace '^.*Woxi\s+:\s*', '')
}

function Get-WoxiLog([string]$pattern = '', [int]$count = 40) {
  $lines = Get-WoxiLogRaw
  if ($pattern) { $lines = $lines | Select-String -Pattern $pattern }
  return @($lines | Select-Object -Last $count | ForEach-Object { ConvertTo-WoxiText $_ })
}

function ConvertTo-ShQuote([string]$value) {
  return "'" + ($value -replace "'", "'""'""'") + "'"
}

function Invoke-WoxiAction([string]$action, [string]$argument = '') {
  $cmd = 'am start -n ' + $script:WoxiPackage + '/.MainActivity --es woxi_action ' + (ConvertTo-ShQuote $action)
  if ($argument -ne '') { $cmd += ' --es woxi_arg ' + (ConvertTo-ShQuote $argument) }
  Invoke-Adb -Arguments @('shell', $cmd) | Out-Null
}

# Sends an action and returns the web-layer lines that appeared because of it. The page marks
# the end of every action with `test: done <action>`, counted rather than matched so a repeated
# action waits for its own line and not for an earlier one.
function Invoke-WoxiActionWait([string]$action, [string]$argument = '', [int]$timeoutSec = 12) {
  $marker = 'test: done ' + [regex]::Escape($action) + '$'
  $cursor = Get-WoxiLogCursor
  $before = Get-WoxiLogRaw $cursor
  $beforeAll = $before.Count
  $beforeDone = @($before | Select-String -Pattern $marker).Count
  Invoke-WoxiAction $action $argument
  $deadline = (Get-Date).AddSeconds($timeoutSec)
  while ((Get-Date) -lt $deadline) {
    $all = Get-WoxiLogRaw $cursor
    if (@($all | Select-String -Pattern $marker).Count -gt $beforeDone) {
      $new = @($all | Select-Object -Skip $beforeAll | ForEach-Object { ConvertTo-WoxiText $_ })
      return @(
        $new | Where-Object {
          $_ -notmatch '^(web: )?(test action:|test: done |page started:|page finished:|resource error:)' -and $_
        }
      )
    }
    Start-Sleep -Milliseconds 100
  }
  return @('(no reply within ' + $timeoutSec + 's)')
}

# Waits until [pattern] shows up in the log, ignoring everything else.
function Wait-WoxiLog([string]$pattern, [int]$timeoutSec = 30) {
  $deadline = (Get-Date).AddSeconds($timeoutSec)
  while ((Get-Date) -lt $deadline) {
    if ((Get-WoxiLogRaw | Select-String -Pattern $pattern | Measure-Object).Count -gt 0) {
      return $true
    }
    Start-Sleep -Milliseconds 400
  }
  return $false
}

function Test-WoxiAlive([int]$timeoutSec = 4) {
  # Fast probe: an action intent is queued and the page answers with `test: done kb`.
  # A dead WebView renderer logs nothing. Return false instead of waiting the full
  # timeout used by the old 20 s probe.
  $marker = 'test: done kb$'
  $cursor = Get-WoxiLogCursor
  $beforeAll = (Get-WoxiLogRaw $cursor).Count
  Invoke-WoxiAction 'kb' ''
  $deadline = (Get-Date).AddSeconds($timeoutSec)
  $step = 0
  while ((Get-Date) -lt $deadline) {
    $all = Get-WoxiLogRaw $cursor
    if (@($all | Select-Object -Skip $beforeAll | Select-String -Pattern $marker).Count -gt 0) {
      return $true
    }
    if (($step % 4) -eq 0 -and (Test-WoxiRendererBlocked)) { return $false }
    $step += 1
    Start-Sleep -Milliseconds 100
  }
  return $false
}

# Recovers from the emulator's WebView "process is bad" state: ActivityManager refuses to
# start a renderer for the old uid, so installing over the same app does not help. A fresh
# uid (uninstall + install of the automation debug APK) does, in a few seconds.
function Reset-WoxiSession([string]$Apk = '', [int]$settleSec = 6) {
  $repo = Split-Path -Parent $PSScriptRoot
  if (-not $Apk) { $Apk = Join-Path $repo 'app\build\outputs\apk\debug\app-debug.apk' }
  if (-not (Test-Path $Apk)) {
    Write-Host "APK not found: $Apk (run tools/build-engine.ps1 and assembleDebug first)"
    return $false
  }
  Invoke-Adb -Arguments @('uninstall', $script:WoxiPackage) | Out-Null
  Write-Host (Invoke-Adb -Arguments @('install', $Apk))
  Invoke-Adb -Arguments @('logcat', '-c') | Out-Null
  Invoke-Adb -Arguments @('shell', 'am', 'start', '-n', "$($script:WoxiPackage)/.MainActivity") | Out-Null
  Wait-WoxiLog 'page finished' ([Math]::Max(6, $settleSec)) | Out-Null
  if (Test-WoxiAlive 5) {
    Write-Host 'session alive (fresh install)'
    return $true
  }
  if (Test-WoxiRendererBlocked) {
    Write-Host 'the Android WebView renderer is still blocked after a fresh install; restart the emulator.'
  } else {
    Write-Host 'fresh install did not answer; last log lines:'
    Get-WoxiLog '' 10 | ForEach-Object { Write-Host ('  ' + $_) }
  }
  return $false
}

# True when the system is refusing to start the WebView's sandboxed renderer for our
# uid, which is what "process is bad" means. Nothing in the app can clear that flag:
# the phone has to be restarted.
function Test-WoxiRendererBlocked {
  $lines = ((Invoke-Adb -Arguments @('logcat', '-d', '-t', '200', '-s', 'ActivityManager:*')) -split '\r?\n')
  return ($lines | Where-Object { $_ -match 'Unable to launch app .*woximobile' -and $_ -match 'process is bad' }).Count -gt 0
}

function Start-WoxiSession([int]$attempts = 5, [int]$settleSec = 10) {
  # Never force-stop first: killing the app while the WebView's renderer service is
  # being started is what makes ActivityManager mark our uid "process is bad", after
  # which no renderer can start until the phone is restarted. A gentle reload of the
  # running instance gives a fresh page instead.
  Invoke-Adb -Arguments @('logcat', '-c') | Out-Null
  Invoke-WoxiAction 'reload' | Out-Null
  # Wait for the page rather than for a fixed delay: a cold start after an install
  # can take much longer than a reload, and probing too early just wastes a timeout.
  Wait-WoxiLog 'page finished' ([Math]::Min(6, [Math]::Max(2, $settleSec))) | Out-Null
  if (Test-WoxiAlive 4) {
    Write-Host 'session alive (running instance)'
    return $true
  }
  if (Test-WoxiRendererBlocked) {
    Write-Host 'the Android WebView renderer is blocked for this app (ActivityManager: process is bad).'
    Write-Host 'Run Reset-WoxiSession (fresh uid install) or restart the emulator; do not keep waiting or reinstall over the same uid.'
    return $false
  }
  for ($i = 1; $i -le $attempts; $i++) {
    Invoke-Adb -Arguments @('shell', 'am', 'start', '-n', "$($script:WoxiPackage)/.MainActivity") | Out-Null
    Wait-WoxiLog 'page finished' ([Math]::Min(6, [Math]::Max(2, $settleSec))) | Out-Null
    if (Test-WoxiAlive 4) {
      Write-Host "session alive (attempt $i)"
      return $true
    }
    if (Test-WoxiRendererBlocked) {
      Write-Host 'the Android WebView renderer is blocked for this app (ActivityManager: process is bad).'
      Write-Host 'Run Reset-WoxiSession (fresh uid install) or restart the emulator; do not keep waiting or reinstall over the same uid.'
      return $false
    }
    Write-Host "attempt ${i}: no renderer"
  }
  Write-Host 'session could not be started. Last log lines:'
  Get-WoxiLog '' 15 | ForEach-Object { Write-Host ('  ' + $_) }
  return $false
}
