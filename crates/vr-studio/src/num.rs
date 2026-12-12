//! How the studio writes numbers: one rule for a difference, so a value
//! that rounds to nothing never shows as `+0.000` or `-0.000`.

/// `d` with its sign to `digits` places: `+0.042`, `-0.010`, and `0.000`
/// with no sign for what rounds to nothing at those places.
pub fn signed_to(d: f64, digits: usize) -> String {
    let s = format!("{d:+.digits$}");
    let zero = s[1..].bytes().all(|b| b == b'0' || b == b'.');
    if zero { s[1..].to_string() } else { s }
}

/// A difference of seconds to the millisecond.
pub fn signed(d: f64) -> String {
    signed_to(d, 3)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_rounds_to_nothing_has_no_sign() {
        assert_eq!(signed(0.0004), "0.000");
        assert_eq!(signed(-0.0004), "0.000");
        assert_eq!(signed(-0.0), "0.000");
        assert_eq!(signed(0.0005), "+0.001");
        assert_eq!(signed(-0.042), "-0.042");
        assert_eq!(signed_to(-0.4, 0), "0");
        assert_eq!(signed_to(-0.6, 0), "-1");
        assert_eq!(signed_to(12.0, 1), "+12.0");
        assert_eq!(signed_to(-0.04, 1), "0.0");
    }
}
