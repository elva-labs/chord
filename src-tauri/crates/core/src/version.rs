//! Reading versions: the one an agent says it is, and the order of releases.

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

/// Whether the release `theirs` comes before `ours`, by semantic version
/// order: a pre-release comes before its release, and pre-release parts
/// compare as numbers when both are. A version that cannot be read, the
/// empty one among them, comes before any that can.
pub fn precedes(theirs: &str, ours: &str) -> bool {
    fn parts(version: &str) -> Option<([u64; 3], Option<Vec<&str>>)> {
        let version = version.split('+').next()?;
        let (core, pre) = match version.split_once('-') {
            Some((core, pre)) => (core, Some(pre.split('.').collect())),
            None => (version, None),
        };
        let mut numbers = core.split('.').map(|part| part.parse::<u64>().ok());
        let parsed = [numbers.next()??, numbers.next()??, numbers.next()??];
        numbers.next().is_none().then_some((parsed, pre))
    }
    fn before(a: &[&str], b: &[&str]) -> bool {
        for (x, y) in a.iter().zip(b) {
            let order = match (x.parse::<u64>(), y.parse::<u64>()) {
                (Ok(x), Ok(y)) => x.cmp(&y),
                (Ok(_), Err(_)) => std::cmp::Ordering::Less,
                (Err(_), Ok(_)) => std::cmp::Ordering::Greater,
                (Err(_), Err(_)) => x.cmp(y),
            };
            if order != std::cmp::Ordering::Equal {
                return order.is_lt();
            }
        }
        a.len() < b.len()
    }
    let (Some((theirs, their_pre)), Some((ours, our_pre))) = (parts(theirs), parts(ours)) else {
        return parts(theirs).is_none();
    };
    if theirs != ours {
        return theirs < ours;
    }
    match (their_pre, our_pre) {
        (Some(a), Some(b)) => before(&a, &b),
        (Some(_), None) => true,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn releases_follow_semantic_version_order() {
        assert!(precedes("missing", "1.0.0"));
        assert!(precedes("", "1.0.0"));
        assert!(precedes("0.9.9", "1.0.0"));
        assert!(precedes("1.0.0-beta.20", "1.0.0"));
        assert!(precedes("1.0.0-beta.9", "1.0.0-beta.20"));
        assert!(precedes("1.0.0-alpha.3", "1.0.0-beta.1"));
        assert!(precedes("1.0.0-beta", "1.0.0-beta.1"));
        assert!(!precedes("1.0.0", "1.0.0"));
        assert!(!precedes("1.0.0-beta.20", "1.0.0-beta.20"));
        assert!(!precedes("1.0.0-beta.21", "1.0.0-beta.20"));
        assert!(!precedes("1.0.0", "1.0.0-beta.20"));
        assert!(!precedes("1.1.0", "1.0.5"));
        assert!(!precedes("1.0.0+build.7", "1.0.0"));
    }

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
