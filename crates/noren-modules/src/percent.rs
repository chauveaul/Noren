//! `+5%`, `-5%`, `40%`, `40` and `0.4` arguments, for `noren audio volume` and
//! `noren brightness`.

/// Parses `arg` against `current` (percent) into a new percent in 0…100. A bare number with a
/// dot and at most 1 is a fraction (`0.4` → 40). `what` names the value in errors.
pub fn parse(arg: &str, current: f64, what: &str) -> Result<f64, String> {
    let a = arg.trim();
    let (sign, rest) = match a.chars().next() {
        Some('+') => (1.0, &a[1..]),
        Some('-') => (-1.0, &a[1..]),
        _ => (0.0, a),
    };
    let num = rest.trim_end_matches('%');
    let mut v: f64 = num
        .parse()
        .map_err(|_| format!("not a {what}: {arg:?} (try +5%, -5% or 40%)"))?;
    if !rest.ends_with('%') && num.contains('.') && v <= 1.0 {
        v *= 100.0;
    }
    let target = if sign == 0.0 { v } else { current + sign * v };
    Ok(target.clamp(0.0, 100.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_relative_absolute_and_fractions() {
        assert_eq!(parse("+5%", 40.0, "x"), Ok(45.0));
        assert_eq!(parse("-50", 40.0, "x"), Ok(0.0));
        assert_eq!(parse("70%", 40.0, "x"), Ok(70.0));
        assert_eq!(parse("0.25", 40.0, "x"), Ok(25.0));
        assert!(parse("loud", 40.0, "volume")
            .unwrap_err()
            .contains("not a volume"));
    }
}
