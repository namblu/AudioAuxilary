//! Command-line entry point for Audio Auxilary.
//!
//! With no arguments the desktop app opens. `serve` runs a headless relay
//! server, `devices` lists WASAPI endpoints and `discover` browses mDNS.

use std::process::ExitCode;
use std::time::Duration;

use audio_auxilary::audio;
use audio_auxilary::config::{self, Settings, SourceKind};
use audio_auxilary::discovery;
use audio_auxilary::engine::Engine;
use audio_auxilary::{APP_NAME, VERSION};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    Gui,
    Serve,
    Devices,
    Discover,
    Version,
    Help,
}

#[derive(Debug, Default)]
struct Cli {
    mode: Option<Mode>,
    port: Option<u16>,
    bitrate: Option<u32>,
    source: Option<SourceKind>,
    device: Option<String>,
    mdns: Option<bool>,
    legacy_udp: Option<bool>,
    open: bool,
    timeout: Option<u64>,
}

const HELP: &str = "\
Audio Auxilary - stream your PC's audio to any device on your local network.

USAGE:
    audio-auxilary [OPTIONS]              Open the desktop app
    audio-auxilary serve [OPTIONS]        Run a headless relay server (starts streaming immediately)
    audio-auxilary devices [OPTIONS]      List available Windows audio endpoints
    audio-auxilary discover [OPTIONS]     Browse the local network for senders via mDNS
    audio-auxilary version                Print the version

OPTIONS:
    -p, --port <PORT>          HTTP + WebSocket port (default 8765)
    -b, --bitrate <KBPS>       Opus target bitrate, 16-256 kbps (default 128)
    -s, --source <SOURCE>      system | microphone (default: system)
    -d, --device <NAME|ID>     Pin an audio device; use \"default\" to follow the Windows default
        --no-mdns              Do not advertise the relay over mDNS
        --mdns                 Advertise the relay over mDNS (overrides a saved --no-mdns)
        --legacy-udp           Also feed the original PCstream Android app (UDP 4052/4053 -> 4051, raw PCM)
        --no-legacy-udp        Disable the PCstream UDP bridge (overrides a saved setting)
        --open                 Open the listen page in the default browser
        --timeout <SECONDS>    Browse duration for `discover` (default 3)
    -h, --help                 Show this help
    -V, --version              Print the version

EXAMPLES:
    audio-auxilary
    audio-auxilary serve --open
    audio-auxilary serve --port 8765 --bitrate 160 --source system
    audio-auxilary serve --source microphone --no-mdns
    audio-auxilary serve --legacy-udp
    audio-auxilary devices --source microphone
    audio-auxilary discover --timeout 5
";

fn parse_bitrate(raw: &str) -> Result<u32, String> {
    let value = raw.trim().to_ascii_lowercase();
    let digits: String = value.chars().take_while(|c| c.is_ascii_digit()).collect();
    if digits.is_empty() {
        return Err(format!(
            "Invalid bitrate `{raw}`. Try something like 128 or 160k."
        ));
    }
    let mut kbps: u32 = digits
        .parse()
        .map_err(|_| format!("Invalid bitrate `{raw}`."))?;
    if value.ends_with("bps") && !value.ends_with("kbps") {
        kbps /= 1000;
    }
    if !(16..=256).contains(&kbps) {
        return Err(format!(
            "Bitrate must be between 16 and 256 kbps (got {kbps})."
        ));
    }
    Ok(kbps)
}

fn parse_port(raw: &str) -> Result<u16, String> {
    let port: u16 = raw
        .trim()
        .parse()
        .map_err(|_| format!("Invalid port `{raw}`. Use a number between 1 and 65535."))?;
    if port == 0 {
        return Err("Port must be between 1 and 65535.".into());
    }
    Ok(port)
}

fn parse_source(raw: &str) -> Result<SourceKind, String> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "system" | "loopback" | "speakers" | "playback" => Ok(SourceKind::System),
        "microphone" | "mic" | "input" => Ok(SourceKind::Microphone),
        other => Err(format!(
            "Unknown source `{other}`. Use `system` or `microphone`."
        )),
    }
}

fn take_value(
    args: &mut impl Iterator<Item = String>,
    inline: Option<&str>,
    flag: &str,
) -> Result<String, String> {
    if let Some(value) = inline {
        return Ok(value.to_string());
    }
    args.next()
        .ok_or_else(|| format!("Option {flag} needs a value."))
}

fn parse_cli(args: Vec<String>) -> Result<Cli, String> {
    let mut cli = Cli::default();
    let mut iter = args.into_iter();

    while let Some(arg) = iter.next() {
        let (flag, inline) = match arg.split_once('=') {
            Some((f, v)) if f.starts_with("--") => (f.to_string(), Some(v.to_string())),
            _ => (arg.clone(), None),
        };
        let inline_ref = inline.as_deref();

        match flag.as_str() {
            "-h" | "--help" | "help" => {
                cli.mode = Some(Mode::Help);
            }
            "-V" | "--version" | "version" => {
                if cli.mode.is_none() {
                    cli.mode = Some(Mode::Version);
                }
            }
            "-p" | "--port" => {
                let value = take_value(&mut iter, inline_ref, "--port")?;
                cli.port = Some(parse_port(&value)?);
            }
            "-b" | "--bitrate" => {
                let value = take_value(&mut iter, inline_ref, "--bitrate")?;
                cli.bitrate = Some(parse_bitrate(&value)?);
            }
            "-s" | "--source" => {
                let value = take_value(&mut iter, inline_ref, "--source")?;
                cli.source = Some(parse_source(&value)?);
            }
            "-d" | "--device" => {
                let value = take_value(&mut iter, inline_ref, "--device")?;
                cli.device = Some(value);
            }
            "--no-mdns" => cli.mdns = Some(false),
            "--mdns" => cli.mdns = Some(true),
            "--legacy-udp" => cli.legacy_udp = Some(true),
            "--no-legacy-udp" => cli.legacy_udp = Some(false),
            "--open" => cli.open = true,
            "--timeout" => {
                let value = take_value(&mut iter, inline_ref, "--timeout")?;
                let secs: u64 = value
                    .trim()
                    .parse()
                    .map_err(|_| format!("Invalid timeout `{value}`. Use whole seconds."))?;
                cli.timeout = Some(secs.clamp(1, 60));
            }
            "serve" | "devices" | "discover" => {
                if cli.mode.is_some() {
                    return Err(format!("Unexpected command `{flag}`."));
                }
                cli.mode = Some(match flag.as_str() {
                    "serve" => Mode::Serve,
                    "devices" => Mode::Devices,
                    _ => Mode::Discover,
                });
            }
            other if other.starts_with('-') => {
                return Err(format!(
                    "Unknown option `{other}`. Run `audio-auxilary --help` for usage."
                ));
            }
            other => {
                return Err(format!(
                    "Unknown command `{other}`. Run `audio-auxilary --help` for usage."
                ));
            }
        }
    }

    Ok(cli)
}

fn resolve_device(settings: &mut Settings, spec: &str) -> Result<(), String> {
    let spec = spec.trim();
    if spec.is_empty() || spec.eq_ignore_ascii_case("default") || spec.eq_ignore_ascii_case("auto")
    {
        settings.device_id = None;
        return Ok(());
    }

    let devices = audio::list_devices(settings.source)
        .map_err(|e| format!("Could not list audio devices: {e}"))?;
    if let Some(device) = devices.iter().find(|d| d.id == spec) {
        settings.device_id = Some(device.id.clone());
        return Ok(());
    }
    if let Some(device) = devices.iter().find(|d| d.name.eq_ignore_ascii_case(spec)) {
        settings.device_id = Some(device.id.clone());
        return Ok(());
    }
    let needle = spec.to_ascii_lowercase();
    let matches: Vec<_> = devices
        .iter()
        .filter(|d| d.name.to_ascii_lowercase().contains(&needle))
        .collect();
    if matches.len() == 1 {
        settings.device_id = Some(matches[0].id.clone());
        return Ok(());
    }

    let mut available = String::new();
    for device in &devices {
        available.push_str(&format!(
            "\n  - {}{}",
            device.name,
            if device.is_default { " (default)" } else { "" }
        ));
    }
    if matches.is_empty() {
        Err(format!(
            "No {} device matches `{spec}`. Available:{available}",
            settings.source.label()
        ))
    } else {
        Err(format!(
            "`{spec}` matches more than one device. Be more specific:{available}"
        ))
    }
}

fn apply_overrides(mut settings: Settings, cli: &Cli) -> Result<Settings, String> {
    if let Some(port) = cli.port {
        settings.port = port;
    }
    if let Some(bitrate) = cli.bitrate {
        settings.bitrate_kbps = bitrate;
    }
    if let Some(source) = cli.source {
        if settings.source != source && cli.device.is_none() {
            settings.device_id = None;
        }
        settings.source = source;
    }
    if let Some(mdns) = cli.mdns {
        settings.mdns = mdns;
    }
    if let Some(legacy_udp) = cli.legacy_udp {
        settings.legacy_udp = legacy_udp;
    }
    if let Some(device) = &cli.device {
        resolve_device(&mut settings, device)?;
    }
    Ok(settings.sanitized())
}

fn init_logging() {
    use tracing_subscriber::EnvFilter;
    let filter = EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| EnvFilter::new("info,audio_auxilary=info"));
    let _ = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_target(false)
        .compact()
        .try_init();
}

fn run_serve(cli: &Cli) -> Result<(), String> {
    let settings = apply_overrides(config::load_settings(), cli)?;
    let mdns_enabled = settings.mdns;
    let engine = Engine::new(settings, mdns_enabled).map_err(|e| format!("{e:#}"))?;

    let snap = engine.snapshot();
    let s = &snap.settings;
    println!("{APP_NAME} {VERSION} - local audio relay");
    println!(
        "  Source     : {} ({})",
        s.source.label(),
        if s.device_id.is_some() {
            "pinned device"
        } else {
            "Windows default"
        }
    );
    println!(
        "  Quality    : Opus {} kbps | 48 kHz stereo | 20 ms frames",
        s.bitrate_kbps
    );
    println!("  On this PC : {}", snap.local_url);
    if let Some(lan) = snap.lan_urls.first() {
        println!("  On Wi-Fi   : {lan}");
    }
    if snap.lan_urls.len() > 1 {
        println!("  Other IPs  : {}", snap.lan_urls[1..].join("  "));
    }
    let mdns_line = if mdns_enabled {
        if snap.mdns_active {
            "advertising _audioaux._tcp.local."
        } else {
            "enabled, but unavailable on this network"
        }
    } else {
        "disabled"
    };
    println!("  mDNS       : {mdns_line}");
    if s.legacy_udp {
        if snap.legacy_udp_active {
            println!(
                "  PCstream   : UDP bridge active | announce :{} | PCM out :{} | commands :{}",
                audio_auxilary::legacy::REGISTER_PORT,
                audio_auxilary::legacy::AUDIO_PORT,
                audio_auxilary::legacy::COMMAND_PORT
            );
        } else {
            println!("  PCstream   : enabled, but UDP 4052/4053 could not be bound");
        }
    }
    println!("  Web player : open the address above on any device on the same Wi-Fi");

    match engine.start_stream() {
        Ok(info) => println!(
            "  Streaming  : started | {} from {}",
            info.source_label, info.device_name
        ),
        Err(e) => eprintln!("  Streaming  : could not start - {e}"),
    }
    println!("  Press Ctrl+C to stop.");

    if cli.open {
        if let Err(e) = open::that_detached(&snap.primary_url) {
            eprintln!("Could not open the browser: {e}");
        }
    }

    engine.block_until_ctrl_c();
    engine.shutdown();
    println!("Stopped. Bye!");
    Ok(())
}

fn run_devices(cli: &Cli) -> Result<(), String> {
    let source = cli.source.unwrap_or(SourceKind::System);
    let devices = audio::list_devices(source)?;
    println!("{} devices ({}):", source.label(), devices.len());
    if devices.is_empty() {
        println!("  No active endpoints found. Is the Windows audio service running?");
        return Ok(());
    }
    for device in &devices {
        let marker = if device.is_default { "*" } else { " " };
        println!(
            "{marker} {}{}",
            device.name,
            if device.is_default { "  (default)" } else { "" }
        );
        println!("    id: {}", device.id);
    }
    println!("\n* = current Windows default. Pass a name or id to `--device` to pin it.");
    Ok(())
}

fn run_discover(cli: &Cli) -> Result<(), String> {
    let timeout = Duration::from_secs(cli.timeout.unwrap_or(3));
    println!(
        "Browsing for _audioaux._tcp.local. for {} second(s)...",
        timeout.as_secs()
    );
    let found = discovery::discover(timeout)?;
    if found.is_empty() {
        println!("No Audio Auxilary senders answered. Make sure one is running on this network.");
        return Ok(());
    }
    for item in found {
        println!("\n{}  (v{})", item.name, item.version);
        println!("  host : {}:{}", item.host, item.port);
        if item.urls().is_empty() {
            println!("  urls : (no IPv4 address resolved yet)");
        } else {
            for url in item.urls() {
                println!("  url  : {url}");
            }
        }
    }
    Ok(())
}

fn main() -> ExitCode {
    let cli = match parse_cli(std::env::args().skip(1).collect()) {
        Ok(cli) => cli,
        Err(e) => {
            eprintln!("error: {e}");
            return ExitCode::from(2);
        }
    };

    let mode = cli.mode.unwrap_or(Mode::Gui);
    if mode == Mode::Help {
        print!("{HELP}");
        return ExitCode::SUCCESS;
    }
    if mode == Mode::Version {
        println!("{APP_NAME} {VERSION}");
        return ExitCode::SUCCESS;
    }

    init_logging();

    let result = match mode {
        Mode::Serve => run_serve(&cli),
        Mode::Devices => run_devices(&cli),
        Mode::Discover => run_discover(&cli),
        Mode::Gui => run_gui(&cli),
        Mode::Version | Mode::Help => Ok(()),
    };

    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}

fn run_gui(cli: &Cli) -> Result<(), String> {
    let settings = apply_overrides(config::load_settings(), cli)?;
    let engine = Engine::new(settings, true).map_err(|e| format!("{e:#}"))?;
    if cli.open {
        let _ = open::that_detached(&engine.snapshot().primary_url);
    }

    #[cfg(windows)]
    {
        let result = audio_auxilary::gui::run(std::sync::Arc::clone(&engine));
        engine.shutdown();
        result.map_err(|e| format!("The desktop window could not start: {e}"))
    }

    #[cfg(not(windows))]
    {
        let _ = engine;
        Err("The desktop app is only available on Windows; use `audio-auxilary serve` here.".into())
    }
}
