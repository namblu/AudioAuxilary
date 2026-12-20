//! mDNS/DNS-SD advertisement and browsing for Audio Auxilary senders.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use mdns_sd::{ResolvedService, ServiceDaemon, ServiceEvent, ServiceInfo};

use crate::{APP_NAME, VERSION};

pub const SERVICE_TYPE: &str = "_audioaux._tcp.local.";

/// Keeps a registered mDNS service alive. Dropping the advert unregisters it.
pub struct Advert {
    daemon: ServiceDaemon,
    fullname: String,
}

impl Advert {
    pub fn fullname(&self) -> &str {
        &self.fullname
    }
}

impl Drop for Advert {
    fn drop(&mut self) {
        let _ = self.daemon.unregister(&self.fullname);
        let _ = self.daemon.shutdown();
    }
}

pub fn local_hostname() -> String {
    hostname::get()
        .ok()
        .and_then(|h| h.into_string().ok())
        .filter(|h| !h.trim().is_empty())
        .unwrap_or_else(|| "PC".into())
}

fn host_label(host: &str) -> String {
    let cleaned: String = host
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect();
    let cleaned = cleaned.trim_matches('-').to_string();
    if cleaned.is_empty() {
        "audio-auxilary".into()
    } else {
        format!("audio-auxilary-{cleaned}")
    }
}

/// Advertise the relay as `_audioaux._tcp.local.` on all active interfaces.
pub fn start_advert(port: u16) -> Result<Advert, String> {
    let daemon = ServiceDaemon::new().map_err(|e| format!("mDNS unavailable: {e}"))?;
    let host = local_hostname();
    let instance = format!("{APP_NAME} on {host}");
    let host_name = format!("{}.local.", host_label(&host));

    let mut props = HashMap::new();
    props.insert("app".to_string(), "audio-auxilary".to_string());
    props.insert("version".to_string(), VERSION.to_string());
    props.insert("path".to_string(), "/".to_string());
    props.insert("codec".to_string(), "opus".to_string());

    let info = ServiceInfo::new(SERVICE_TYPE, &instance, &host_name, "", port, props)
        .map_err(|e| format!("could not build mDNS service: {e}"))?
        .enable_addr_auto();
    let fullname = info.get_fullname().to_string();
    daemon
        .register(info)
        .map_err(|e| format!("could not register mDNS service: {e}"))?;
    Ok(Advert { daemon, fullname })
}

/// A sender discovered through mDNS.
#[derive(Clone, Debug)]
pub struct Discovered {
    pub name: String,
    pub host: String,
    pub port: u16,
    pub addresses: Vec<String>,
    pub version: String,
}

impl Discovered {
    pub fn urls(&self) -> Vec<String> {
        self.addresses
            .iter()
            .map(|addr| format!("http://{addr}:{}", self.port))
            .collect()
    }
}

fn from_resolved(info: &ResolvedService) -> Discovered {
    let name = mdns_sd::instance_name_unescaped(&info.fullname)
        .trim_end_matches(SERVICE_TYPE)
        .trim_end_matches('.')
        .to_string();
    let mut addresses: Vec<String> = info
        .get_addresses_v4()
        .into_iter()
        .map(|ip| ip.to_string())
        .collect();
    addresses.sort();
    let version = info
        .get_property_val_str("version")
        .unwrap_or("unknown")
        .to_string();
    Discovered {
        name,
        host: info.host.clone(),
        port: info.port,
        addresses,
        version,
    }
}

/// Browse for senders for up to `timeout`.
pub fn discover(timeout: Duration) -> Result<Vec<Discovered>, String> {
    let daemon = ServiceDaemon::new().map_err(|e| format!("mDNS unavailable: {e}"))?;
    let receiver = daemon
        .browse(SERVICE_TYPE)
        .map_err(|e| format!("could not start mDNS browse: {e}"))?;

    let deadline = Instant::now() + timeout;
    let mut found: HashMap<String, Discovered> = HashMap::new();
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            break;
        }
        match receiver.recv_timeout(remaining) {
            Ok(ServiceEvent::ServiceResolved(info)) => {
                let discovered = from_resolved(&info);
                if !discovered.addresses.is_empty() {
                    found.insert(info.fullname.clone(), discovered);
                }
            }
            Ok(ServiceEvent::ServiceRemoved(_, fullname)) => {
                found.remove(&fullname);
            }
            Ok(_) => {}
            Err(_) => break,
        }
    }
    let _ = daemon.stop_browse(SERVICE_TYPE);
    let _ = daemon.shutdown();

    let mut list: Vec<Discovered> = found.into_values().collect();
    list.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(list)
}
