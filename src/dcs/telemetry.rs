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

use std::collections::HashMap;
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
    /// Speed brake position, 0.0 = retracted, 1.0 = fully out.
    pub speedbrake: f64,
    /// Gun rounds left. `None` when the aircraft doesn't report ordnance.
    pub gun_rounds: Option<f64>,
    /// Missiles and bombs left across all stations.
    pub weapons: Option<f64>,
    /// Other stores left (fuel tanks, pods).
    pub stores: Option<f64>,
    pub chaff: Option<f64>,
    pub flare: Option<f64>,
    /// Radar warning receiver contacts. `None` when the aircraft doesn't report it.
    pub rwr: Option<Rwr>,
    /// F-16 warning lamps (telelight and caution panels) by name, each ~1.0 when lit
    /// and 0.0 when off. `None` when the exporter sent no panel data (not an F-16, or
    /// the cockpit panel was unavailable).
    pub lamps: Option<HashMap<String, f64>>,
    /// Nearby aircraft, nearest first (empty when none, or the exporter doesn't send them).
    pub contacts: Vec<Contact>,
}

/// Which side a contact is on, relative to us.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Side {
    Friend,
    Hostile,
    #[default]
    Neutral,
}

/// Another aircraft near us, as seen by the sim (ground truth, not a sensor).
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Contact {
    /// Stable id for tracking the same aircraft between packets.
    pub id: String,
    /// DCS type name, e.g. "F-16C_50".
    #[serde(rename = "type")]
    pub kind: String,
    pub side: Side,
    pub lat: f64,
    pub lon: f64,
    /// Altitude above sea level, metres.
    pub alt_m: f64,
    /// Height above the terrain under it, metres. `None` if the exporter couldn't tell.
    pub agl_m: Option<f64>,
    /// Ground speed in m/s, or negative while unknown (just appeared).
    pub gs: f64,
}

/// Radar warning receiver summary: how many emitters are in each state.
#[derive(Debug, Clone, Copy, Default, Deserialize)]
#[serde(default)]
pub struct Rwr {
    /// Radars that are only scanning us.
    pub scan: f64,
    /// Radars tracking or locked on us.
    pub lock: f64,
    /// Radars guiding a missile at us.
    pub missile: f64,
}

impl Telemetry {
    /// Value of a lamp, or 0.0 if it is off or was not reported.
    pub fn lamp(&self, name: &str) -> f64 {
        self.lamps.as_ref().and_then(|l| l.get(name)).copied().unwrap_or(0.0)
    }

    /// One-line description of the warning lamps, for the console: which lamps read
    /// non-zero (with their raw value), or why there is nothing to show.
    pub fn lamp_status(&self) -> String {
        let Some(lamps) = &self.lamps else {
            return format!(
                "no lamp data from DCS (aircraft: {})",
                self.aircraft.as_deref().unwrap_or("unknown")
            );
        };
        let mut on: Vec<_> = lamps.iter().filter(|(_, v)| **v > 0.01).collect();
        on.sort_by(|a, b| a.0.cmp(b.0));
        if on.is_empty() {
            "all lamps off".to_owned()
        } else {
            on.iter().map(|(name, v)| format!("{name}={v:.2}")).collect::<Vec<_>>().join(" ")
        }
    }
}

impl Telemetry {
    /// One-line description of ordnance, countermeasures and the RWR, for the console.
    pub fn armament_status(&self) -> String {
        fn show(v: Option<f64>) -> String {
            v.map_or_else(|| "?".to_owned(), |v| format!("{v:.0}"))
        }
        let rwr = self
            .rwr
            .map_or_else(|| "?".to_owned(), |r| format!("{:.0}/{:.0}/{:.0}", r.scan, r.lock, r.missile));
        format!(
            "rounds={} weapons={} stores={} chaff={} flare={} rwr(scan/lock/missile)={}",
            show(self.gun_rounds),
            show(self.weapons),
            show(self.stores),
            show(self.chaff),
            show(self.flare),
            rwr
        )
    }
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
    fn parses_ordnance_countermeasures_and_rwr() {
        let t: Telemetry = serde_json::from_str(
            r#"{"gun_rounds":510,"weapons":4,"stores":1,"chaff":60,"flare":30,"speedbrake":0.5,
                "rwr":{"scan":2,"lock":1,"missile":0}}"#,
        )
        .unwrap();
        assert_eq!(t.gun_rounds, Some(510.0));
        assert_eq!(t.weapons, Some(4.0));
        assert_eq!(t.speedbrake, 0.5);
        assert_eq!(t.rwr.unwrap().lock, 1.0);
        assert_eq!(
            t.armament_status(),
            "rounds=510 weapons=4 stores=1 chaff=60 flare=30 rwr(scan/lock/missile)=2/1/0"
        );

        let none: Telemetry = serde_json::from_str(r#"{"mach":0.5}"#).unwrap();
        assert!(none.gun_rounds.is_none() && none.rwr.is_none());
        assert_eq!(
            none.armament_status(),
            "rounds=? weapons=? stores=? chaff=? flare=? rwr(scan/lock/missile)=?"
        );
    }

    #[test]
    fn parses_lamps_and_reports_status() {
        let t: Telemetry = serde_json::from_str(
            r#"{"lamps":{"eng_fire":1,"canopy":0,"stores_config":0.5,"extra":1}}"#,
        )
        .unwrap();
        assert_eq!(t.lamp("eng_fire"), 1.0);
        assert_eq!(t.lamp("canopy"), 0.0);
        assert_eq!(t.lamp("flcs"), 0.0); // missing lamp is off
        assert_eq!(t.lamp_status(), "eng_fire=1.00 extra=1.00 stores_config=0.50");

        let none: Telemetry = serde_json::from_str(r#"{"mach":0.5,"aircraft":"Su-25T"}"#).unwrap();
        assert!(none.lamps.is_none());
        assert_eq!(none.lamp("eng_fire"), 0.0);
        assert_eq!(none.lamp_status(), "no lamp data from DCS (aircraft: Su-25T)");

        let off: Telemetry = serde_json::from_str(r#"{"lamps":{"engine":0}}"#).unwrap();
        assert_eq!(off.lamp_status(), "all lamps off");
    }
}
