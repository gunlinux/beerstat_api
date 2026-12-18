use chrono::{DateTime, SecondsFormat, Utc};

pub fn parse_datetime(raw: &str) -> Result<DateTime<Utc>, String> {
    let raw = raw.trim();
    if let Ok(dt) = DateTime::parse_from_rfc3339(raw) {
        return Ok(dt.with_timezone(&Utc));
    }
    for fmt in [
        "%Y-%m-%d %H:%M:%S%.f%:z",
        "%Y-%m-%dT%H:%M:%S%.f%:z",
        "%Y-%m-%d %H:%M%:z",
        "%Y-%m-%dT%H:%M%:z",
    ] {
        if let Ok(dt) = DateTime::parse_from_str(raw, fmt) {
            return Ok(dt.with_timezone(&Utc));
        }
    }
    for fmt in [
        "%Y-%m-%d %H:%M:%S%.f",
        "%Y-%m-%dT%H:%M:%S%.f",
        "%Y-%m-%d %H:%M:%S",
        "%Y-%m-%dT%H:%M:%S",
        "%Y-%m-%d %H:%M",
        "%Y-%m-%dT%H:%M",
        "%Y-%m-%d",
    ] {
        if let Ok(naive) = chrono::NaiveDateTime::parse_from_str(raw, fmt) {
            return Ok(naive.and_utc());
        }
        if fmt == "%Y-%m-%d"
            && let Ok(date) = chrono::NaiveDate::parse_from_str(raw, fmt)
        {
            return Ok(date.and_hms_opt(0, 0, 0).unwrap().and_utc());
        }
    }
    Err(format!("invalid datetime: {raw}"))
}

pub fn format_db(dt: &DateTime<Utc>) -> String {
    dt.format("%Y-%m-%d %H:%M:%S%.f").to_string()
}

pub fn format_api(dt: &DateTime<Utc>) -> String {
    dt.to_rfc3339_opts(SecondsFormat::AutoSi, true)
}

pub fn format_input(dt: &DateTime<Utc>) -> String {
    dt.format("%Y-%m-%dT%H:%M").to_string()
}

pub fn format_display(dt: &DateTime<Utc>) -> String {
    dt.format("%Y-%m-%d %H:%M").to_string()
}

pub fn py_float_str(value: f64) -> String {
    if value.fract() == 0.0 {
        format!("{value:.1}")
    } else {
        format!("{value}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_common_formats() {
        assert!(parse_datetime("2024-03-01T10:00").is_ok());
        assert!(parse_datetime("2024-03-01T10:00:00").is_ok());
        assert!(parse_datetime("2024-03-01T10:00:00+03:00").is_ok());
        assert!(parse_datetime("2024-03-01 10:00:00.123456").is_ok());
        assert!(parse_datetime("2024-03-01T10:00:00Z").is_ok());
    }

    #[test]
    fn float_display_matches_python() {
        assert_eq!(py_float_str(5.0), "5.0");
        assert_eq!(py_float_str(10.5), "10.5");
    }
}
