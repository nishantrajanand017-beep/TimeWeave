//! Path comparison helpers used for folder approval and exclusion.
//!
//! Comparison is purely lexical: Windows paths are case-insensitive and may
//! use either separator, so both sides are lower-cased and normalized to
//! forward slashes. No file-system access happens here.

/// Lower-cased, forward-slash path without a trailing separator.
pub fn normalize(path: &str) -> String {
    let mut p = path.trim().replace('\\', "/").to_lowercase();
    // Strip Windows verbatim prefix (`//?/`) produced by canonicalize().
    if let Some(rest) = p.strip_prefix("//?/") {
        p = rest.to_owned();
    }
    while p.len() > 1 && p.ends_with('/') && !p.ends_with(":/") {
        p.pop();
    }
    p
}

/// Whether `path` equals `root` or lies inside it.
pub fn is_within(path: &str, root: &str) -> bool {
    let path = normalize(path);
    let root = normalize(root);
    if root.is_empty() {
        return false;
    }
    if path == root {
        return true;
    }
    let prefix = if root.ends_with('/') {
        root
    } else {
        format!("{root}/")
    };
    path.starts_with(&prefix)
}

/// Whether two folders overlap (one contains the other).
pub fn overlaps(a: &str, b: &str) -> bool {
    is_within(a, b) || is_within(b, a)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_separators_case_and_prefix() {
        assert_eq!(normalize("C:\\Users\\X\\"), "c:/users/x");
        assert_eq!(normalize("\\\\?\\C:\\Work"), "c:/work");
        assert_eq!(normalize("C:\\"), "c:/");
    }

    #[test]
    fn within_and_overlap() {
        assert!(is_within("C:/a/b/c.txt", "c:\\A"));
        assert!(is_within("C:/a", "C:/a/"));
        assert!(!is_within("C:/ab/c", "C:/a"));
        assert!(!is_within("C:/a", ""));
        assert!(is_within("C:/x/y", "C:\\"));
        assert!(overlaps("C:/a", "C:/a/b"));
        assert!(overlaps("C:/a/b", "C:/a"));
        assert!(!overlaps("C:/a", "C:/b"));
    }
}
