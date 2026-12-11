//! Release version comparison for `noren check-update` (NORE-501): `1.2.3` and
//! `1.2.3-rc.4`, where a release candidate comes before its release.

use std::cmp::Ordering;

/// A parsed version: numbers, and the pre-release part (`rc.1`) if any.
#[derive(Debug, Clone)]
pub struct Version {
    pub numbers: Vec<u64>,
    pub pre: Option<String>,
}

impl Version {
    /// `v1.2.3`, `1.2.3`, `1.2.3-rc.1`; `None` for anything else.
    pub fn parse(s: &str) -> Option<Version> {
        let s = s.trim().trim_start_matches('v');
        let (core, pre) = match s.split_once('-') {
            Some((c, p)) => (c, Some(p.to_string())),
            None => (s, None),
        };
        let numbers = core
            .split('.')
            .map(|n| n.parse().ok())
            .collect::<Option<Vec<u64>>>()?;
        (!numbers.is_empty()).then_some(Version { numbers, pre })
    }

    pub fn is_prerelease(&self) -> bool {
        self.pre.is_some()
    }
}

/// Compares pre-release parts the semver way: dot-separated, numbers numerically.
fn cmp_pre(a: &str, b: &str) -> Ordering {
    for (x, y) in a.split('.').zip(b.split('.')) {
        let o = match (x.parse::<u64>(), y.parse::<u64>()) {
            (Ok(m), Ok(n)) => m.cmp(&n),
            _ => x.cmp(y),
        };
        if o != Ordering::Equal {
            return o;
        }
    }
    a.split('.').count().cmp(&b.split('.').count())
}

impl Ord for Version {
    fn cmp(&self, other: &Self) -> Ordering {
        let len = self.numbers.len().max(other.numbers.len());
        for i in 0..len {
            let a = self.numbers.get(i).copied().unwrap_or(0);
            let b = other.numbers.get(i).copied().unwrap_or(0);
            if a != b {
                return a.cmp(&b);
            }
        }
        match (&self.pre, &other.pre) {
            (None, None) => Ordering::Equal,
            (Some(_), None) => Ordering::Less,
            (None, Some(_)) => Ordering::Greater,
            (Some(a), Some(b)) => cmp_pre(a, b),
        }
    }
}

impl PartialEq for Version {
    /// Equal when they order equal: `1.2` is `1.2.0`.
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other) == Ordering::Equal
    }
}

impl Eq for Version {}

impl PartialOrd for Version {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// The newest of `tags` worth offering to someone on `current`: releases, and release
/// candidates only to someone already on one. `None` when nothing is newer.
pub fn newer<'a>(current: &str, tags: impl IntoIterator<Item = &'a str>) -> Option<&'a str> {
    let cur = Version::parse(current)?;
    tags.into_iter()
        .filter_map(|t| Version::parse(t).map(|v| (t, v)))
        .filter(|(_, v)| cur.is_prerelease() || !v.is_prerelease())
        .filter(|(_, v)| *v > cur)
        .max_by(|a, b| a.1.cmp(&b.1))
        .map(|(t, _)| t)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(s: &str) -> Version {
        Version::parse(s).unwrap()
    }

    #[test]
    fn orders_like_semver() {
        assert!(v("1.0.0") > v("0.9.9"));
        assert!(v("1.0.0") > v("1.0.0-rc.2"));
        assert!(v("1.0.0-rc.10") > v("1.0.0-rc.2"));
        assert!(v("1.0.0-rc.1") > v("0.0.3"));
        assert_eq!(v("v1.2"), v("1.2.0"));
        assert!(Version::parse("nightly").is_none());
    }

    #[test]
    fn offers_candidates_only_to_candidates() {
        let tags = ["v0.0.3", "v1.0.0-rc.1", "v0.0.2"];
        assert_eq!(newer("0.0.3", tags), None);
        assert_eq!(newer("0.0.2", tags), Some("v0.0.3"));
        assert_eq!(
            newer("1.0.0-rc.1", ["v1.0.0-rc.2", "v1.0.0"]),
            Some("v1.0.0")
        );
        assert_eq!(newer("1.0.0-rc.1", ["v1.0.0-rc.2"]), Some("v1.0.0-rc.2"));
    }
}
