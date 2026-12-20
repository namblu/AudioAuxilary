//! The relay engine: owns the HTTP/WebSocket hub, the capture thread and
//! discovery. It is safe to share behind an `Arc` between the GUI, CLI and
//! server tasks.

use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex, MutexGuard, RwLock, RwLockReadGuard, RwLockWriteGuard};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use anyhow::{anyhow, Context, Result};
use bytes::Bytes;
use tokio::net::TcpListener;
use tokio::runtime::Runtime;
use tokio::sync::broadcast;
use tokio::task::JoinHandle as TokioJoinHandle;
use tokio_util::sync::CancellationToken;

use crate::audio::{self, CaptureRequest, DeviceInfo};
use crate::config::{self, Settings, SourceKind};
use crate::discovery::{self, Advert};
use crate::events::{LegacyClientInfo, ListenerInfo, PublicInfo, RelayEvent, Snapshot, StreamInfo};
use crate::legacy;
use crate::media::{self, MediaAction};
use crate::server;
use crate::util::{describe_user_agent, now_ms};
use crate::{APP_NAME, VERSION};

const EVENT_CHANNEL_CAPACITY: usize = 512;

fn rlock<T>(lock: &RwLock<T>) -> RwLockReadGuard<'_, T> {
    lock.read().unwrap_or_else(|e| e.into_inner())
}

fn wlock<T>(lock: &RwLock<T>) -> RwLockWriteGuard<'_, T> {
    lock.write().unwrap_or_else(|e| e.into_inner())
}

fn mlock<T>(lock: &Mutex<T>) -> MutexGuard<'_, T> {
    lock.lock().unwrap_or_else(|e| e.into_inner())
}

#[derive(Clone, Debug)]
pub struct Urls {
    pub port: u16,
    pub local_url: String,
    pub lan_urls: Vec<String>,
    pub primary_url: String,
}

fn format_ip_url(ip: IpAddr, port: u16) -> String {
    match ip {
        IpAddr::V4(v4) => format!("http://{v4}:{port}"),
        IpAddr::V6(v6) => format!("http://[{v6}]:{port}"),
    }
}

fn is_usable_ip(ip: &IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            !v4.is_loopback() && !v4.is_unspecified() && !v4.is_link_local() && !v4.is_multicast()
        }
        IpAddr::V6(v6) => {
            !v6.is_loopback()
                && !v6.is_unspecified()
                && !v6.is_multicast()
                && !v6.is_unicast_link_local()
        }
    }
}

/// Rank interfaces so the link shown in the QR code is the one most likely to
/// reach a phone: private IPv4 on physical Wi-Fi / Ethernet wins; VPNs, VM
/// bridges and link-local or tunnel adapters are pushed to the end.
fn interface_score(name: &str, ip: &IpAddr) -> i32 {
    let lower = name.to_ascii_lowercase();
    let mut score = match ip {
        IpAddr::V4(v4) => {
            if v4.is_private() {
                180
            } else if v4.octets()[0] == 100 && (64..=127).contains(&v4.octets()[1]) {
                // Carrier-grade NAT range (Tailscale and some VPNs).
                20
            } else {
                40
            }
        }
        IpAddr::V6(_) => 10,
    };

    const VIRTUAL_HINTS: &[&str] = &[
        "vmware",
        "vmnet",
        "virtualbox",
        "vbox",
        "hyper-v",
        "vethernet",
        "docker",
        "wsl",
        "loopback",
        "vpn",
        "radmin",
        "zerotier",
        "tailscale",
        "wireguard",
        "hamachi",
        "tun",
        "tap",
        "bluetooth",
        "teredo",
        "isatap",
        "steam",
        "wintun",
        "npcap",
        "pseudo",
        "meta",
        "virtual",
    ];
    if VIRTUAL_HINTS.iter().any(|hint| lower.contains(hint)) {
        score -= 140;
    }

    const PHYSICAL_HINTS: &[&str] = &[
        "wi-fi", "wifi", "wireless", "wlan", "ethernet", "eth", "lan", "en0", "en1",
    ];
    if PHYSICAL_HINTS.iter().any(|hint| lower.contains(hint)) {
        score += 30;
    }

    score
}

fn compute_urls(port: u16) -> Urls {
    let local_url = format!("http://localhost:{port}");

    let mut candidates: Vec<(i32, String, IpAddr)> = Vec::new();
    if let Ok(interfaces) = local_ip_address::list_afinet_netifas() {
        for (name, ip) in interfaces {
            if !is_usable_ip(&ip) {
                continue;
            }
            candidates.push((interface_score(&name, &ip), format_ip_url(ip, port), ip));
        }
    }
    // The OS-preferred egress address is a useful fallback on unusual setups.
    if let Ok(ip) = local_ip_address::local_ip() {
        if is_usable_ip(&ip) {
            let url = format_ip_url(ip, port);
            if !candidates.iter().any(|(_, existing, _)| existing == &url) {
                candidates.push((interface_score("", &ip), url, ip));
            }
        }
    }

    // Higher score first, then IPv4 before IPv6, then stable address order.
    candidates.sort_by(|a, b| {
        b.0.cmp(&a.0)
            .then_with(|| matches!(b.2, IpAddr::V4(_)).cmp(&matches!(a.2, IpAddr::V4(_))))
            .then_with(|| a.1.cmp(&b.1))
    });

    let mut lan_urls = Vec::new();
    for (_, url, _) in candidates {
        if !lan_urls.contains(&url) {
            lan_urls.push(url);
        }
    }

    let primary_url = lan_urls
        .first()
        .cloned()
        .unwrap_or_else(|| local_url.clone());
    Urls {
        port,
        local_url,
        lan_urls,
        primary_url,
    }
}

/// Shared state used by HTTP handlers and capture threads.
pub struct EngineInner {
    settings: RwLock<Settings>,
    stream: RwLock<Option<StreamInfo>>,
    tx: broadcast::Sender<RelayEvent>,
    listeners: RwLock<HashMap<u64, ListenerInfo>>,
    listener_count: AtomicUsize,
    next_listener_id: AtomicU64,
    next_stream_id: AtomicU64,
    frames: AtomicU64,
    bytes: AtomicU64,
    level_rms_bits: AtomicU32,
    level_peak_bits: AtomicU32,
    last_error: RwLock<Option<String>>,
    urls: RwLock<Urls>,
    mdns_active: AtomicBool,
    legacy_active: AtomicBool,
    legacy_client: RwLock<Option<LegacyClientInfo>>,
    legacy_listener_id: AtomicU64,
}

impl EngineInner {
    pub fn public_info(&self) -> PublicInfo {
        let settings = rlock(&self.settings).clone();
        let stream = rlock(&self.stream).clone();
        let urls = rlock(&self.urls).clone();
        PublicInfo {
            app: APP_NAME,
            version: VERSION,
            name: format!("{APP_NAME} on {}", discovery::local_hostname()),
            active: stream.is_some(),
            stream,
            listeners: self.listener_count.load(Ordering::Relaxed),
            port: urls.port,
            local_url: urls.local_url,
            lan_urls: urls.lan_urls,
            mdns: settings.mdns && self.mdns_active.load(Ordering::Relaxed),
            legacy_udp: self.legacy_active.load(Ordering::Relaxed),
        }
    }

    pub fn urls(&self) -> Urls {
        rlock(&self.urls).clone()
    }

    pub fn subscribe(&self) -> broadcast::Receiver<RelayEvent> {
        self.tx.subscribe()
    }

    /// Register a WebSocket listener and return its id.
    pub fn register_listener(&self, addr: String, user_agent: &str, format: &str) -> u64 {
        self.register_listener_info(addr, describe_user_agent(user_agent), format)
    }

    fn register_listener_info(&self, addr: String, device: String, format: &str) -> u64 {
        let id = self.next_listener_id.fetch_add(1, Ordering::Relaxed) + 1;
        let info = ListenerInfo {
            id,
            addr,
            device,
            format: format.to_string(),
            connected_at_ms: now_ms(),
        };
        wlock(&self.listeners).insert(id, info);
        self.listener_count
            .store(rlock(&self.listeners).len(), Ordering::Relaxed);
        id
    }

    pub fn unregister_listener(&self, id: u64) {
        wlock(&self.listeners).remove(&id);
        self.listener_count
            .store(rlock(&self.listeners).len(), Ordering::Relaxed);
    }

    /// Remember a legacy PCstream phone registering on UDP 4052. Only one is
    /// tracked at a time (the newest announcement wins), matching the
    /// original sender.
    pub fn register_legacy_client(&self, addr: String) {
        self.unregister_legacy_client();
        let id = self.register_listener_info(addr.clone(), "PCstream Android app".into(), "udp");
        self.legacy_listener_id.store(id, Ordering::SeqCst);
        *wlock(&self.legacy_client) = Some(LegacyClientInfo {
            addr,
            connected_at_ms: now_ms(),
        });
    }

    pub fn unregister_legacy_client(&self) {
        let id = self.legacy_listener_id.swap(0, Ordering::SeqCst);
        if id != 0 {
            self.unregister_listener(id);
        }
        *wlock(&self.legacy_client) = None;
    }

    /// Translate a remote Next/Previous/Play-Pause request into host media
    /// keys. Used by the WebSocket API and the legacy UDP command port.
    pub fn trigger_media(&self, action: MediaAction) {
        let delivered = media::trigger(action);
        tracing::info!(action = action.label(), delivered, "remote media control");
    }

    fn set_error(&self, error: Option<String>) {
        *wlock(&self.last_error) = error;
    }

    /// Called from the capture thread when a device fails mid-stream.
    fn handle_runtime_failure(&self, stream_id: u64, reason: String) {
        let failed = {
            let mut stream = wlock(&self.stream);
            if stream.as_ref().map(|s| s.id) == Some(stream_id) {
                *stream = None;
                true
            } else {
                false
            }
        };
        if failed {
            self.set_error(Some(reason.clone()));
            let _ = self.tx.send(RelayEvent::StreamStopped { reason });
        }
    }
}

struct CaptureHandle {
    stream_id: u64,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

struct ServerHandle {
    cancel: CancellationToken,
    task: TokioJoinHandle<()>,
}

struct LegacyHandle {
    cancel: CancellationToken,
    task: TokioJoinHandle<()>,
}

/// The public engine handle.
pub struct Engine {
    inner: Arc<EngineInner>,
    runtime: Runtime,
    capture: Mutex<Option<CaptureHandle>>,
    server: Mutex<Option<ServerHandle>>,
    legacy: Mutex<Option<LegacyHandle>>,
    mdns: Mutex<Option<Advert>>,
}

impl Engine {
    /// Create the engine, bind the HTTP server and start mDNS (when enabled).
    pub fn new(settings: Settings, enable_mdns: bool) -> Result<Arc<Self>> {
        let mut settings = settings.sanitized();
        if !enable_mdns {
            settings.mdns = false;
        }
        let port = settings.port;
        let urls = compute_urls(port);
        let (tx, _rx) = broadcast::channel(EVENT_CHANNEL_CAPACITY);

        let inner = Arc::new(EngineInner {
            settings: RwLock::new(settings.clone()),
            stream: RwLock::new(None),
            tx,
            listeners: RwLock::new(HashMap::new()),
            listener_count: AtomicUsize::new(0),
            next_listener_id: AtomicU64::new(0),
            next_stream_id: AtomicU64::new(0),
            frames: AtomicU64::new(0),
            bytes: AtomicU64::new(0),
            level_rms_bits: AtomicU32::new(0),
            level_peak_bits: AtomicU32::new(0),
            last_error: RwLock::new(None),
            urls: RwLock::new(urls),
            mdns_active: AtomicBool::new(false),
            legacy_active: AtomicBool::new(false),
            legacy_client: RwLock::new(None),
            legacy_listener_id: AtomicU64::new(0),
        });

        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .thread_name("audio-auxilary-net")
            .build()
            .context("could not start the network runtime")?;

        let listener = runtime
            .block_on(async { TcpListener::bind(("0.0.0.0", port)).await })
            .map_err(|e| {
                anyhow!(
                    "Could not listen on port {port}: {e}. Close the app using that port or choose another with --port."
                )
            })?;

        let cancel = CancellationToken::new();
        let task = spawn_server_task(&runtime, listener, Arc::clone(&inner), cancel.clone());

        let engine = Arc::new(Self {
            inner,
            runtime,
            capture: Mutex::new(None),
            server: Mutex::new(Some(ServerHandle { cancel, task })),
            legacy: Mutex::new(None),
            mdns: Mutex::new(None),
        });

        if settings.mdns {
            engine.refresh_mdns(port, true);
        }
        if settings.legacy_udp {
            if let Err(e) = engine.start_legacy_bridge() {
                tracing::warn!("legacy PCstream UDP bridge unavailable: {e}");
            }
        }

        Ok(engine)
    }

    pub fn settings(&self) -> Settings {
        rlock(&self.inner.settings).clone()
    }

    pub fn snapshot(&self) -> Snapshot {
        let settings = self.settings();
        let stream = rlock(&self.inner.stream).clone();
        let urls = self.inner.urls();
        let listeners = wlock(&self.inner.listeners)
            .values()
            .cloned()
            .collect::<Vec<_>>();
        let mut listeners = listeners;
        listeners.sort_by_key(|l| l.id);

        let level_rms = f32::from_bits(self.inner.level_rms_bits.load(Ordering::Relaxed));
        let level_peak = f32::from_bits(self.inner.level_peak_bits.load(Ordering::Relaxed));
        let frames = self.inner.frames.load(Ordering::Relaxed);
        let bytes = self.inner.bytes.load(Ordering::Relaxed);
        let measured_kbps = match &stream {
            Some(info) => {
                let elapsed_ms = now_ms().saturating_sub(info.started_at_ms).max(1);
                (bytes as f64 * 8.0 / (elapsed_ms as f64 / 1000.0) / 1000.0) as f32
            }
            None => 0.0,
        };

        Snapshot {
            active: stream.is_some(),
            stream,
            level_rms,
            level_peak,
            frames,
            bytes,
            measured_kbps,
            listeners,
            port: urls.port,
            primary_url: urls.primary_url.clone(),
            local_url: urls.local_url,
            lan_urls: urls.lan_urls,
            mdns_active: self.inner.mdns_active.load(Ordering::Relaxed),
            legacy_udp_active: self.inner.legacy_active.load(Ordering::Relaxed),
            legacy_client: rlock(&self.inner.legacy_client).clone(),
            last_error: rlock(&self.inner.last_error).clone(),
            settings,
        }
    }

    pub fn public_info(&self) -> PublicInfo {
        self.inner.public_info()
    }

    /// List active devices for a source kind.
    pub fn devices(&self, kind: SourceKind) -> Result<Vec<DeviceInfo>, String> {
        audio::list_devices(kind)
    }

    /// Start (or restart) broadcasting. Returns the published stream metadata.
    pub fn start_stream(self: &Arc<Self>) -> Result<StreamInfo, String> {
        // Stop any existing capture before starting a fresh one.
        self.stop_capture(true);
        self.inner.set_error(None);

        let settings = self.settings();
        let stream_id = self.inner.next_stream_id.fetch_add(1, Ordering::SeqCst) + 1;
        self.inner.frames.store(0, Ordering::Relaxed);
        self.inner.bytes.store(0, Ordering::Relaxed);
        self.inner.level_rms_bits.store(0, Ordering::Relaxed);
        self.inner.level_peak_bits.store(0, Ordering::Relaxed);

        let stop = Arc::new(AtomicBool::new(false));
        let (ready_tx, ready_rx) = mpsc::sync_channel::<Result<StreamInfo, String>>(1);
        let (go_tx, go_rx) = mpsc::sync_channel::<()>(1);

        let thread_inner = Arc::clone(&self.inner);
        let stop_thread = Arc::clone(&stop);
        let thread_settings = settings.clone();

        let handle = thread::Builder::new()
            .name("audio-capture".into())
            .spawn(move || {
                let frame_inner = Arc::clone(&thread_inner);
                let mut on_frame = |rms: f32, peak: f32, opus: &[u8], pcm: &[u8]| {
                    frame_inner
                        .level_rms_bits
                        .store(rms.to_bits(), Ordering::Relaxed);
                    frame_inner
                        .level_peak_bits
                        .store(peak.to_bits(), Ordering::Relaxed);
                    let seq = frame_inner.frames.fetch_add(1, Ordering::Relaxed) + 1;
                    frame_inner
                        .bytes
                        .fetch_add(opus.len() as u64, Ordering::Relaxed);
                    let _ = frame_inner.tx.send(RelayEvent::Frame {
                        seq,
                        opus: Bytes::copy_from_slice(opus),
                        pcm: Bytes::copy_from_slice(pcm),
                    });
                };

                let request = CaptureRequest {
                    stream_id,
                    source: thread_settings.source,
                    device_id: thread_settings.device_id.clone(),
                    bitrate_kbps: thread_settings.bitrate_kbps,
                };
                let result =
                    audio::run_capture(&request, &stop_thread, &ready_tx, &go_rx, &mut on_frame);
                if let Err(reason) = result {
                    thread_inner.handle_runtime_failure(stream_id, reason);
                }
            })
            .map_err(|e| format!("could not start the capture thread: {e}"))?;

        match ready_rx.recv_timeout(Duration::from_secs(6)) {
            Ok(Ok(info)) => {
                *wlock(&self.inner.stream) = Some(info.clone());
                *mlock(&self.capture) = Some(CaptureHandle {
                    stream_id,
                    stop,
                    thread: Some(handle),
                });
                let _ = self.inner.tx.send(RelayEvent::StreamStarted(info.clone()));
                let _ = go_tx.send(());
                Ok(info)
            }
            Ok(Err(err)) => {
                let _ = handle.join();
                self.inner.set_error(Some(err.clone()));
                Err(err)
            }
            Err(RecvTimeoutError::Timeout) | Err(RecvTimeoutError::Disconnected) => {
                stop.store(true, Ordering::Relaxed);
                let _ = go_tx.send(());
                let _ = handle.join();
                let msg =
                    "Timed out while starting audio capture. Try a different device.".to_string();
                self.inner.set_error(Some(msg.clone()));
                Err(msg)
            }
        }
    }

    /// Stop broadcasting, if active.
    pub fn stop_stream(&self) {
        self.stop_capture(true);
    }

    fn stop_capture(&self, announce: bool) {
        let handle = mlock(&self.capture).take();
        if let Some(mut handle) = handle {
            handle.stop.store(true, Ordering::Relaxed);
            if let Some(thread) = handle.thread.take() {
                let _ = thread.join();
            }
            let was_active = {
                let mut stream = wlock(&self.inner.stream);
                if stream.as_ref().map(|s| s.id) == Some(handle.stream_id) {
                    *stream = None;
                    true
                } else {
                    false
                }
            };
            if was_active && announce {
                self.inner.set_error(None);
                let _ = self.inner.tx.send(RelayEvent::StreamStopped {
                    reason: "Stopped".into(),
                });
            }
        }
        // Reset the visible meter when nothing is playing.
        if rlock(&self.inner.stream).is_none() {
            self.inner.level_rms_bits.store(0, Ordering::Relaxed);
            self.inner.level_peak_bits.store(0, Ordering::Relaxed);
        }
    }

    /// Apply new settings, rebinding the server / restarting capture as needed.
    pub fn apply_settings(self: &Arc<Self>, new_settings: Settings) -> Result<(), String> {
        let new_settings = new_settings.sanitized();
        let old = self.settings();
        let port_changed = old.port != new_settings.port;
        let enabling_legacy = new_settings.legacy_udp && !old.legacy_udp;
        let disabling_legacy = !new_settings.legacy_udp && old.legacy_udp;

        // Bind the legacy UDP ports first so a failure leaves everything else
        // untouched and can be reported cleanly to the caller.
        if enabling_legacy {
            if let Err(e) = self.start_legacy_bridge() {
                return Err(format!("Could not enable the PCstream UDP bridge: {e}"));
            }
        }

        if port_changed {
            if let Err(e) = self.rebind_server(new_settings.port) {
                if enabling_legacy {
                    self.stop_legacy_bridge();
                }
                return Err(e);
            }
        }

        *wlock(&self.inner.settings) = new_settings.clone();

        let mdns_desired = new_settings.mdns;
        if port_changed || old.mdns != mdns_desired {
            self.refresh_mdns(new_settings.port, mdns_desired);
        }

        if disabling_legacy {
            self.stop_legacy_bridge();
        }

        if let Err(e) = config::save_settings(&new_settings) {
            tracing::warn!("could not save settings: {e}");
        }

        let capture_changed = old.source != new_settings.source
            || old.device_id != new_settings.device_id
            || old.bitrate_kbps != new_settings.bitrate_kbps;
        if capture_changed && self.snapshot().active {
            self.start_stream()?;
        }
        Ok(())
    }

    /// Convenience helper used by the UI device picker.
    pub fn select_device(self: &Arc<Self>, device_id: Option<String>) -> Result<(), String> {
        let mut settings = self.settings();
        settings.device_id = device_id;
        self.apply_settings(settings)
    }

    fn rebind_server(&self, new_port: u16) -> Result<(), String> {
        let listener = self
            .runtime
            .block_on(async { TcpListener::bind(("0.0.0.0", new_port)).await })
            .map_err(|e| format!("Port {new_port} is not available: {e}"))?;

        let new_urls = compute_urls(new_port);
        let cancel = CancellationToken::new();
        let task = spawn_server_task(
            &self.runtime,
            listener,
            Arc::clone(&self.inner),
            cancel.clone(),
        );

        let new_handle = ServerHandle { cancel, task };
        *wlock(&self.inner.urls) = new_urls;

        if let Some(old) = mlock(&self.server).replace(new_handle) {
            old.cancel.cancel();
            old.task.abort();
        }

        let mdns_desired = self.settings().mdns;
        self.refresh_mdns(new_port, mdns_desired);
        Ok(())
    }

    fn refresh_mdns(&self, port: u16, desired: bool) {
        let mut guard = mlock(&self.mdns);
        *guard = None;
        self.inner.mdns_active.store(false, Ordering::Relaxed);
        if desired {
            match discovery::start_advert(port) {
                Ok(advert) => {
                    tracing::info!("mDNS advertised: {}", advert.fullname());
                    *guard = Some(advert);
                    self.inner.mdns_active.store(true, Ordering::Relaxed);
                }
                Err(e) => tracing::warn!("mDNS advertisement unavailable: {e}"),
            }
        }
    }

    /// Bind UDP 4052/4053 and start mirroring PCM frames to legacy PCstream
    /// clients on UDP 4051.
    fn start_legacy_bridge(self: &Arc<Self>) -> Result<(), String> {
        self.stop_legacy_bridge();
        let sockets = self.runtime.block_on(legacy::bind())?;
        let cancel = CancellationToken::new();
        let task = self.runtime.spawn(legacy::run(
            Arc::clone(&self.inner),
            sockets,
            cancel.clone(),
        ));
        self.inner.legacy_active.store(true, Ordering::Relaxed);
        *mlock(&self.legacy) = Some(LegacyHandle { cancel, task });
        tracing::info!(
            "legacy PCstream UDP bridge active: announce UDP {}, commands UDP {}, audio out UDP {}",
            legacy::REGISTER_PORT,
            legacy::COMMAND_PORT,
            legacy::AUDIO_PORT
        );
        Ok(())
    }

    fn stop_legacy_bridge(&self) {
        if let Some(handle) = mlock(&self.legacy).take() {
            handle.cancel.cancel();
            handle.task.abort();
        }
        self.inner.unregister_legacy_client();
        self.inner.legacy_active.store(false, Ordering::Relaxed);
    }

    /// Block the current (non-async) thread until Ctrl+C.
    pub fn block_until_ctrl_c(&self) {
        self.runtime.block_on(async {
            let _ = tokio::signal::ctrl_c().await;
        });
    }

    /// Stop streaming, close the server and remove the mDNS record.
    pub fn shutdown(&self) {
        self.stop_capture(true);
        self.stop_legacy_bridge();
        if let Some(handle) = mlock(&self.server).take() {
            handle.cancel.cancel();
            handle.task.abort();
        }
        *mlock(&self.mdns) = None;
        self.inner.mdns_active.store(false, Ordering::Relaxed);
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        self.stop_capture(false);
        self.stop_legacy_bridge();
        if let Some(handle) = mlock(&self.server).take() {
            handle.cancel.cancel();
            handle.task.abort();
        }
        *mlock(&self.mdns) = None;
    }
}

fn spawn_server_task(
    runtime: &Runtime,
    listener: TcpListener,
    inner: Arc<EngineInner>,
    cancel: CancellationToken,
) -> TokioJoinHandle<()> {
    runtime.spawn(async move {
        let app =
            server::router(inner).into_make_service_with_connect_info::<std::net::SocketAddr>();
        let shutdown = cancel.cancelled_owned();
        if let Err(e) = axum::serve(listener, app)
            .with_graceful_shutdown(shutdown)
            .await
        {
            tracing::error!("HTTP server stopped: {e}");
        }
    })
}
