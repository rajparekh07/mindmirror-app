use std::collections::{BTreeSet, HashMap};

use unicode_normalization::UnicodeNormalization;

use crate::{NoteId, Store};

/// A small in-memory index over note titles and text. Build it once with
/// [`SearchIndex::build`], then keep it current with [`SearchIndex::upsert`] after each save and
/// [`SearchIndex::remove`] after a delete.
///
/// A query matches a note when every word in it is the start of some word in the note's title or
/// text, ignoring case: "pack li" finds "Packing list". Title matches rank above text matches.
#[derive(Debug, Default)]
pub struct SearchIndex {
    docs: HashMap<NoteId, Doc>,
    skipped: Vec<NoteId>,
}

#[derive(Debug)]
struct Doc {
    title: String,
    title_words: BTreeSet<String>,
    text_words: BTreeSet<String>,
}

/// One search result.
#[derive(Clone, Debug, PartialEq)]
pub struct Hit {
    pub id: NoteId,
    pub title: String,
    pub score: u32,
}

/// Lowercase NFC words. NFC first, so "é" typed as e + accent stays one word and matches "é".
/// Text without spaces (Chinese, Japanese) is one long word and only matches from its start.
fn words(s: &str) -> Vec<String> {
    let nfc: String = s.nfc().collect();
    nfc.split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_lowercase)
        .collect()
}

/// 2 for a whole-word match, 1 for a prefix match, 0 for none.
fn match_strength(set: &BTreeSet<String>, term: &str) -> u32 {
    if set.contains(term) {
        return 2;
    }
    let prefix = set
        .range::<str, _>((std::ops::Bound::Included(term), std::ops::Bound::Unbounded))
        .next()
        .is_some_and(|w| w.starts_with(term));
    u32::from(prefix)
}

impl SearchIndex {
    /// Indexes every note in the store. Text that isn't valid UTF-8 is indexed with the bad bytes
    /// replaced. A note that can't be read at all is left out and listed in
    /// [`SearchIndex::skipped`].
    pub fn build(store: &Store) -> SearchIndex {
        let mut index = SearchIndex::default();
        for meta in store.notes() {
            match std::fs::read(&meta.path) {
                Ok(bytes) => index.upsert(&meta.id, &meta.title, &String::from_utf8_lossy(&bytes)),
                Err(_) => index.skipped.push(meta.id),
            }
        }
        index
    }

    /// Notes [`SearchIndex::build`] couldn't read.
    pub fn skipped(&self) -> &[NoteId] {
        &self.skipped
    }

    /// Adds or replaces one note.
    pub fn upsert(&mut self, id: &NoteId, title: &str, text: &str) {
        self.docs.insert(
            id.clone(),
            Doc {
                title: title.to_owned(),
                title_words: words(title).into_iter().collect(),
                text_words: words(text).into_iter().collect(),
            },
        );
    }

    pub fn remove(&mut self, id: &NoteId) {
        self.docs.remove(id);
    }

    pub fn len(&self) -> usize {
        self.docs.len()
    }

    pub fn is_empty(&self) -> bool {
        self.docs.is_empty()
    }

    /// Notes matching every word of `query`, best first. An empty query matches nothing.
    pub fn search(&self, query: &str) -> Vec<Hit> {
        let terms = words(query);
        if terms.is_empty() {
            return Vec::new();
        }
        let mut hits: Vec<Hit> = self
            .docs
            .iter()
            .filter_map(|(id, doc)| {
                let mut score = 0;
                for t in &terms {
                    let in_title = match_strength(&doc.title_words, t);
                    let in_text = match_strength(&doc.text_words, t);
                    if in_title == 0 && in_text == 0 {
                        return None;
                    }
                    score += in_title * 3 + in_text;
                }
                Some(Hit {
                    id: id.clone(),
                    title: doc.title.clone(),
                    score,
                })
            })
            .collect();
        hits.sort_by(|a, b| {
            b.score
                .cmp(&a.score)
                .then_with(|| a.title.to_lowercase().cmp(&b.title.to_lowercase()))
                .then_with(|| a.id.cmp(&b.id))
        });
        hits
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::TempDir;

    fn id(s: &str) -> NoteId {
        NoteId::parse(s).unwrap()
    }

    #[test]
    fn prefix_words_all_must_match() {
        let mut ix = SearchIndex::default();
        ix.upsert(&id("a"), "Packing list", "passport, charger, socks");
        ix.upsert(&id("b"), "Groceries", "milk, bread");
        let titles = |q: &str| {
            ix.search(q)
                .into_iter()
                .map(|h| h.title)
                .collect::<Vec<_>>()
        };
        assert_eq!(titles("pack li"), ["Packing list"]);
        assert_eq!(titles("PASSPORT"), ["Packing list"]);
        assert_eq!(titles("pass milk"), Vec::<String>::new());
        assert_eq!(titles("   "), Vec::<String>::new());
        assert_eq!(titles("bre"), ["Groceries"]);
    }

    #[test]
    fn title_matches_rank_first() {
        let mut ix = SearchIndex::default();
        ix.upsert(&id("a"), "Notes", "ideas about porto trip");
        ix.upsert(&id("b"), "Porto trip", "dates");
        let hits = ix.search("porto");
        assert_eq!(hits[0].title, "Porto trip");
        assert_eq!(hits[1].title, "Notes");
        assert!(hits[0].score > hits[1].score);
    }

    #[test]
    fn unicode_and_updates() {
        let mut ix = SearchIndex::default();
        ix.upsert(&id("a"), "Café", "Ölüdeniz and Pärnu");
        assert_eq!(ix.search("café").len(), 1);
        assert_eq!(ix.search("PÄRNU").len(), 1);
        ix.upsert(&id("a"), "Café", "nothing here");
        assert!(ix.search("pärnu").is_empty());
        ix.remove(&id("a"));
        assert!(ix.is_empty());
    }

    #[test]
    fn nfc_and_nfd_match_each_other() {
        let mut ix = SearchIndex::default();
        ix.upsert(&id("a"), "Notes", "Cafe\u{301} near Pärnu");
        assert_eq!(ix.search("caf\u{e9}").len(), 1);
        assert_eq!(ix.search("cafe\u{301}").len(), 1);
        assert!(ix.search("cafe").is_empty());
    }

    #[test]
    fn builds_from_a_store() {
        let dir = TempDir::new();
        let mut store = Store::open(dir.path()).unwrap();
        store.create("Packing list", "passport").unwrap();
        store.create("Groceries", "milk").unwrap();
        let ix = SearchIndex::build(&store);
        assert_eq!(ix.len(), 2);
        assert_eq!(ix.search("passport")[0].title, "Packing list");
    }

    #[test]
    fn build_survives_odd_files() {
        let dir = TempDir::new();
        let mut store = Store::open(dir.path()).unwrap();
        store.create("Good", "fine").unwrap();
        // Latin-1, not UTF-8.
        std::fs::write(dir.path().join("Latin.md"), b"caf\xe9 menu").unwrap();
        // Listed, then gone before it's read.
        let gone = store.create("Gone", "x").unwrap().id;
        store.refresh().unwrap();
        std::fs::remove_file(dir.path().join("Gone.md")).unwrap();
        let ix = SearchIndex::build(&store);
        assert_eq!(ix.len(), 2);
        assert_eq!(ix.search("menu")[0].title, "Latin");
        assert_eq!(ix.skipped(), [gone]);
    }
}
