//! Pure name validation for everything loom turns into a path segment.
//!
//! Slugs and artifact names become directory and file names under
//! `$LOOM_HOME`, so acceptance must imply path safety. The predicates work on
//! bytes so the `kani` proofs at the bottom can check them for every input up
//! to a bound. `tests/properties.rs` checks them against a reference regex.

/// Longest accepted system slug, in bytes.
pub const SLUG_MAX: usize = 64;

/// Longest accepted artifact name, in bytes.
pub const ARTIFACT_NAME_MAX: usize = 128;

/// Why a name was rejected. Each variant has a stable human reason.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NameProblem {
    Empty,
    TooLong,
    ParentRef,
    Separator,
    LeadingDot,
    Charset,
}

impl NameProblem {
    /// The reason shown after `invalid system slug`.
    pub fn slug_reason(self) -> &'static str {
        match self {
            Self::Empty => "slug is empty",
            Self::TooLong => "slug is longer than 64 characters",
            Self::ParentRef | Self::LeadingDot => "slug may not contain `..`",
            Self::Separator => "slug may not contain path separators",
            Self::Charset => "only lowercase ASCII letters, digits, and hyphens are allowed",
        }
    }

    /// The reason shown after `invalid artifact name`.
    pub fn artifact_reason(self) -> &'static str {
        match self {
            Self::Empty => "name is empty",
            Self::TooLong => "name is longer than 128 characters",
            Self::ParentRef => "name may not contain `..`",
            Self::Separator => "name may not contain path separators",
            Self::LeadingDot => "name may not start with a dot",
            Self::Charset => "only ASCII letters, digits, hyphens, and underscores are allowed",
        }
    }
}

fn has_parent_ref(bytes: &[u8]) -> bool {
    bytes.windows(2).any(|pair| pair == b"..") || bytes == b"."
}

fn has_separator(bytes: &[u8]) -> bool {
    bytes.iter().any(|&b| b == b'/' || b == b'\\')
}

fn is_slug_byte(b: u8) -> bool {
    b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-'
}

fn is_artifact_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'-' || b == b'_'
}

/// Check a system slug: 1-64 bytes of `[a-z0-9-]`.
pub fn check_slug(slug: &[u8]) -> Result<(), NameProblem> {
    if slug.is_empty() {
        return Err(NameProblem::Empty);
    }
    if slug.len() > SLUG_MAX {
        return Err(NameProblem::TooLong);
    }
    if has_parent_ref(slug) {
        return Err(NameProblem::ParentRef);
    }
    if has_separator(slug) {
        return Err(NameProblem::Separator);
    }
    if !slug.iter().all(|&b| is_slug_byte(b)) {
        return Err(NameProblem::Charset);
    }
    Ok(())
}

/// Check an artifact name (no extension): 1-128 bytes of `[A-Za-z0-9_-]`.
pub fn check_artifact_name(name: &[u8]) -> Result<(), NameProblem> {
    if name.is_empty() {
        return Err(NameProblem::Empty);
    }
    if name.len() > ARTIFACT_NAME_MAX {
        return Err(NameProblem::TooLong);
    }
    if has_parent_ref(name) {
        return Err(NameProblem::ParentRef);
    }
    if has_separator(name) {
        return Err(NameProblem::Separator);
    }
    if name.first() == Some(&b'.') {
        return Err(NameProblem::LeadingDot);
    }
    if !name.iter().all(|&b| is_artifact_byte(b)) {
        return Err(NameProblem::Charset);
    }
    Ok(())
}

/// True when `name` is safe as a single path segment: non-empty, not `.` or
/// `..`, and free of separators, dots, NUL, and non-ASCII bytes. This is the
/// property the proofs establish for every accepted name.
pub fn is_safe_segment(name: &[u8]) -> bool {
    !name.is_empty()
        && name
            .iter()
            .all(|&b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_names() {
        assert_eq!(check_slug(b"acme-admin"), Ok(()));
        assert_eq!(check_slug(b""), Err(NameProblem::Empty));
        assert_eq!(check_slug(b".."), Err(NameProblem::ParentRef));
        assert_eq!(check_slug(b"a/b"), Err(NameProblem::Separator));
        assert_eq!(check_slug(b"Acme"), Err(NameProblem::Charset));
        assert_eq!(check_slug(&[b'a'; 65]), Err(NameProblem::TooLong));
        assert_eq!(check_artifact_name(b"Hero_v2"), Ok(()));
        assert_eq!(
            check_artifact_name(b".hidden"),
            Err(NameProblem::LeadingDot)
        );
        assert_eq!(check_artifact_name(b"a\\b"), Err(NameProblem::Separator));
    }
}

#[cfg(kani)]
mod proofs {
    use super::*;

    const BOUND: usize = 6;

    fn any_bytes() -> ([u8; BOUND], usize) {
        let bytes: [u8; BOUND] = kani::any();
        let len: usize = kani::any();
        kani::assume(len <= BOUND);
        (bytes, len)
    }

    /// Every slug loom accepts is a single safe path segment.
    #[kani::proof]
    #[kani::unwind(8)]
    fn accepted_slug_is_safe_segment() {
        let (bytes, len) = any_bytes();
        let slug = &bytes[..len];
        if check_slug(slug).is_ok() {
            assert!(is_safe_segment(slug));
            assert!(slug
                .iter()
                .all(|&b| b != b'.' && b != b'/' && b != b'\\' && b != 0));
        }
    }

    /// Every artifact name loom accepts is a single safe path segment.
    #[kani::proof]
    #[kani::unwind(8)]
    fn accepted_artifact_name_is_safe_segment() {
        let (bytes, len) = any_bytes();
        let name = &bytes[..len];
        if check_artifact_name(name).is_ok() {
            assert!(is_safe_segment(name));
            assert!(name.first() != Some(&b'.'));
        }
    }

    /// Slugs are a strict subset of artifact names, so any helper that takes
    /// an artifact name can also take a slug.
    #[kani::proof]
    #[kani::unwind(8)]
    fn slug_implies_artifact_name() {
        let (bytes, len) = any_bytes();
        let slug = &bytes[..len];
        if check_slug(slug).is_ok() {
            assert!(check_artifact_name(slug).is_ok());
        }
    }
}
