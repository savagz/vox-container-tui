use jiff::Timestamp;
use jiff::tz::TimeZone;

/// Formatea un instante en la zona horaria del sistema. jiff cachea la zona,
/// así que llamarlo en cada dibujado no relee `/etc/localtime`.
pub fn local(ts: Timestamp, format: &str) -> String {
    ts.to_zoned_datetime(TimeZone::system()).strftime(format).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formatea_el_nombre_de_snapshot() {
        let text = local(Timestamp::now(), "snap-%Y%m%d-%H%M%S");
        assert_eq!(text.len(), "snap-20260102-030405".len(), "{text}");
        assert!(text["snap-".len()..].chars().all(|c| c.is_ascii_digit() || c == '-'), "{text}");
    }
}
