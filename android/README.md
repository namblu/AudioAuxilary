# Audio Auxilary for Android

A thin Android receiver app (minSdk 26 / Android 8.0+, targetSdk 35) that finds
Audio Auxilary on your Wi-Fi and plays the stream in a full-screen WebView.

- **APK:** [`dist/AudioAuxilary-0.1.0.apk`](../dist/AudioAuxilary-0.1.0.apk) (release, self-signed)
- **Package:** `com.audioauxilary.receiver`
- **Source:** this folder (`MainActivity.java`, `LoopbackProxy.java`)

## How it works

1. **Discovery** — the app browses mDNS for `_audioaux._tcp.` services with
   `NsdManager`, so every PC running Audio Auxilary with mDNS enabled shows up
   under **Nearby PCs**. You can also type an address such as `192.168.1.20:8765`.
2. **Loopback relay** — Chromium only enables secure-context APIs (`WebCodecs`
   `AudioDecoder`, `AudioWorklet`) on HTTPS or `localhost`. The PC serves plain
   HTTP on the LAN, so the app starts a tiny local TCP relay (`LoopbackProxy`)
   on `127.0.0.1:<random port>` and loads the WebView from there.
3. **Playback** — the WebView gets the PC's embedded web receiver through the
   relay, which is a secure context: the stream runs as **Opus** through
   `AudioDecoder` + `AudioWorklet`, just like on `http://localhost` on a desktop.
   If a device's WebView is older and lacks those APIs, the receiver falls back
   to PCM + `ScriptProcessorNode` automatically.

No audio is decoded or re-encoded in Java; the APK is only ~195 KB and has no
third-party libraries. The PC app must be running (use `audio-auxilary serve`
for a headless sender) and Windows Firewall must allow TCP `8765` on private
networks.

## Install

Enable **Install unknown apps** for your file manager or browser, then open the
APK on the phone, or use adb:

```powershell
adb install -r dist\AudioAuxilary-0.1.0.apk
```

Keep both devices on the same Wi-Fi. Tap a discovered PC, or enter its address.
While connected the app keeps the screen on, routes volume keys to media volume
and shows a **Change PC** / back button to return to the picker.

## Build from source

Requirements:

- JDK 17+ (`java` and `keytool` on `PATH`)
- Android SDK with `platforms;android-35` and `build-tools;35.0.0`
  (set `ANDROID_HOME`, or create `android/local.properties` containing
  `sdk.dir=C\:\\Android\\Sdk`)
- Network access on the first build for Gradle 8.11.1 and Android Gradle Plugin
  8.7.3

Signed release APK (also copies it to `dist/AudioAuxilary-<version>.apk`):

```powershell
# 1. Create a signing key once and configure it (keystore and properties are git-ignored)
keytool -genkeypair -v -keystore android\audioauxilary-release.jks -alias audioauxilary `
  -keyalg RSA -keysize 2048 -validity 10000
Copy-Item android\keystore.properties.example android\keystore.properties
# edit android\keystore.properties and set the two passwords

# 2. Build
powershell -ExecutionPolicy Bypass -File scripts\build_android.ps1
```

Debug APK (debug-signed automatically, good for trying changes on a device):

```powershell
powershell -ExecutionPolicy Bypass -File scripts\build_android.ps1 -Debug
# -> dist\AudioAuxilary-0.1.0-debug.apk
```

Or run Gradle directly from `android\`:

```powershell
.\gradlew.bat assembleDebug
.\gradlew.bat assembleRelease
```

Launcher icons are generated from `assets/icon.png`:

```powershell
python scripts\make_android_icons.py
```

## Layout

| Path | Purpose |
| --- | --- |
| `app/src/main/java/com/audioauxilary/receiver/MainActivity.java` | Picker UI, mDNS discovery via `NsdManager`, WebView setup and lifecycle |
| `app/src/main/java/com/audioauxilary/receiver/LoopbackProxy.java` | Localhost TCP relay to the PC's HTTP/WebSocket server |
| `app/src/main/AndroidManifest.xml` | Internet + network/multicast permissions, cleartext LAN traffic |
| `app/src/main/res/` | Theme, colours, adaptive/legacy launcher icons |
| `app/build.gradle` | Single-module app, no dependencies, optional release signing |

## Notes

- The APK has no `android.permission.RECORD_AUDIO`; it is a listener only.
- The release APK in `dist/` is signed with a project-local self-signed key.
  Android shows the usual "installed from unknown source" prompt; Play Protect
  may ask you to confirm. Future releases must be signed with the same key to
  update in place.
- The **original PCstream app** remains a separate install. This app uses the
  modern WebSocket receiver and does not talk to the legacy UDP bridge.
