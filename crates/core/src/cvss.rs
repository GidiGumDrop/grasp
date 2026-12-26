//! How severe a vulnerability is, from the CVSS score or vector that a report gives.

/// The name of a score from 0 to 10, as the CVSS standard has it.
pub fn named(score: f64) -> &'static str {
    match score {
        s if s >= 9.0 => "critical",
        s if s >= 7.0 => "high",
        s if s >= 4.0 => "medium",
        s if s > 0.0 => "low",
        _ => "unknown",
    }
}

/// The base score of a CVSS 3 vector such as `CVSS:3.1/AV:N/AC:L/PR:N/UI:N/S:U/C:H/I:H/A:H`.
pub fn score(vector: &str) -> Option<f64> {
    let metrics = vector.strip_prefix("CVSS:3.")?;
    let metric = |name: &str| {
        let mut all = metrics.split('/').filter_map(|m| m.split_once(':'));
        all.find(|(n, _)| *n == name).map(|(_, value)| value)
    };
    let weight = |name: &str, weights: &[(&str, f64)]| {
        let value = metric(name)?;
        let found = weights.iter().find(|(v, _)| *v == value);
        found.map(|(_, w)| *w)
    };
    let changed = metric("S")? == "C";
    let vector = weight("AV", &[("N", 0.85), ("A", 0.62), ("L", 0.55), ("P", 0.2)])?;
    let complexity = weight("AC", &[("L", 0.77), ("H", 0.44)])?;
    let privileges = match changed {
        true => weight("PR", &[("N", 0.85), ("L", 0.68), ("H", 0.5)])?,
        false => weight("PR", &[("N", 0.85), ("L", 0.62), ("H", 0.27)])?,
    };
    let interaction = weight("UI", &[("N", 0.85), ("R", 0.62)])?;
    let loss = |name| weight(name, &[("H", 0.56), ("L", 0.22), ("N", 0.0)]);
    let kept = (1.0 - loss("C")?) * (1.0 - loss("I")?) * (1.0 - loss("A")?);
    let lost = 1.0 - kept;
    let impact = match changed {
        true => 7.52 * (lost - 0.029) - 3.25 * (lost - 0.02).powi(15),
        false => 6.42 * lost,
    };
    if impact <= 0.0 {
        return Some(0.0);
    }
    let exploit = 8.22 * vector * complexity * privileges * interaction;
    let scale = if changed { 1.08 } else { 1.0 };
    Some(rounded_up((scale * (impact + exploit)).min(10.0)))
}

/// To one decimal place, never down, as CVSS 3.1 defines it.
fn rounded_up(x: f64) -> f64 {
    let whole = (x * 100_000.0).round() as i64;
    let up = whole.div_euclid(10_000) + i64::from(whole.rem_euclid(10_000) > 0);
    up as f64 / 10.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vectors_score_as_the_official_calculator_has_them() {
        for (vector, want) in [
            ("AV:N/AC:L/PR:N/UI:N/S:U/C:H/I:H/A:H", 9.8),
            ("AV:N/AC:L/PR:N/UI:N/S:C/C:H/I:H/A:H", 10.0),
            ("AV:N/AC:L/PR:N/UI:R/S:C/C:L/I:L/A:N", 6.1),
            ("AV:N/AC:L/PR:N/UI:N/S:U/C:N/I:N/A:H", 7.5),
            ("AV:L/AC:H/PR:L/UI:N/S:U/C:H/I:H/A:H", 7.0),
            ("AV:P/AC:H/PR:H/UI:R/S:U/C:L/I:N/A:N", 1.6),
            ("AV:N/AC:L/PR:N/UI:N/S:U/C:N/I:N/A:N", 0.0),
        ] {
            assert_eq!(score(&format!("CVSS:3.1/{vector}")), Some(want), "{vector}");
        }
        assert_eq!(score("CVSS:3.1/AV:N"), None);
        assert_eq!(score("CVSS:4.0/AV:N/AC:L"), None);
    }

    #[test]
    fn scores_have_names() {
        let names = [9.8, 7.0, 6.9, 3.9, 0.0].map(named);
        assert_eq!(names, ["critical", "high", "medium", "low", "unknown"]);
    }
}
