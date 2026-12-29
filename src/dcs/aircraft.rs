//! Which aircraft we are in, so actions (checklists, switch throws) can differ per type.

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum AircraftType {
    /// F-16C Viper.
    F16,
    /// C-130 Hercules.
    C130,
    /// Not recognised yet, or no telemetry received.
    #[default]
    Unknown,
}

impl AircraftType {
    /// The folder under `supporting_files/module_docs/` holding this aircraft's manuals.
    pub fn docs_dir(self) -> Option<&'static str> {
        match self {
            Self::F16 => Some("f16"),
            Self::C130 => Some("c130j"),
            Self::Unknown => None,
        }
    }

    /// A readable name for prompts.
    pub fn display_name(self) -> &'static str {
        match self {
            Self::F16 => "F-16C Viper",
            Self::C130 => "C-130J Hercules",
            Self::Unknown => "unknown aircraft",
        }
    }

    /// Map the DCS unit type name (the `aircraft` field in telemetry, e.g. `F-16C_50`).
    pub fn from_dcs_name(name: &str) -> Self {
        let n = name.to_ascii_uppercase();
        if n.starts_with("F-16") || n.starts_with("F16") {
            Self::F16
        } else if n.starts_with("C-130") || n.starts_with("C130") || n.contains("HERCULES") {
            Self::C130
        } else {
            Self::Unknown
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_dcs_names() {
        assert_eq!(AircraftType::from_dcs_name("F-16C_50"), AircraftType::F16);
        assert_eq!(AircraftType::from_dcs_name("C-130J-30"), AircraftType::C130);
        assert_eq!(AircraftType::from_dcs_name("Su-25T"), AircraftType::Unknown);
    }
}
