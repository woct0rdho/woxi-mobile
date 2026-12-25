# Build the Woxi interpreter into app/src/main/jniLibs/arm64-v8a/libwoxi_jni.so.
#
# .\tools\build-engine.ps1                # arm64-v8a (phones)
# .\tools\build-engine.ps1 -Abi x86_64    # emulators
#
# One-time prerequisites (standard Rust/Android toolchain):
# rustup target add aarch64-linux-android
# cargo install cargo-ndk
# sdkmanager "ndk;30.0.16248370"          # pinned by app/build.gradle.kts . Falls back to the newest installed NDK
#
# Note for machines behind a proxy or a rustup mirror that does not mirror the
# Android std component: set HTTPS_PROXY/HTTP_PROXY, and make sure
# RUSTUP_DIST_SERVER points at a server that has rust-std-<target>
# (i.e. https://static.rust-lang.org).

param(
    [ValidateSet('arm64-v8a', 'x86_64')][string]$Abi = 'arm64-v8a',
    [string]$Profile = 'release'
)

$ErrorActionPreference = 'Stop'
$repo = Split-Path -Parent $PSScriptRoot
$out = Join-Path $repo 'app\src\main\jniLibs'

# Locate the NDK pinned in app/build.gradle.kts (or the newest installed one) unless the
# caller already exported one. The SDK comes from ANDROID_HOME / ANDROID_SDK_ROOT /
# Android Studio's default location.
if (-not $Env:ANDROID_NDK_HOME -and -not $Env:ANDROID_NDK_ROOT) {
    $sdkRoots = @($Env:ANDROID_HOME, $Env:ANDROID_SDK_ROOT, (Join-Path $Env:LOCALAPPDATA 'Android\Sdk'))
    $ndkRoot = $null
    foreach ($root in $sdkRoots) {
        if (-not $root) { continue }
        $candidate = Join-Path $root 'ndk'
        if (Test-Path $candidate) { $ndkRoot = $candidate; break }
    }
    if (-not $ndkRoot) { throw 'no Android SDK found: set ANDROID_HOME, or ANDROID_NDK_HOME to an installed NDK' }
    # Prefer the NDK version pinned for AGP's native-library strip step so both use the
    # same toolchain. Fall back to the newest installed NDK when it is not present.
    $pinned = $null
    $gradleFile = Join-Path $repo 'app\build.gradle.kts'
    if (Test-Path $gradleFile) {
        $match = Select-String -Path $gradleFile -Pattern 'ndkVersion\s*=\s*"([^"]+)"' | Select-Object -First 1
        if ($match) { $pinned = $match.Matches[0].Groups[1].Value }
    }
    $candidate = $null
    if ($pinned) {
        $pinnedDir = Join-Path $ndkRoot $pinned
        if (Test-Path $pinnedDir) { $candidate = Get-Item $pinnedDir }
    }
    if (-not $candidate) {
        $candidate = Get-ChildItem $ndkRoot -Directory -ErrorAction SilentlyContinue |
            Sort-Object Name -Descending | Select-Object -First 1
    }
    if (-not $candidate) { throw "no NDK found in $ndkRoot - install one with sdkmanager 'ndk;<version>'" }
    $Env:ANDROID_NDK_HOME = $candidate.FullName
}
# One spelling of the NDK path for every run. Cargo records the environment of a build
# script, so a run where the caller set ANDROID_NDK_HOME and one where this script found
# the NDK would otherwise look like two different toolchains and re-run the build scripts
# of everything that looks at them.
$Env:ANDROID_NDK_HOME = (Resolve-Path $Env:ANDROID_NDK_HOME).Path
Write-Host "NDK: $Env:ANDROID_NDK_HOME"
Write-Host "target ABI: $Abi, profile: $Profile"

Push-Location (Join-Path $repo 'engine')
try {
    $args = @('ndk', '-t', $Abi, '--platform', '24', '-o', $out, 'build')
    if ($Profile -eq 'release') { $args += '--release' }
    elseif ($Profile -ne 'dev') { $args += '--profile'; $args += $Profile }
    & cargo @args
    if ($LASTEXITCODE -ne 0) { throw "cargo ndk failed ($LASTEXITCODE)" }
} finally {
    Pop-Location
}

# cargo-ndk copies every cdylib the workspace produced. The `woxi` crate builds one
# too. Only the JNI wrapper belongs in the APK.
Get-ChildItem $out -Recurse -Filter '*.so' |
    Where-Object { $_.BaseName -ne 'libwoxi_jni' } |
    ForEach-Object { Write-Host "removing stray library $($_.Name)"; Remove-Item $_.FullName }

Get-ChildItem $out -Recurse -Filter *.so | ForEach-Object {
    Write-Host ("library {0} ({1:N1} MB)" -f $_.FullName.Replace("$repo\", ''), ($_.Length / 1MB))
}
