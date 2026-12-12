//! Borrow the strings from the caller for cache reads. Only misses need
//! owned keys. Both forms must hash the same fields in the same order.
use super::{LookupCacheKey, ValidationCacheKey, ValidationQuery};
use moka::Equivalent;
use std::hash::{Hash, Hasher};

#[derive(Clone, Copy, Hash, PartialEq, Eq)]
pub(super) enum ValidationRef<'a> {
    CodeSystem {
        system: &'a str,
        code: &'a str,
        version: Option<&'a str>,
    },
    ValueSet {
        canonical: &'a str,
        system: Option<&'a str>,
        code: &'a str,
    },
}

impl ValidationQuery {
    fn borrowed(&self) -> ValidationRef<'_> {
        match self {
            Self::CodeSystem(key) => ValidationRef::CodeSystem {
                system: &key.key,
                code: &key.code,
                version: key.version.as_deref(),
            },
            Self::ValueSet(key) => ValidationRef::ValueSet {
                canonical: &key.key,
                system: key.system.as_deref(),
                code: &key.code,
            },
        }
    }
}

impl Hash for ValidationQuery {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.borrowed().hash(state);
    }
}

impl Equivalent<ValidationQuery> for ValidationRef<'_> {
    fn equivalent(&self, key: &ValidationQuery) -> bool {
        *self == key.borrowed()
    }
}

impl From<ValidationRef<'_>> for ValidationQuery {
    fn from(value: ValidationRef<'_>) -> Self {
        match value {
            ValidationRef::CodeSystem {
                system,
                code,
                version,
            } => Self::CodeSystem(ValidationCacheKey {
                key: system.into(),
                system: None,
                code: code.into(),
                version: version.map(String::from),
            }),
            ValidationRef::ValueSet {
                canonical,
                system,
                code,
            } => Self::ValueSet(ValidationCacheKey {
                key: canonical.into(),
                system: system.map(String::from),
                code: code.into(),
                version: None,
            }),
        }
    }
}

#[derive(Clone, Copy, Hash, PartialEq, Eq)]
pub(super) struct LookupRef<'a>(pub &'a str, pub &'a str, pub Option<&'a str>);

impl LookupCacheKey {
    fn borrowed(&self) -> LookupRef<'_> {
        LookupRef(&self.system, &self.code, self.version.as_deref())
    }
}

impl Hash for LookupCacheKey {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.borrowed().hash(state);
    }
}

impl Equivalent<LookupCacheKey> for LookupRef<'_> {
    fn equivalent(&self, key: &LookupCacheKey) -> bool {
        *self == key.borrowed()
    }
}

impl From<LookupRef<'_>> for LookupCacheKey {
    fn from(LookupRef(system, code, version): LookupRef<'_>) -> Self {
        Self {
            system: system.into(),
            code: code.into(),
            version: version.map(String::from),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::hash::{BuildHasher, RandomState};

    #[test]
    fn borrowed_cache_reads_match_only_their_own_operation_and_inputs() {
        use ValidationRef::{CodeSystem, ValueSet};
        let hash = RandomState::new();
        let validations = [
            CodeSystem {
                system: "urn:a",
                code: "abc",
                version: None,
            },
            CodeSystem {
                system: "urn:a",
                code: "abc",
                version: Some("1"),
            },
            CodeSystem {
                system: "urn:b",
                code: "abc",
                version: None,
            },
            ValueSet {
                canonical: "urn:a",
                system: None,
                code: "abc",
            },
            ValueSet {
                canonical: "urn:a",
                system: Some("urn:b"),
                code: "abc",
            },
            ValueSet {
                canonical: "urn:a",
                system: Some("urn:b"),
                code: "abc|",
            },
        ];
        for (i, view) in validations.iter().enumerate() {
            let key = ValidationQuery::from(*view);
            assert_eq!(hash.hash_one(view), hash.hash_one(&key));
            for (j, probe) in validations.iter().enumerate() {
                assert_eq!(probe.equivalent(&key), i == j);
            }
        }
        let lookup = LookupRef("urn:a", "abc", Some("1"));
        let owned = LookupCacheKey::from(lookup);
        assert_eq!(hash.hash_one(lookup), hash.hash_one(&owned));
        assert!(lookup.equivalent(&owned));
        assert!(!LookupRef("urn:a", "abc", None).equivalent(&owned));
    }
}
