use std::collections::hash_map::RandomState;
use std::fmt;
use std::hash::{BuildHasher, Hasher};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

/// A note's stable id. It stays the same when the note is renamed, and names the note's history
/// file. Ids are 1 to 64 ASCII letters, digits, `-` or `_`, so they are always safe in a path.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct NoteId(String);

impl NoteId {
    /// Parses an id, rejecting anything that isn't safe to use as a file name.
    pub fn parse(s: &str) -> Option<NoteId> {
        let ok = !s.is_empty()
            && s.len() <= 64
            && s.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
        ok.then(|| NoteId(s.to_owned()))
    }

    /// A new random id: 16 lowercase hex digits.
    pub(crate) fn generate() -> NoteId {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        // RandomState is seeded randomly per process, which is enough to keep ids apart.
        let mut h = RandomState::new().build_hasher();
        h.write_u128(nanos);
        h.write_u64(COUNTER.fetch_add(1, Ordering::Relaxed));
        h.write_u32(std::process::id());
        NoteId(format!("{:016x}", h.finish()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for NoteId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl TryFrom<String> for NoteId {
    type Error = String;
    fn try_from(s: String) -> Result<Self, Self::Error> {
        NoteId::parse(&s).ok_or_else(|| format!("invalid note id {s:?}"))
    }
}

impl From<NoteId> for String {
    fn from(id: NoteId) -> String {
        id.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn generated_ids_are_valid_and_distinct() {
        let ids: HashSet<NoteId> = (0..2000).map(|_| NoteId::generate()).collect();
        assert_eq!(ids.len(), 2000);
        for id in &ids {
            assert_eq!(id.as_str().len(), 16);
            assert_eq!(NoteId::parse(id.as_str()).as_ref(), Some(id));
        }
    }

    #[test]
    fn parse_rejects_unsafe_ids() {
        for bad in ["", "../x", "a/b", "a.b", "a b", &"x".repeat(65)] {
            assert!(NoteId::parse(bad).is_none(), "{bad:?}");
        }
        assert!(NoteId::parse("abc-DEF_123").is_some());
    }

    #[test]
    fn serde_rejects_unsafe_ids() {
        assert!(serde_json::from_str::<NoteId>("\"../../etc\"").is_err());
        let id: NoteId = serde_json::from_str("\"0123abcd\"").unwrap();
        assert_eq!(serde_json::to_string(&id).unwrap(), "\"0123abcd\"");
    }
}
