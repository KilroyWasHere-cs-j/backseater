//! Small text formatters.

use std::time::Duration;

/// "12s", "3m 05s" or "1h 02m".
pub fn ago(d: Duration) -> String {
    let s = d.as_secs();
    match s {
        0..=59 => format!("{s}s"),
        60..=3599 => format!("{}m {:02}s", s / 60, s % 60),
        _ => format!("{}h {:02}m", s / 3600, (s % 3600) / 60),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ages_are_short_and_readable() {
        assert_eq!(ago(Duration::from_secs(7)), "7s");
        assert_eq!(ago(Duration::from_secs(185)), "3m 05s");
        assert_eq!(ago(Duration::from_secs(3725)), "1h 02m");
    }
}
