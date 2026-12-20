# Audio Auxilary

**Stream your PC's sound to any phone, tablet or laptop on your local network — low latency, no cloud, no account, nothing to install on the listening device.**

Audio Auxilary is a native Windows desktop app and headless relay server written in Rust. It captures system audio (or a microphone) with WASAPI, encodes it to Opus, and serves a small embedded web receiver over HTTP + WebSocket. Scan the QR code, tap **Start listening**, and audio from your PC plays through the browser. There is also a tiny optional Android receiver app that discovers your PC on the Wi-Fi and plays the same stream in a secure WebView.

> **Note on the name:** “Auxilary” (with one *l*) is the intentional spelling of the app name.

![Audio Auxilary desktop app while live](docs/desktop-live.png)

## Highlights

- **System audio or microphone** — WASAPI loopback of any playback endpoint or capture from any microphone; follows the Windows default device or stays pinned to one.
- **Opus + automatic PCM fallback** — 48 kHz stereo in 20 ms frames. Browsers with WebCodecs `AudioDecoder` play the Opus stream directly through an `AudioWorklet`; on plain-HTTP LAN pages without those secure-context APIs, or on browsers without them, the receiver automatically switches to uncompressed 16-bit PCM over WebSocket and plays it with `ScriptProcessorNode`.
- **Zero-install web receiver** — responsive dark-glass UI embedded in the executable. Buffer presets (Low 60 ms / Balanced 120 ms / Smooth 220 ms), volume + mute, live visualizer, connection health, auto-reconnect, plus a web app manifest and home-screen icons.
- **Optional Android receiver app** — a 195 KB APK (`dist/AudioAuxilary-0.1.0.apk`) that finds your PC over mDNS, lists nearby senders, accepts a manual address, and plays the stream full-screen. A localhost loopback relay keeps the WebView in a secure context, so the phone gets the low-bitrate Opus path.
- **Remote media keys** — Previous / Play-Pause / Next buttons in the web receiver press the PC's media keys, so you can control Spotify, a browser or any other player from your phone.
- **Original PCstream Android app support (optional)** — a built-in UDP bridge speaks the protocol of [VitorRamos/audio_relay](https://github.com/VitorRamos/audio_relay): register on UDP 4052, receive raw PCM on UDP 4051, send `NEXT` / `PREV` on UDP 4053.
- **Native desktop GUI** — built with `eframe`/`egui`: scannable QR code, copy/open links, live output meter, listener list, one-click source / device / quality / port controls.
- **Headless CLI** — `serve`, `devices`, `discover` and `version`, plus `--legacy-udp`, `--open`, `--no-mdns` and device pinning.
- **Local network discovery** — advertises `_audioaux._tcp.local.` over mDNS so other PCs can find the relay with `audio-auxilary discover`.

| Desktop — live and bridging a PCstream phone | Desktop — connected listeners |
| --- | --- |
| ![Desktop live](docs/desktop-live.png) | ![Connected listeners](docs/desktop-listeners.png) |

## Quick start

1. Run `audio-auxilary.exe` (or `cargo run --release`).
2. Press **Start streaming**. If Windows Firewall asks, allow **Private networks**.
3. On a phone on the same Wi-Fi, scan the QR code and press **Start listening** in the browser.
4. Use the **Control your PC** buttons on the page to change tracks on the PC.

The desktop app starts idle; `audio-auxilary serve` starts streaming immediately.

### Download / build output

- Desktop relay: `target\release\audio-auxilary.exe` — self-contained (web assets, icons and fonts are embedded).
- Android receiver: [`dist\AudioAuxilary-0.1.0.apk`](dist/AudioAuxilary-0.1.0.apk) — signed release APK, Android 8.0+ (see [Android receiver app](#android-receiver-app)).
- Prebuilt downloads are also attached to the [v0.1.0 GitHub release](https://github.com/namblu/AudioAuxilary/releases/tag/v0.1.0): `AudioAuxilary-0.1.0.apk` and `audio-auxilary.exe`.

## Browser receiver

- **Playback path:** Opus packets are fed to `WebCodecs.AudioDecoder` and played through an `AudioWorklet` ring buffer. On plain `http://<lan-ip>` pages Chromium does not expose `AudioDecoder` or `audioWorklet` (they are secure-context only), so the client reconnects with `?format=pcm`, receives 3840-byte PCM frames and plays them with a `ScriptProcessorNode` ring buffer. It also falls back to PCM if Opus decoding is unavailable or fails.
- **Latency presets:** Low (60 ms prebuffer), Balanced (120 ms), Smooth (220 ms).
- **Reconnect:** If the PC restarts its stream, changes device or briefly drops the link, the page reconnects automatically with backoff.
- **Media controls:** `Previous`, `Play / Pause` and `Next` send a WebSocket JSON command that triggers Windows' standard media keys on the PC.
- **Home-screen touches:** web app manifest, theme colour and apple-touch icons are included; you can add the page to a phone's home screen from the browser menu.

## Android receiver app

The optional APK wraps the same embedded web receiver in a minimal native shell (no AndroidX, no third-party libraries, no microphone permission) for Android 8.0 and newer.

- **Nearby PCs** — browses mDNS for `_audioaux._tcp.` with Android's `NsdManager`, so any PC running Audio Auxilary with mDNS enabled appears automatically; tap **Refresh** to rescan.
- **Manual address** — type `192.168.1.20:8765` (the default port is assumed when omitted). The last used address is remembered.
- **Opus on the phone** — the PC speaks plain HTTP on the LAN, which Chromium treats as an insecure origin. The app therefore opens a small loopback TCP relay on `127.0.0.1:<random port>` and loads the receiver from there. That origin is a secure context, so `AudioDecoder` and `AudioWorklet` are available and the stream runs as Opus; WebViews without those APIs fall back to PCM automatically.
- **Listening experience** — full-screen receiver with the same controls as the web page (start/stop, quality presets, volume, visualizer, media keys), a **Change PC** button, a retry screen when the PC is unreachable, keep-screen-on while connected, and volume keys routed to media volume.

Install it by opening [`dist\AudioAuxilary-0.1.0.apk`](dist/AudioAuxilary-0.1.0.apk) on the phone (allow install from unknown sources) or with `adb install -r dist\AudioAuxilary-0.1.0.apk`. The APK is self-signed, so Android shows the usual sideload prompt. See [`android/README.md`](android/README.md) for how it is built and signed.

## The original PCstream / audio_relay app

The upstream project at [VitorRamos/audio_relay](https://github.com/VitorRamos/audio_relay) is an Android client (`PCstream`) plus a Linux PulseAudio sender. Audio Auxilary keeps its modern WebSocket transport and adds the useful pieces of that design natively:

| Upstream feature | In Audio Auxilary |
| --- | --- |
| UDP discovery/registration on port 4052 | Optional UDP bridge; any datagram from the phone registers its IP (the old app sends `Iam a server`). |
| Raw PCM s16le, 48 kHz stereo, 2048-byte datagrams to client port 4051 | Same raw PCM frames the engine already produces, re-chunked into exact 2048-byte datagrams. |
| `NEXT` / `PREV` UDP commands on port 4053 (MPRIS on Linux) | Windows media keys (`VK_MEDIA_NEXT_TRACK`, `VK_MEDIA_PREV_TRACK`, plus `PLAYPAUSE`). |
| Phone UI: start/stop, broadcast button, connection status | Web receiver with start/stop, reconnect and status; the old phone's broadcast button can be pressed again at any time to re-register. |
| aptX / aptX HD (`--with-aptx`, `--hd`) | **Not included.** The upstream aptX code is GPLv3 and the phone's raw-PCM mode already works. Turn the phone's aptX option **off**. |

### Legacy UDP bridge protocol

| Direction | UDP port | Payload |
| --- | --- | --- |
| Phone → PC | 4052 | Any non-empty datagram (original app: `Iam a server`). The newest phone to register becomes the active legacy client. |
| PC → Phone | 4051 | Raw PCM, signed 16-bit little-endian, 48 kHz stereo. Every datagram is exactly 2048 bytes (10.67 ms); the stream is buffered so no short packets are sent. |
| Phone → PC | 4053 | `NEXT` or `PREV` (the original null-terminated ASCII); `PLAYPAUSE` / `TOGGLE` are also accepted. Matching is case-insensitive. |

Enable it in the desktop app with the **PCSTREAM UDP BRIDGE** toggle, or from the CLI:

```powershell
audio-auxilary serve --legacy-udp
audio-auxilary serve --no-legacy-udp
```

While a bridge is active the desktop listener list shows `PCstream Android app` with a **UDP** tag. Windows Firewall may need to allow inbound UDP 4052 and 4053 on private networks for phones to reach it (the PC sends audio out to the phone's UDP 4051 from an ephemeral port). The bridge is a clean-room implementation of the wire protocol; no upstream GPL code is bundled.

## Screenshots

**Web receiver (phone):**

| Idle / stream live on PC | Listening live |
| --- | --- |
| ![Web idle](docs/web-mobile-idle.png) | ![Web live](docs/web-mobile-live.png) |

**Desktop when idle:**

![Desktop idle](docs/desktop-idle.png)

## CLI

```
audio-auxilary [OPTIONS]              Open the desktop app
audio-auxilary serve [OPTIONS]        Run a headless relay server (starts streaming immediately)
audio-auxilary devices [OPTIONS]      List available Windows audio endpoints
audio-auxilary discover [OPTIONS]     Browse the local network for senders via mDNS
audio-auxilary version                Print the version
```

| Option | Description |
| --- | --- |
| `-p, --port <PORT>` | HTTP + WebSocket port (default `8765`). |
| `-b, --bitrate <KBPS>` | Opus target bitrate, 16–256 kbps (default `128`). Accepts `128`, `160k`, etc. |
| `-s, --source <SOURCE>` | `system` (loopback) or `microphone` (default `system`). |
| `-d, --device <NAME\|ID>` | Pin a device by endpoint ID, exact name, unique substring, or `default`. |
| `--no-mdns` / `--mdns` | Disable/enable mDNS advertising. |
| `--legacy-udp` / `--no-legacy-udp` | Enable/disable the PCstream UDP bridge. |
| `--open` | Open the listen page in the default browser. |
| `--timeout <SECONDS>` | Browse duration for `discover` (default 3). |

Examples:

```powershell
audio-auxilary serve --open
audio-auxilary serve --port 8765 --bitrate 160 --source system
audio-auxilary serve --source microphone --no-mdns
audio-auxilary serve --legacy-udp
audio-auxilary devices --source microphone
audio-auxilary discover --timeout 5
```

GUI changes are saved to `%APPDATA%\AudioAuxilary\config.json`. Flag overrides on `serve` apply only to that run; they are not written back to the config file.

## HTTP / WebSocket API

| Route | Purpose |
| --- | --- |
| `GET /` | Embedded web receiver. |
| `GET /healthz` | Returns `ok`. |
| `GET /api/info` | Relay state as JSON. |
| `GET /api/qr.svg` | QR code SVG. Query: `target=primary\|lan\|local`, `size=<2..32>`, `dark=%23RRGGBB`, `light=%23RRGGBB`. |
| `GET /ws?format=opus\|pcm` | Audio stream WebSocket (default `opus`). |
| `GET /manifest.webmanifest`, `/icon-*.png`, `/favicon.ico`, `/fonts/*.woff2` | Static PWA assets. |

`GET /api/info` sample:

```json
{
  "app": "Audio Auxilary",
  "version": "0.1.0",
  "name": "Audio Auxilary on My-PC",
  "active": true,
  "stream": {
    "id": 1,
    "source": "system",
    "source_label": "System Audio",
    "device_name": "Speakers (Realtek(R) Audio)",
    "sample_rate": 48000,
    "channels": 2,
    "frame_ms": 20,
    "frame_samples": 960,
    "bitrate_kbps": 128,
    "started_at_ms": 1797696179154
  },
  "listeners": 1,
  "port": 8765,
  "local_url": "http://localhost:8765",
  "lan_urls": ["http://192.168.1.20:8765"],
  "mdns": true,
  "legacy_udp": false
}
```

### WebSocket protocol

Server → client JSON events:

```json
{"type":"hello","app":"Audio Auxilary","version":"0.1.0","name":"Audio Auxilary on My-PC","format":"opus","active":true,"stream":{...},"serverTimeMs":1797696179154}
{"type":"stream_started","stream":{...}}
{"type":"stream_stopped","reason":"Stopped"}
```

Binary messages are typed by the connection's `format` query parameter:

- `format=opus` — one raw Opus packet per WebSocket binary message (20 ms, 48 kHz stereo).
- `format=pcm` — 3840 bytes of s16le 48 kHz stereo PCM per message (20 ms).

Client → server commands:

```json
{"type":"media","action":"previous"}
{"type":"media","action":"playpause"}
{"type":"media","action":"next"}
```

The server sends WebSocket pings every 12 seconds and answers client pings. `hello` is sent immediately on connect; listeners are tracked in the GUI/API and removed when the socket closes.

## How it works

```
 WASAPI loopback / mic
 (48 kHz stereo f32, 20 ms)
          │
          ▼
 ┌────────────────────┐   Opus + PCM frames    ┌──────────────────────┐
 │  capture thread    │ ─────────────────────▶ │  engine / broadcast  │
 │  wasapi + opus     │                        │  tokio::broadcast    │
 └────────────────────┘                        └───────┬──────┬───────┘
                                                       │      │
                              WebSocket listeners ◀────┘      └────▶ legacy UDP bridge
                              (Opus or PCM, per client)              (PCM 4051, opt-in)
```

| Area | Files |
| --- | --- |
| Entry point, CLI parsing | `src/main.rs` |
| Capture and device enumeration | `src/audio/wasapi.rs`, `src/audio/mod.rs` |
| Opus encoder, PCM conversion | `src/codec.rs` |
| Stream orchestration, discovery, URLs, listeners | `src/engine.rs`, `src/discovery.rs`, `src/qr.rs` |
| HTTP + WebSocket server and embedded assets | `src/server.rs`, `src/web/` |
| Desktop GUI | `src/gui.rs` |
| PCstream UDP bridge | `src/legacy.rs` |
| Remote media keys | `src/media.rs` |
| Settings persistence | `src/config.rs` |
| Android receiver shell + loopback relay | `android/app/src/main/java/com/audioauxilary/receiver/` |

- Capture requests 48 kHz stereo float32 shared-mode WASAPI (`AUTOCONVERTPCM`), accumulates samples into 960-frame (20 ms) blocks, encodes each block to Opus (VBR, 16–256 kbps) and converts it to s16le PCM. Both representations travel in one broadcast event.
- Audio is captured with `wasapi` (event-driven, loopback of the selected render endpoint, or the selected capture endpoint for microphone). The engine runs a small multi-thread Tokio runtime (server, legacy bridge, signals); capture is a dedicated OS thread.
- mDNS advertising is handled by `mdns-sd` on `_audioaux._tcp.local.` with TXT properties including the app version and port. `discover` browses the same service.
- GUI and CLI share one `Engine`; the GUI polls lightweight snapshots (level, stats, listeners, settings) each frame.

## Build from source

Prerequisites on Windows:

- Rust 1.85+ (stable MSVC toolchain, `x86_64-pc-windows-msvc`)
- Visual Studio Build Tools with the C++ workload and a Windows 10/11 SDK
- CMake (bundled with Visual Studio Build Tools works; needed to build the vendored libopus for the `opus` crate)

```powershell
cargo build --release
cargo test
```

Windows helper shell (if `cargo` is not on `PATH` yet):

```powershell
$env:Path = "$env:USERPROFILE\.cargo\bin;$env:Path"
$env:LIB = "C:\Program Files (x86)\Microsoft Visual Studio\18\BuildTools\VC\Tools\MSVC\14.52.37025\lib\x64;C:\Program Files (x86)\Windows Kits\10\Lib\10.0.26100.0\ucrt\x64;C:\Program Files (x86)\Windows Kits\10\Lib\10.0.26100.0\um\x64"
$env:Path = "C:\Program Files (x86)\Microsoft Visual Studio\18\BuildTools\Common7\IDE\CommonExtensions\Microsoft\CMake\CMake\bin;C:\Program Files (x86)\Microsoft Visual Studio\18\BuildTools\VC\Tools\MSVC\14.52.37025\bin\HostX64\x64;$env:Path"
cargo build --release
```

Adjust the Visual Studio / SDK version paths if your installation differs. The app itself uses only the MSVC linker from `LIB`; CMake is needed at compile time for libopus and for the Windows resource script that embeds the icon.

### Android APK

Prerequisites: JDK 17+ and an Android SDK with platform 35 and build-tools 35.0.0. Create a signing key and `android\keystore.properties` once (see [`android/README.md`](android/README.md)), then:

```powershell
powershell -ExecutionPolicy Bypass -File scripts\build_android.ps1
# -> dist\AudioAuxilary-0.1.0.apk

# or an installable debug build, no keystore needed:
powershell -ExecutionPolicy Bypass -File scripts\build_android.ps1 -Debug
```

Gradle wrapper 8.11.1 and Android Gradle Plugin 8.7.3 are pinned in `android/`; the app module has no dependencies.

## Firewall & network notes

- Allow `audio-auxilary.exe` through **Windows Defender Firewall** for **Private** networks the first time Windows asks. TCP `8765` (or your chosen port) is required; inbound UDP `4052` and `4053` are only needed when the PCstream bridge is on; UDP `5353` is used by mDNS when advertising.
- Both devices must be on the same LAN / Wi-Fi and the access point must not have “client isolation” enabled. Guest Wi-Fi networks often block device-to-device traffic.
- If multiple interfaces exist (VPNs, virtual adapters, WSL, VMware), Audio Auxilary ranks physical Wi-Fi/Ethernet adapters first for the QR code link. The **Copy link** button copies the primary URL, and the local URL is shown below it; all `lan_urls` are listed in `/api/info`.
- The web page loads from `http://<pc>:<port>`. Browser playback works over plain HTTP on the LAN; no TLS certificate is needed because the page and WebSocket come from the same origin. On plain HTTP, Chromium browsers hide `AudioDecoder`/`AudioWorklet`, so the receiver uses PCM + `ScriptProcessorNode` there; desktop `http://localhost` and the Android app's localhost relay get the Opus path. Service workers and similar features remain HTTPS/localhost-only — the app itself does not need them.

## Troubleshooting

| Symptom | Things to check |
| --- | --- |
| No audio / `No audio is being sent` | Press **Start streaming**; make sure something is playing on the selected output device. For microphone capture check Windows microphone privacy settings. |
| Phone shows `PC unreachable` | Same Wi-Fi? Firewall allows the exe on Private networks? Try the QR link or `http://<lan-ip>:<port>`. |
| Stream is live but silent | The selected device may not be the one playing audio. Switch **Playback device** in Setup (or `--device`). Some apps use exclusive mode. |
| Page loads but no sound on iPhone/Safari | The client falls back to PCM automatically. Make sure the ring/silent switch is not muting media and that you tapped **Start listening** (autoplay policy). |
| Web media buttons do nothing | Windows media keys act on the player that currently owns media playback (SMTC). Start playback first; the debug log prints `remote media control ... delivered=true` on Windows. |
| Old PCstream app never connects | Enable the UDP bridge on the PC, turn **aptX off** in the old app, and press its broadcast button again. Allow inbound UDP 4052/4053 through the firewall. |
| Android app lists no PCs | mDNS may be blocked on the network, the PC may be running with `--no-mdns`, or the phone is on another subnet/VPN. Type the PC's address shown in the desktop app into **Connect manually**. |
| Android app says "Connection failed" | Same Wi-Fi? Windows Firewall allows TCP 8765 on Private networks? Try `http://<pc-ip>:8765` in the phone's browser; if that loads, the network path is fine and the address was probably mistyped. |
| Android app loads the page but playback fails | Update **Android System WebView** in the Play Store. Older WebViews fall back to PCM automatically, but a very old one may lack both AudioWorklet and ScriptProcessorNode. |
| Port 8765 is already in use | Change the port in setup (Apply) or `--port 8766`, or close the other instance. |
| `discover` finds nothing | The sender may have `--no-mdns` set, a firewall may block UDP 5353, or the network may block multicast. Use the QR code/URL instead. |

## Credits & licenses

- Audio Auxilary is released under the [MIT License](LICENSE).
- Fonts embedded in the GUI and web UI: **Manrope** and **Sora**, licensed under the SIL Open Font License 1.1 (license texts in `src/web/fonts/`).
- Opus encoding via `opus` / bundled `libopus` (BSD-style, Xiph.Org).
- Built with `eframe`/`egui`, `axum`, `tokio`, `wasapi`, `mdns-sd`, `qrcode`, `local-ip-address`, `open` and other crates listed in `Cargo.toml`.
- Protocol inspiration and compatibility target: [VitorRamos/audio_relay](https://github.com/VitorRamos/audio_relay) (PCstream). This project is an independent Rust implementation; no upstream GPL code (including the aptX codec) is included.
- The Android app uses only the Android SDK and Gradle/Android Gradle Plugin (Apache-2.0) at build time; the shipped APK contains no third-party libraries.
- “AudioRelay” is a separate commercial product; Audio Auxilary is an independent, from-scratch project with an intentionally different name and spelling.
