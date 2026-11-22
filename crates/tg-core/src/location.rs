//! Locations typed by hand, for sending.
//!
//! Lingram has no position source of its own, so a location to send is typed
//! as latitude and longitude in decimal degrees. Either a point or a comma
//! may separate the decimals, the way the user's language writes them.

/// Why typed coordinates cannot be sent, in the order the fields are read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CoordinateProblem {
    LatitudeMissing,
    LatitudeInvalid,
    LatitudeOutOfRange,
    LongitudeMissing,
    LongitudeInvalid,
    LongitudeOutOfRange,
}

/// Reads typed latitude and longitude, or names the first problem.
pub fn parse_coordinates(latitude: &str, longitude: &str) -> Result<(f64, f64), CoordinateProblem> {
    let latitude = parse_degrees(
        latitude,
        90.0,
        CoordinateProblem::LatitudeMissing,
        CoordinateProblem::LatitudeInvalid,
        CoordinateProblem::LatitudeOutOfRange,
    )?;
    let longitude = parse_degrees(
        longitude,
        180.0,
        CoordinateProblem::LongitudeMissing,
        CoordinateProblem::LongitudeInvalid,
        CoordinateProblem::LongitudeOutOfRange,
    )?;
    Ok((latitude, longitude))
}

fn parse_degrees(
    text: &str,
    limit: f64,
    missing: CoordinateProblem,
    invalid: CoordinateProblem,
    out_of_range: CoordinateProblem,
) -> Result<f64, CoordinateProblem> {
    let text = text.trim().replace(',', ".");
    if text.is_empty() {
        return Err(missing);
    }
    // Plain decimal degrees only: no exponent, no "inf", no "nan", which
    // Rust's float parser would otherwise accept.
    let plain = text
        .strip_prefix(['-', '+'])
        .unwrap_or(&text)
        .chars()
        .all(|c| c.is_ascii_digit() || c == '.')
        && text.matches('.').count() <= 1
        && text.chars().any(|c| c.is_ascii_digit());
    if !plain {
        return Err(invalid);
    }
    let value: f64 = text.parse().map_err(|_| invalid)?;
    if !(-limit..=limit).contains(&value) {
        return Err(out_of_range);
    }
    Ok(value)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn coordinates_are_read_in_either_decimal_style() {
        assert_eq!(
            parse_coordinates("41.0082", "28,9784"),
            Ok((41.0082, 28.9784))
        );
        assert_eq!(parse_coordinates(" -33.86 ", "+151.2"), Ok((-33.86, 151.2)));
    }

    #[test]
    fn the_first_problem_is_named() {
        use CoordinateProblem::*;
        assert_eq!(parse_coordinates("", "1"), Err(LatitudeMissing));
        assert_eq!(parse_coordinates("north", "1"), Err(LatitudeInvalid));
        assert_eq!(parse_coordinates("91", "1"), Err(LatitudeOutOfRange));
        assert_eq!(parse_coordinates("1", ""), Err(LongitudeMissing));
        assert_eq!(parse_coordinates("1", "1e2"), Err(LongitudeInvalid));
        assert_eq!(parse_coordinates("1", "inf"), Err(LongitudeInvalid));
        assert_eq!(parse_coordinates("1", "-180.5"), Err(LongitudeOutOfRange));
        assert_eq!(parse_coordinates("1.2.3", "1"), Err(LatitudeInvalid));
    }
}
