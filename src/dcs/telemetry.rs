//! Live DCS telemetry.
//!
//! `supporting_files/backseater_export.lua` sends JSON datagrams over UDP to
//! 127.0.0.1:7779. [`TelemetryWatcher`] runs a background thread that receives
//! them and keeps a shared [`Telemetry`] snapshot up to date.
//!
//! ```ignore
//! let watcher = TelemetryWatcher::start(DEFAULT_ADDR)?;
//! let handle = watcher.handle();          // cheap to clone, Send + Sync
//! let snap = handle.get();                // copy of the latest data
//! if handle.is_fresh(Duration::from_secs(2)) { /* DCS is running */ }
//! ```

use std::io;
use std::net::UdpSocket;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, RwLock};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use serde::Deserialize;

pub const DEFAULT_ADDR: &str = "127.0.0.1:7779";

/// Latest known DCS state. Missing fields keep their default (0 / None).
/// Units: metres, m/s, degrees as exported by the Lua script.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Telemetry {
    /// Mission model time in seconds.
    pub t: f64,
    pub aircraft: Option<String>,
    pub lat: f64,
    pub lon: f64,
    pub alt_msl_m: f64,
    pub alt_agl_m: f64,
    pub ias_ms: f64,
    pub tas_ms: f64,
    pub mach: f64,
    pub aoa_deg: f64,
    pub vvi_ms: f64,
    pub pitch_deg: f64,
    pub bank_deg: f64,
    pub heading_deg: f64,
    pub g: f64,
    pub fuel_internal: f64,
    pub rpm_left: f64,
    pub fuel_flow: f64,
    /// 0.0 = gear up, 1.0 = down.
    pub gear: f64,
    /// Ground speed (m/s), independent of wind.
    pub gs_ms: f64,
    /// Speed along the nose (m/s): positive forward, negative backward (pushback).
    pub fwd_ms: f64,
    /// F-16 telelight panel lamps. All off when the aircraft has no such panel.
    pub telelights: TeleLights,
}

/// F-16C telelight (eyebrow warning) panel. Each value is ~1.0 when the lamp is lit
/// and 0.0 when off, straight from the cockpit argument.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct TeleLights {
    pub eng_fire: f64,
    pub engine: f64,
    pub hyd_oil_press: f64,
    pub flcs: f64,
    pub dbu_on: f64,
    pub to_ldg_config: f64,
    pub canopy: f64,
    pub oxy_low: f64,
}

#[derive(Default)]
struct Inner {
    data: Telemetry,
    last_update: Option<Instant>,
}

/// Cloneable, thread-safe read handle to the latest telemetry.
#[derive(Clone, Default)]
pub struct TelemetryHandle {
    inner: Arc<RwLock<Inner>>,
}

impl TelemetryHandle {
    /// Copy of the most recent telemetry (default values if none received yet).
    pub fn get(&self) -> Telemetry {
        self.inner.read().unwrap_or_else(|e| e.into_inner()).data.clone()
    }

    /// Run a closure on the data without cloning it.
    pub fn with<R>(&self, f: impl FnOnce(&Telemetry) -> R) -> R {
        f(&self.inner.read().unwrap_or_else(|e| e.into_inner()).data)
    }

    /// Time since the last packet, or None if nothing has arrived yet.
    pub fn age(&self) -> Option<Duration> {
        self.inner
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .last_update
            .map(|t| t.elapsed())
    }

    /// True if a packet arrived within `max_age` (i.e. DCS is running and exporting).
    pub fn is_fresh(&self, max_age: Duration) -> bool {
        self.age().is_some_and(|a| a <= max_age)
    }

    fn set(&self, data: Telemetry) {
        let mut g = self.inner.write().unwrap_or_else(|e| e.into_inner());
        g.data = data;
        g.last_update = Some(Instant::now());
    }
}

/// Owns the background listener thread. Dropping it stops the thread.
pub struct TelemetryWatcher {
    handle: TelemetryHandle,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl TelemetryWatcher {
    /// Bind `addr` (e.g. [`DEFAULT_ADDR`]) and start listening.
    pub fn start(addr: &str) -> io::Result<Self> {
        let socket = UdpSocket::bind(addr)?;
        // Short timeout so the thread notices the stop flag.
        socket.set_read_timeout(Some(Duration::from_millis(250)))?;

        let handle = TelemetryHandle::default();
        let stop = Arc::new(AtomicBool::new(false));

        let thread = {
            let handle = handle.clone();
            let stop = stop.clone();
            thread::Builder::new()
                .name("dcs-telemetry".into())
                .spawn(move || {
                    let mut buf = vec![0u8; 16 * 1024];
                    while !stop.load(Ordering::Relaxed) {
                        match socket.recv(&mut buf) {
                            Ok(n) => {
                                if let Ok(t) = serde_json::from_slice::<Telemetry>(&buf[..n]) {
                                    handle.set(t);
                                }
                            }
                            Err(e) if matches!(
                                e.kind(),
                                io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                            ) => {}
                            // Windows reports ICMP "port unreachable" as ConnectionReset.
                            Err(e) if e.kind() == io::ErrorKind::ConnectionReset => {}
                            Err(_) => thread::sleep(Duration::from_millis(100)),
                        }
                    }
                })?
        };

        Ok(Self { handle, stop, thread: Some(thread) })
    }

    pub fn handle(&self) -> TelemetryHandle {
        self.handle.clone()
    }
}

impl Drop for TelemetryWatcher {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn receives_packet() {
        let w = TelemetryWatcher::start("127.0.0.1:0").err();
        assert!(w.is_none());
        // Bind to a known test port instead so we can send to it.
        let w = TelemetryWatcher::start("127.0.0.1:47791").unwrap();
        let h = w.handle();
        assert!(h.age().is_none());
        let s = UdpSocket::bind("127.0.0.1:0").unwrap();
        s.send_to(br#"{"aircraft":"F-16C_50","mach":0.85,"unknown":1}"#, "127.0.0.1:47791").unwrap();
        for _ in 0..40 {
            if h.is_fresh(Duration::from_secs(1)) { break; }
            thread::sleep(Duration::from_millis(50));
        }
        let t = h.get();
        assert_eq!(t.aircraft.as_deref(), Some("F-16C_50"));
        assert_eq!(t.mach, 0.85);
    }

    #[test]
    fn parses_telelights_and_defaults_when_absent() {
        let t: Telemetry =
            serde_json::from_str(r#"{"telelights":{"eng_fire":1,"canopy":0,"extra":1}}"#).unwrap();
        assert_eq!(t.telelights.eng_fire, 1.0);
        assert_eq!(t.telelights.canopy, 0.0);
        assert_eq!(t.telelights.flcs, 0.0); // missing lamp is off

        let none: Telemetry = serde_json::from_str(r#"{"mach":0.5}"#).unwrap();
        assert_eq!(none.telelights.eng_fire, 0.0);
    }
}
