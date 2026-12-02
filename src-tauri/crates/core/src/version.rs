//! Reading the version an agent says it is.

/// A version's three numbers. A leading `v` and anything after a dash or a
/// plus is left out, and a missing third number is 0. A part that is there
/// and is not a number, as in `1.5.21rc1` or `1.5.x`, makes the version
/// unreadable.
pub(crate) fn numbers(version: &str) -> Option<(u64, u64, u64)> {
    let version = version.strip_prefix(['v', 'V']).unwrap_or(version);
    let core = version.split(['-', '+']).next()?;
    let mut parts = core.split('.');
    let major = parts.next()?.parse().ok()?;
    let minor = parts.next()?.parse().ok()?;
    let patch = match parts.next() {
        Some(part) => part.parse().ok()?,
        None => 0,
    };
    Some((major, minor, patch))
}

/// Whether `version` is older than `oldest`. A version that cannot be read
/// is not.
pub(crate) fn older_than(version: &str, oldest: (u64, u64, u64)) -> bool {
    numbers(version).is_some_and(|found| found < oldest)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_version_is_three_numbers_and_what_cannot_be_read_is_none() {
        assert_eq!(numbers("1.5.20"), Some((1, 5, 20)));
        assert_eq!(numbers("v1.5.20"), Some((1, 5, 20)));
        assert_eq!(numbers("1.5"), Some((1, 5, 0)));
        assert_eq!(numbers("0.169.0-alpha.2"), Some((0, 169, 0)));
        assert_eq!(numbers("1.5.20+build"), Some((1, 5, 20)));
        assert_eq!(numbers("1.5.21rc1"), None);
        assert_eq!(numbers("1.5.x"), None);
        assert_eq!(numbers("1"), None);
        assert_eq!(numbers("dev"), None);
        assert_eq!(numbers(""), None);
    }

    #[test]
    fn only_a_readable_older_version_is_older() {
        assert!(older_than("v1.5.19", (1, 5, 20)));
        assert!(!older_than("1.5.20", (1, 5, 20)));
        assert!(!older_than("1.5.x", (1, 5, 20)));
    }
}
