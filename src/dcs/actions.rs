//! Aircraft-specific actions. Each one takes the [`Bios`] sender and the
//! [`AircraftType`] and dispatches to per-type code.

use crate::dcs::aircraft::AircraftType;
use crate::dcs::bios::Bios;

/// Run the landing checklist for the given aircraft.
pub fn ready_to_land(
    bios: Bios,
    aircraft_type: AircraftType,
) -> Result<(), Box<dyn std::error::Error>> {
    match aircraft_type {
        AircraftType::F16 => f16_ready_to_land(&bios),
        AircraftType::C130 => c130_ready_to_land(&bios),
        AircraftType::Unknown => Ok(()),
    }
}

pub fn clear_master_caution(
    bios: Bios,
    aircraft_type: AircraftType,
) -> Result<(), Box<dyn std::error::Error>> {
    match aircraft_type {
        AircraftType::F16 => Ok(bios.clear_master_caution()?),
        AircraftType::C130 => Ok(bios.clear_master_caution_c130_copilot()?),
        AircraftType::Unknown => Ok(()),
    }
}

fn f16_ready_to_land(bios: &Bios) -> Result<(), Box<dyn std::error::Error>> {
    Ok(())
}

fn c130_ready_to_land(_bios: &Bios) -> Result<(), Box<dyn std::error::Error>> {
    // TODO: Hercules landing checklist.
    Ok(())
}

/// Master arm to OFF. The Hercules has no master arm, so that is a no-op.
pub fn master_arm_off(
    bios: Bios,
    aircraft_type: AircraftType,
) -> Result<(), Box<dyn std::error::Error>> {
    match aircraft_type {
        AircraftType::F16 => Ok(bios.master_arm_off()?),
        AircraftType::C130 | AircraftType::Unknown => Ok(()),
    }
}

/// Countermeasures off: F-16 CMDS mode knob to OFF, Hercules defensive master to STBY.
pub fn countermeasures_off(
    bios: Bios,
    aircraft_type: AircraftType,
) -> Result<(), Box<dyn std::error::Error>> {
    match aircraft_type {
        AircraftType::F16 => Ok(bios.countermeasures_off()?),
        AircraftType::C130 => Ok(bios.countermeasures_off_c130()?),
        AircraftType::Unknown => Ok(()),
    }
}
