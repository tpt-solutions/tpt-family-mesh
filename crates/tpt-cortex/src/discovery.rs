// SPDX-License-Identifier: MIT OR Apache-2.0
//! LAN discovery over mDNS (decision D5). The PWA finds tpt-cortex as
//! `_tpt-cortex._tcp.local.` and connects to `/mesh` on the advertised port.

use mdns_sd::{ServiceDaemon, ServiceInfo};

pub const SERVICE_TYPE: &str = "_tpt-cortex._tcp.local.";
pub const INSTANCE: &str = "tpt-cortex";

/// Announce this service on the LAN. Keep the returned daemon alive for as
/// long as the service runs.
pub fn announce(port: u16) -> Result<ServiceDaemon, mdns_sd::Error> {
    let daemon = ServiceDaemon::new()?;
    let host = format!("{}.local.", hostname());
    let props = [("path", "/mesh"), ("version", env!("CARGO_PKG_VERSION"))];
    let info =
        ServiceInfo::new(SERVICE_TYPE, INSTANCE, &host, (), port, &props[..])?.enable_addr_auto();
    daemon.register(info)?;
    Ok(daemon)
}

fn hostname() -> String {
    std::env::var("COMPUTERNAME")
        .or_else(|_| std::env::var("HOSTNAME"))
        .ok()
        .map(|h| h.trim().to_ascii_lowercase())
        .filter(|h| !h.is_empty() && h.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-'))
        .unwrap_or_else(|| "tpt-cortex".into())
}
