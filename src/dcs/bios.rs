//! DCS-BIOS command sender. Text commands (`CONTROL VALUE\n`) go over UDP to the
//! port set in `Saved Games\DCS\Scripts\DCS-BIOS\BIOSConfig.lua` (7780 here, because
//! 7778 is taken by copilot_export.lua).

use crate::dcs::aircraft::AircraftType;
use std::{io, net::UdpSocket, thread, time::Duration};

pub const BIOS_ADDR: &str = "127.0.0.1:7780";
const PRESS_MS: u64 = 100;

pub struct Bios {
    sock: UdpSocket,
    aircraft_type: AircraftType,
}

impl Bios {
    pub fn connect(aircraft_type: AircraftType) -> io::Result<Self> {
        let sock = UdpSocket::bind("127.0.0.1:0")?;
        sock.connect(BIOS_ADDR)?;
        Ok(Self { sock, aircraft_type })
    }

    pub fn aircraft_type(&self) -> AircraftType {
        self.aircraft_type
    }

    /// Update once telemetry reveals which aircraft we are flying.
    pub fn set_aircraft_type(&mut self, aircraft_type: AircraftType) {
        self.aircraft_type = aircraft_type;
    }

    /// Set a control to a value (switch position, or 1/0 for a button edge).
    pub fn send(&self, control: &str, value: &str) -> io::Result<()> {
        self.sock.send(format!("{control} {value}\n").as_bytes())?;
        Ok(())
    }

    /// Press and release a momentary button. Blocks ~200 ms.
    pub fn press(&self, control: &str) -> io::Result<()> {
        self.send(control, "1")?;
        thread::sleep(Duration::from_millis(PRESS_MS));
        self.send(control, "0")?;
        thread::sleep(Duration::from_millis(PRESS_MS));
        Ok(())
    }
}

/// F-16C master arm switch positions (MASTER_ARM_SW).
pub const MASTER_ARM_ARMED: &str = "0";
pub const MASTER_ARM_OFF: &str = "1";
pub const MASTER_ARM_SIMULATE: &str = "2";

/// F-16C CMDS mode knob positions (CMDS_MODE_KNB): OFF, STBY, MAN, SEMI, AUTO, BYP.
pub const CMDS_MODE_OFF: &str = "0";

impl Bios {
    /// Master arm to OFF.
    pub fn master_arm_off(&self) -> io::Result<()> {
        self.send("MASTER_ARM_SW", MASTER_ARM_OFF)
    }

    /// CMDS (chaff/flare) mode knob to OFF.
    pub fn countermeasures_off(&self) -> io::Result<()> {
        self.send("CMDS_MODE_KNB", CMDS_MODE_OFF)
    }
}

impl Bios {
    /// Push the MASTER CAUTION button to reset the light. Blocks ~200 ms.
    pub fn clear_master_caution(&self) -> io::Result<()> {
        self.press("MASTER_CAUTION")
    }
}

impl Bios {
    /// C-130J master caution reset, pilot (left) seat panel. Blocks ~200 ms.
    pub fn clear_master_caution_c130_pilot(&self) -> io::Result<()> {
        self.press("PLT_REF_MODE_MASTER_CAUTION")
    }

    /// C-130J master caution reset, copilot (right) seat panel. Blocks ~200 ms.
    pub fn clear_master_caution_c130_copilot(&self) -> io::Result<()> {
        self.press("CPLT_REF_MODE_MASTER_CAUTION")
    }
}

impl Bios {
    /// C-130J defensive systems master switch to STBY (0) = countermeasures off.
    pub fn countermeasures_off_c130(&self) -> io::Result<()> {
        self.send("DSP_DEFENSIVE_MASTER_SWITCH", "0")
    }
}
