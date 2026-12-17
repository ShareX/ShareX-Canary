//! A version number, and which of two is newer.
//!
//! Up to four dot separated numbers, an optional `-pre-release` tag and ignored build metadata. The app's update check
//! (`crates/sharex-app/src/update_check.rs`) and the launcher use this one type, so they always agree on which release
//! is newer.

use std::cmp::Ordering;

/// A version number: `18.0.1`, `v1.2`, `0.2.0-rc.1`. Build metadata (`+...`) is ignored.
#[derive(Clone, Debug)]
pub struct Version {
    numbers: Vec<u64>,
    pre: Option<String>,
}

impl Version {
    /// Parses a tag or version; `None` when it is not up to four dot separated numbers with an optional
    /// `-pre-release` tag.
    pub fn parse(text: &str) -> Option<Version> {
        let text = text.trim();
        let text = text.strip_prefix('v').or_else(|| text.strip_prefix('V')).unwrap_or(text);
        let text = text.split('+').next()?;
        let (core, pre) = match text.split_once('-') {
            Some((core, pre)) if !pre.is_empty() && pre.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-') => (core, Some(pre.to_string())),
            Some(_) => return None,
            None => (text, None),
        };
        let numbers: Vec<u64> = core.split('.').map(|p| if p.is_empty() || !p.bytes().all(|b| b.is_ascii_digit()) { None } else { p.parse().ok() }).collect::<Option<_>>()?;
        if numbers.is_empty() || numbers.len() > 4 {
            return None;
        }
        Some(Version { numbers, pre })
    }

    /// The first number: `18` of `18.0.1`.
    pub fn major(&self) -> u64 {
        self.numbers[0]
    }

    /// Whether this is a pre-release rather than a release.
    pub fn is_pre_release(&self) -> bool {
        self.pre.is_some()
    }
}

impl std::fmt::Display for Version {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let numbers: Vec<String> = self.numbers.iter().map(u64::to_string).collect();
        write!(f, "{}", numbers.join("."))?;
        if let Some(pre) = &self.pre {
            write!(f, "-{pre}")?;
        }
        Ok(())
    }
}

impl PartialEq for Version {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other) == Ordering::Equal
    }
}

impl Eq for Version {}

impl Ord for Version {
    fn cmp(&self, other: &Self) -> Ordering {
        let len = self.numbers.len().max(other.numbers.len());
        for index in 0..len {
            let a = self.numbers.get(index).copied().unwrap_or(0);
            let b = other.numbers.get(index).copied().unwrap_or(0);
            match a.cmp(&b) {
                Ordering::Equal => {}
                other => return other,
            }
        }
        match (&self.pre, &other.pre) {
            (None, None) => Ordering::Equal,
            // A release is newer than its own pre-releases.
            (None, Some(_)) => Ordering::Greater,
            (Some(_), None) => Ordering::Less,
            (Some(a), Some(b)) => compare_pre(a, b),
        }
    }
}

impl PartialOrd for Version {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// Compares two pre-release tags identifier by identifier: numbers numerically and below text, text by letters, a
/// shorter tag below a longer one that starts the same.
fn compare_pre(a: &str, b: &str) -> Ordering {
    let (mut a, mut b) = (a.split('.'), b.split('.'));
    loop {
        match (a.next(), b.next()) {
            (None, None) => return Ordering::Equal,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(x), Some(y)) => {
                let ordering = match (x.parse::<u64>(), y.parse::<u64>()) {
                    (Ok(x), Ok(y)) => x.cmp(&y),
                    (Ok(_), Err(_)) => Ordering::Less,
                    (Err(_), Ok(_)) => Ordering::Greater,
                    (Err(_), Err(_)) => x.cmp(y),
                };
                if ordering != Ordering::Equal {
                    return ordering;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_and_compares_like_the_update_check() {
        assert!(Version::parse("18.0.1").is_some());
        assert!(Version::parse("v1.2").is_some());
        assert!(Version::parse("0.2.0-rc.1").is_some());
        assert!(Version::parse("1.2.3.4.5").is_none());
        assert!(Version::parse("1.2.x").is_none());
        assert!(Version::parse("").is_none());
    }

    #[test]
    fn a_release_is_newer_than_its_own_pre_release() {
        assert!(Version::parse("1.0.0").unwrap() > Version::parse("1.0.0-rc.1").unwrap());
        assert!(Version::parse("1.0.0-rc.2").unwrap() > Version::parse("1.0.0-rc.1").unwrap());
        assert!(Version::parse("1.0.1").unwrap() > Version::parse("1.0.0").unwrap());
        assert!(Version::parse("1.0.0").unwrap() == Version::parse("1.0.0+build").unwrap());
    }
}
