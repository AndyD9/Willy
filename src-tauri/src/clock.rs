//! Horloge sans chrono : horodatages enregistrés dans la base et date du jour du prompt.

use std::time::{SystemTime, UNIX_EPOCH};
use time::{Date, OffsetDateTime};

/// Millisecondes depuis le 1er janvier 1970 en UTC : le format de `created_at`, `updated_at`
/// et `indexed_at` dans la base (celui de `chrono::Utc::now().timestamp_millis()`).
pub fn now_ms() -> i64 {
    millis(SystemTime::now())
}

/// Secondes depuis le 1er janvier 1970 en UTC (jetons OAuth, instantanés et journal du réseau de
/// la machine).
pub fn now_secs() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

fn millis(t: SystemTime) -> i64 {
    t.duration_since(UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

/// Date du jour à l'heure locale, AAAA-MM-JJ ; en UTC si le fuseau de la machine est introuvable.
pub fn today() -> String {
    ymd(local_now().date())
}

/// Date et heure locales, « AAAA-MM-JJ 14h05 » : le nom du dossier d'une session sans dossier.
pub fn stamp() -> String {
    hm(local_now())
}

/// L'heure locale ; en UTC si le fuseau de la machine est introuvable.
fn local_now() -> OffsetDateTime {
    OffsetDateTime::now_local().unwrap_or_else(|_| OffsetDateTime::now_utc())
}

fn hm(t: OffsetDateTime) -> String {
    format!("{} {:02}h{:02}", ymd(t.date()), t.hour(), t.minute())
}

/// Même rendu que `%Y-%m-%d` de chrono (année sur 4 chiffres au moins).
fn ymd(d: Date) -> String {
    format!("{:04}-{:02}-{:02}", d.year(), u8::from(d.month()), d.day())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;
    use time::Month;

    #[test]
    fn millis_since_epoch() {
        assert_eq!(millis(UNIX_EPOCH), 0);
        assert_eq!(millis(UNIX_EPOCH + Duration::from_millis(1_796_601_600_123)), 1_796_601_600_123);
        // Les fractions de milliseconde sont tronquées, comme le faisait chrono.
        assert_eq!(millis(UNIX_EPOCH + Duration::from_nanos(1_796_601_600_123_999_999)), 1_796_601_600_123);
        let now = now_ms();
        assert!(now > 1_700_000_000_000 && now < 10_000_000_000_000, "{now} n'est pas en millisecondes");
    }

    #[test]
    fn date_is_padded_like_chrono() {
        assert_eq!(ymd(Date::from_calendar_date(2026, Month::December, 7).unwrap()), "2026-12-07");
        assert_eq!(ymd(Date::from_calendar_date(2027, Month::March, 5).unwrap()), "2027-03-05");
        assert_eq!(ymd(Date::from_calendar_date(999, Month::January, 1).unwrap()), "0999-01-01");
        let t = today();
        assert_eq!((t.len(), &t[4..5], &t[7..8]), (10, "-", "-"), "{t}");
    }

    #[test]
    fn stamp_names_a_folder() {
        let t = Date::from_calendar_date(2026, Month::December, 7).unwrap().with_hms(9, 5, 0).unwrap().assume_utc();
        assert_eq!(hm(t), "2026-12-07 09h05");
        assert_eq!(stamp().len(), 16);
    }
}
