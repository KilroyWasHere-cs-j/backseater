//! Unit conversions. DCS reports metres and metres per second; the app speaks feet, knots
//! and feet per minute.

pub const M_TO_FT: f64 = 3.28084;
pub const MS_TO_KT: f64 = 1.943_844;
pub const KT_TO_MS: f64 = 0.514444;
pub const MS_TO_FPM: f64 = 196.85;
pub const FPM_TO_MS: f64 = 1.0 / 196.85;
pub const LB_PER_KG: f64 = 2.204_62;
