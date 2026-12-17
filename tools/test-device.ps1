# Device test driver: rebuild+install, then feed expressions to the app one by one
# through the intent hook and dump the resulting notebook state.
#
# .\tools\test-device.ps1                                   # default expression set
# .\tools\test-device.ps1 -Cases 'Integrate[x^2, x]','Plot[Sin[x], {x, -10, 10}]'
# .\tools\test-device.ps1 -NoBuild -KeepNotebook

param(
    [string[]]$Cases = @(),
    [switch]$NoBuild,
    [switch]$Debug,
    [string]$Abi = 'arm64-v8a',
    [switch]$KeepNotebook,
    [int]$CaseTimeoutSeconds = 60,
    [string]$Screenshot = ''
)

$ErrorActionPreference = 'Continue'
$repo = Split-Path -Parent $PSScriptRoot
. (Join-Path $PSScriptRoot 'woxi-session.ps1')
function Resolve-JavaHome {
    if ($Env:JAVA_HOME -and (Test-Path (Join-Path $Env:JAVA_HOME 'bin\java.exe'))) { return }
    if ($Env:WOXI_JAVA_HOME) {
        if (-not (Test-Path (Join-Path $Env:WOXI_JAVA_HOME 'bin\java.exe'))) {
            throw "WOXI_JAVA_HOME is not a JDK: $($Env:WOXI_JAVA_HOME)"
        }
        $Env:JAVA_HOME = $Env:WOXI_JAVA_HOME
        return
    }
    $java = Get-Command java -ErrorAction SilentlyContinue
    if ($java) {
        # bin\java.exe -> the JDK home two levels up.
        $Env:JAVA_HOME = Split-Path -Parent (Split-Path -Parent $java.Source)
        return
    }
    throw 'no JDK: set JAVA_HOME (JDK 17-25), or put java on PATH'
}

Resolve-JavaHome
Set-Location $repo
if (-not $Screenshot) { $Screenshot = Join-Path $repo 'screenshots\woxi_test.png' }

if ($Cases.Count -eq 0) {
    $Cases = @(
        'Integrate[x^2, x]',
        'Solve[x^2 == 4, x]',
        'N[AiryAi[1]]',
        'D[Sin[x^2], x]',
        'DSolveValue[y''[x] == y[x], y[x], x]',
        'Plot[Sin[x], {x, -10, 10}]',
        'Manipulate[Plot[Sin[a x], {x, 0, 10}], {a, 1, 5}]'
    )
}

function Invoke-RequiredAction {
    param([string]$Action, [string]$Argument = '', [int]$TimeoutSeconds = 30)
    $reply = Invoke-WoxiActionWait -action $Action -argument $Argument -timeoutSec $TimeoutSeconds
    if ($reply.Count -eq 1 -and $reply[0] -like '(no reply within *') {
        throw "no completion marker for action '$Action' within $TimeoutSeconds seconds"
    }
    return $reply
}

function Wait-AppReady {
    # `page finished` only says the WebView loaded. The in-page hook has to answer
    # before an `add` intent is safe to send.
    for ($attempt = 0; $attempt -lt 30; $attempt++) {
        if (Test-WoxiAlive 2) { return }
    }
    throw 'the app hook did not answer a probe action'
}

$variant = if ($Debug) { 'debug' } else { 'release' }
$task = if ($Debug) { ':app:assembleDebug' } else { ':app:assembleRelease' }
$apk = Join-Path $repo ("app\build\outputs\apk\{0}\app-{0}.apk" -f $variant)

if (-not $NoBuild) {
    Write-Host '=== building ==='
    $gradleArgs = @($task, '--no-daemon', '--console=plain', '-PwoxiAutomation=true')
    if ($Abi) { $gradleArgs += "-Pabi=$Abi" }
    $build = & .\gradlew.bat @gradleArgs 2>&1 | Out-String
    if ($build -notmatch 'BUILD SUCCESSFUL') { Write-Host $build; throw 'build failed' }
}

if (-not $KeepNotebook) {
    # Clean install: a reinstall gives the app a fresh uid, which is the only reliable
    # way to clear a wedged WebView renderer on this ROM (see the README's device notes).
    Write-Host '=== clean installing ==='
    Invoke-Adb -Arguments @('uninstall', $script:WoxiPackage) | Out-Null
    Write-Host (Invoke-Adb -Arguments @('install', $apk))
} elseif (-not $NoBuild) {
    Write-Host '=== installing ==='
    Write-Host (Invoke-Adb -Arguments @('install', '-r', $apk))
}

# Clear the log so the dump below only contains this run.
Invoke-Adb -Arguments @('logcat', '-c') | Out-Null
Invoke-Adb -Arguments @('shell', 'am', 'start', '-n', "$($script:WoxiPackage)/.MainActivity") | Out-Null
Write-Host '=== waiting for the app hook ==='
Wait-AppReady

foreach ($case in $Cases) {
    Write-Host ("add: " + $case)
    Invoke-RequiredAction -Action 'add' -Argument $case -TimeoutSeconds $CaseTimeoutSeconds | Out-Null
}

$dumpLines = Invoke-RequiredAction -Action 'dump' -TimeoutSeconds $CaseTimeoutSeconds
$domLines = Invoke-RequiredAction -Action 'dom' -TimeoutSeconds $CaseTimeoutSeconds

Write-Host '=== notebook dump ==='
@($dumpLines + $domLines) | Select-Object -Last 40 | ForEach-Object { Write-Host $_ }

Save-AdbScreenshot -Path $Screenshot
