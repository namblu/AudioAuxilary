# Builds the Android receiver APK and copies it into dist/.
#
# Requirements:
#   - JDK 17+ on PATH
#   - Android SDK with platform 35 and build-tools 35.0.0
#     (set ANDROID_HOME, or put sdk.dir=... in android/local.properties)
#   - For a signed release APK: android/keystore.properties (see android/README.md)
#
# Usage:
#   powershell -ExecutionPolicy Bypass -File scripts/build_android.ps1
#   powershell -ExecutionPolicy Bypass -File scripts/build_android.ps1 -Debug
param(
    [switch]$Debug
)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$android = Join-Path $root 'android'
$gradleFile = Join-Path $android 'app\build.gradle'

$versionMatch = Select-String -Path $gradleFile -Pattern 'versionName "([^"]+)"'
if (-not $versionMatch) { throw 'Could not read versionName from android/app/build.gradle' }
$version = $versionMatch.Matches[0].Groups[1].Value

$task = if ($Debug) { 'assembleDebug' } else { 'assembleRelease' }
if (-not $Debug -and -not (Test-Path (Join-Path $android 'keystore.properties'))) {
    throw "Release signing is not configured. Copy android/keystore.properties.example to android/keystore.properties and create a keystore (see android/README.md), or build an installable debug APK with -Debug."
}
if (-not $env:ANDROID_HOME) {
    $localProps = Join-Path $android 'local.properties'
    if (Test-Path $localProps) {
        $line = Select-String -Path $localProps -Pattern '^sdk\.dir=(.+)$' | Select-Object -First 1
        if ($line) {
            $env:ANDROID_HOME = $line.Matches[0].Groups[1].Value.Replace('\:', ':').Replace('\\', '\')
            $env:ANDROID_SDK_ROOT = $env:ANDROID_HOME
        }
    }
}

Push-Location $android
try {
    & .\gradlew.bat $task --no-daemon
    if ($LASTEXITCODE -ne 0) { throw "Gradle build failed with exit code $LASTEXITCODE" }
} finally {
    Pop-Location
}

if ($Debug) {
    $apk = Join-Path $android 'app\build\outputs\apk\debug\app-debug.apk'
    $name = "AudioAuxilary-$version-debug.apk"
} else {
    $apk = Join-Path $android 'app\build\outputs\apk\release\app-release.apk'
    $name = "AudioAuxilary-$version.apk"
}
if (-not (Test-Path $apk)) { throw "APK not found at $apk" }

$dist = Join-Path $root 'dist'
New-Item -ItemType Directory -Force -Path $dist | Out-Null
$target = Join-Path $dist $name
Copy-Item $apk $target -Force
Write-Output "APK ready: $target ($([math]::Round((Get-Item $target).Length / 1KB, 1)) KB)"
