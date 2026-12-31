//! Keeping what the editor can't show when an edited note is saved.
//!
//! The editor reads a note's Markdown into its own model and writes a canonical form back, and
//! that trip drops a few things (a code fence's language tag, a numbered list's first number,
//! bold or italic on edge spaces, an indented task, anything outside the v1 formats). So the app
//! never saves the editor's Markdown as is. It keeps three texts per note:
//!
//! - `original`: the file as last read or written,
//! - `base`: what the editor wrote for `original` (the canonical form),
//! - `edited`: what the editor writes now.
//!
//! [`keep_untouched`] applies the change from `base` to `edited` onto `original`, the way `diff3`
//! merges two branches: every region the user didn't touch comes from `original`, byte for byte,
//! and every region they changed comes from `edited`. It works on lines first, and where a changed
//! line also differs between `base` and `original` (say the user typed in a list item that starts
//! at 3), on characters inside those lines, so the user's typing lands next to the `3.` instead of
//! replacing it.
//!
//! A move (lines cut from one place and put back in another, as the board does with a card) looks
//! to a diff like a delete and an insert, so the inserted lines would come from `edited` and lose
//! what the file had in them. [`with_moves`] finds such moves first and makes the same move in
//! `original` and `base`, so the moved lines are untouched again and keep their bytes.
//!
//! [`text_to_save`] tries the merges from finest to coarsest, with moves first, and keeps the
//! first one that reads back into exactly what the editor shows, so a merge can never change the
//! note's content. If none does, it saves `edited` itself.

use crate::editor::markdown::Fence;

/// How many edits a diff looks for before it gives up and treats the rest as one change. Keeps
/// a diff of two very different texts from taking long; the result is then coarser, never wrong.
const MAX_EDITS: usize = 2_000;
/// Longest run of changed text (per side, in characters) merged character by character.
const MAX_CHAR_MERGE: usize = 20_000;

/// The three texts a save merges.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Saved {
    /// The note's file as last read or written.
    pub original: String,
    /// The editor's Markdown for `original`.
    pub base: String,
}

impl Saved {
    /// What was read from a file, with `canonical` the editor's Markdown for it.
    pub fn new(original: String, canonical: impl Fn(&str) -> String) -> Saved {
        let base = canonical(&original);
        Saved { original, base }
    }
}

/// The text to write for a note whose editor now writes `edited`. `canonical` is the editor's
/// round trip (Markdown in, Markdown out).
///
/// Returns `saved.original` itself when the editor's content is the same as it was.
pub fn text_to_save(saved: &Saved, edited: &str, canonical: impl Fn(&str) -> String) -> String {
    if edited == saved.base {
        return saved.original.clone();
    }
    let reads_back = |text: &str| canonical(text) == edited;
    let moved = with_moves(&saved.original, &saved.base, edited);
    let pairs = moved
        .iter()
        .map(|(o, b)| (o.as_str(), b.as_str()))
        .chain([(saved.original.as_str(), saved.base.as_str())]);
    for (original, base) in pairs {
        for merge in [Granularity::Chars, Granularity::Lines] {
            let text = keep_untouched(original, base, edited, merge);
            if reads_back(&text) {
                return text;
            }
        }
    }
    edited.to_owned()
}

/// Most moves [`with_moves`] looks for in one save.
const MAX_MOVES: usize = 64;

/// Most line pairs [`find_move`] compares; past this a save keeps no moves.
const MAX_COMPARED: usize = 4_000_000;

/// `original` and `base` with the moves from `base` to `edited` made in them too, or `None` when
/// there are none. A move is a run of lines that `edited` dropped in one place and has, the same,
/// in another; its lines in `original` (which may differ from `base`, like a fence's language
/// tag) move with it. Blank lines alone, and a last line with no line break, are never moves.
pub fn with_moves(original: &str, base: &str, edited: &str) -> Option<(String, String)> {
    let mut o: Vec<String> = original.split_inclusive('\n').map(str::to_owned).collect();
    let mut b: Vec<String> = base.split_inclusive('\n').map(str::to_owned).collect();
    let e: Vec<String> = edited.split_inclusive('\n').map(str::to_owned).collect();
    // Where each line of `o` came from in the file.
    let file = o.clone();
    let mut from: Vec<usize> = (0..o.len()).collect();
    let mut any = false;
    for _ in 0..MAX_MOVES {
        let Some(m) = find_move(&o, &b, &e) else {
            break;
        };
        // The block as `edited` has it: the same lines but for list numbers, which the editor
        // counts again in the block's new place. `original` keeps its own numbers.
        let block_b: Vec<String> = e[m.edited.clone()].to_vec();
        b.drain(m.base.clone());
        let block_o: Vec<String> = o.drain(m.orig.clone()).collect();
        let block_from: Vec<usize> = from.drain(m.orig.clone()).collect();
        let n = block_b.len();
        let after = |at: usize, removed: &std::ops::Range<usize>| {
            if at >= removed.end { at - n } else { at }
        };
        let bi = after(m.base_to, &m.base);
        let oi = after(m.orig_to, &m.orig);
        b.splice(bi..bi, block_b);
        o.splice(oi..oi, block_o);
        from.splice(oi..oi, block_from);
        any = true;
    }
    if any {
        keep_list_starts(&file, &mut o, &from);
        // The editor counts every list from 1 wherever it now stands.
        number_from_one(&mut b);
    }
    any.then(|| (o.concat(), b.concat()))
}

/// The number and the byte range of its digits, when `line` is a numbered list item, with the
/// item's indent.
fn item_number(line: &str) -> Option<(usize, std::ops::Range<usize>, u64)> {
    let rest = line.trim_start_matches(' ');
    let indent = line.len() - rest.len();
    let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
    let after = rest.as_bytes().get(digits..digits + 2)?;
    if digits == 0 || !matches!(after[0], b'.' | b')') || after[1] != b' ' {
        return None;
    }
    let n = rest[..digits].parse().ok()?;
    Some((indent, indent..indent + digits, n))
}

/// Which of `lines` belong to a fenced code block (the fences included), by the editor's own
/// rules for where a fence opens and closes ([`Fence`]). A line that follows a hard-break
/// backslash continues the line before, so it never opens a fence. A fence the file never closes
/// runs to the end.
fn code_lines(lines: &[String]) -> Vec<bool> {
    let mut out = Vec::with_capacity(lines.len());
    let mut fence: Option<Fence> = None;
    let mut continues = false;
    for line in lines {
        let line = line.strip_suffix('\n').unwrap_or(line);
        let line = line.strip_suffix('\r').unwrap_or(line);
        if let Some(open) = fence {
            if open.closed_by(line) {
                fence = None;
            }
            out.push(true);
            continue;
        }
        if !continues && let Some((open, _)) = Fence::opened_by(line) {
            fence = Some(open);
            out.push(true);
            continue;
        }
        continues = line.bytes().rev().take_while(|&b| b == b'\\').count() % 2 == 1;
        out.push(false);
    }
    out
}

/// The numbered lists in `lines`: each the indices of its items, in order. An item at indent `k`
/// continues the list until a line that is blank, or not indented past `k`, and not another item
/// at `k`. Code-block lines are never items, and a code block ends every list, as in the editor,
/// so a `1.` inside code is never renumbered and a list split by code counts as two lists.
fn numbered_lists(lines: &[String]) -> Vec<Vec<usize>> {
    let code = code_lines(lines);
    let mut seen = vec![false; lines.len()];
    let mut out = Vec::new();
    for i in 0..lines.len() {
        if code[i] {
            continue;
        }
        let Some((k, _, _)) = item_number(&lines[i]) else {
            continue;
        };
        if seen[i] {
            continue;
        }
        let mut list = vec![i];
        seen[i] = true;
        for (j, l) in lines.iter().enumerate().skip(i + 1) {
            if code[j] {
                break;
            }
            match item_number(l) {
                Some((kj, _, _)) if kj == k => {
                    list.push(j);
                    seen[j] = true;
                }
                _ => {
                    let indent = l.len() - l.trim_start_matches(' ').len();
                    if l.trim().is_empty() || indent <= k {
                        break;
                    }
                }
            }
        }
        out.push(list);
    }
    out
}

fn set_number(line: &mut String, n: u64) {
    if let Some((_, digits, _)) = item_number(line) {
        line.replace_range(digits, &n.to_string());
    }
}

/// After moves, each numbered list of the file starts at its own number again. A list's place is
/// the heading above it; the list now under that heading holding most of its items is the list
/// that stayed, and when its first item isn't the list's old first item, that item takes the
/// list's starting number. A first item that moved elsewhere keeps its own number. `file` is the
/// file before the moves, and `from` gives each line of `o` its line there.
fn keep_list_starts(file: &[String], o: &mut [String], from: &[usize]) {
    // A `#` line inside code (a shell comment, say) is no heading.
    let heading_above = |lines: &[String], code: &[bool], i: usize| {
        (0..=i)
            .rev()
            .find(|&j| !code[j] && lines[j].trim_start().starts_with('#'))
            .map(|j| written(&lines[j]))
    };
    let (file_code, o_code) = (code_lines(file), code_lines(o));
    let now = numbered_lists(o);
    for list in numbered_lists(file) {
        let Some((_, _, start)) = item_number(&file[list[0]]) else {
            continue;
        };
        let place = heading_above(file, &file_code, list[0]);
        let mut best: Option<(usize, &Vec<usize>)> = None;
        let mut tie = false;
        for l in &now {
            let count = l.iter().filter(|&&i| list.contains(&from[i])).count();
            if count == 0 || heading_above(o, &o_code, l[0]) != place {
                continue;
            }
            match best {
                Some((c, _)) if c > count => {}
                Some((c, _)) if c == count => tie = true,
                _ => {
                    best = Some((count, l));
                    tie = false;
                }
            }
        }
        if let Some((_, l)) = best
            && !tie
            && from[l[0]] != list[0]
        {
            set_number(&mut o[l[0]], start);
        }
    }
}

/// Numbers every list in `b` 1, 2, 3, as the editor writes it.
fn number_from_one(b: &mut [String]) {
    for list in numbered_lists(b) {
        for (n, &i) in list.iter().enumerate() {
            set_number(&mut b[i], n as u64 + 1);
        }
    }
}

struct Move {
    /// The lines in `base`, in `edited` and in `original`.
    base: std::ops::Range<usize>,
    edited: std::ops::Range<usize>,
    orig: std::ops::Range<usize>,
    /// Where they go, as indices before the lines are taken out.
    base_to: usize,
    orig_to: usize,
}

/// For each line of `b`, the line of `o` it stands for: matched by a diff, or paired one to one
/// inside a changed region of the same length (a fence that lost its language tag).
fn line_map(b: &[String], o: &[String]) -> Vec<Option<usize>> {
    let mut map = vec![None; b.len()];
    // Compared as the editor would write them, so a fence with its language tag still lines up
    // with the bare fence the editor wrote, not with some other fence nearby.
    let kb: Vec<_> = b.iter().map(|l| written(l)).collect();
    let ko: Vec<_> = o.iter().map(|l| written(l)).collect();
    let mut pairs = common(&kb, &ko);
    pairs.push((b.len(), o.len()));
    let (mut pb, mut po) = (0usize, 0usize);
    for (nb, no) in pairs {
        if nb - pb == no - po {
            for k in 0..nb - pb {
                map[pb + k] = Some(po + k);
            }
        }
        if nb < b.len() {
            map[nb] = Some(no);
        }
        (pb, po) = (nb + 1, no + 1);
    }
    map
}

/// Maximal runs of indices where `unmatched` holds.
fn runs(len: usize, unmatched: impl Fn(usize) -> bool) -> Vec<std::ops::Range<usize>> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < len {
        if unmatched(i) {
            let s = i;
            while i < len && unmatched(i) {
                i += 1;
            }
            out.push(s..i);
        } else {
            i += 1;
        }
    }
    out
}

/// The first move from `b` to `e`, with where its lines are in `o`.
fn find_move(o: &[String], b: &[String], e: &[String]) -> Option<Move> {
    // Lines that differ only in their list number are the same line: the editor numbers a list
    // again when an item leaves it, so the items that stay haven't moved.
    let keys = |x: &[String]| {
        x.iter()
            .map(|l| unnumbered(l).into_owned())
            .collect::<Vec<_>>()
    };
    let mut in_e = matched(&keys(b), &keys(e));
    // A blank line or a bare fence that the diff matched on its own, away from its neighbours,
    // says nothing about where its block went: count it as dropped and added, so a moved code
    // block is one run with its fences.
    let weak = |l: &str| {
        let w = written(l);
        let w = w.trim();
        w.is_empty() || w == "```" || w == "~~~"
    };
    let near = |m: &[Option<usize>], i: usize, j: usize| {
        let at = |i: Option<usize>, j: Option<usize>| match (i, j) {
            (Some(i), Some(j)) => m.get(i).copied().flatten() == Some(j) && !weak(&b[i]),
            _ => false,
        };
        at(i.checked_sub(1), j.checked_sub(1)) || at(Some(i + 1), Some(j + 1))
    };
    for i in 0..b.len() {
        if let Some(j) = in_e[i]
            && weak(&b[i])
            && !near(&in_e, i, j)
        {
            in_e[i] = None;
        }
    }
    let mut of_e = vec![None; e.len()];
    for (i, j) in in_e.iter().enumerate() {
        if let Some(j) = j {
            of_e[*j] = Some(i);
        }
    }
    let omap = line_map(b, o);
    let deleted = runs(b.len(), |i| in_e[i].is_none());
    let inserted = runs(e.len(), |j| of_e[j].is_none());
    let usable = |lines: &[String]| {
        !lines.is_empty()
            && lines.iter().all(|l| l.ends_with('\n'))
            && lines.iter().any(|l| !l.trim().is_empty())
            // Whole code blocks only: half a fence moved would swap one block's tag with another's.
            && lines
                .iter()
                .filter(|l| {
                    let w = written(l);
                    let w = w.trim_start();
                    w.starts_with("```") || w.starts_with("~~~")
                })
                .count()
                % 2
                == 0
    };
    // Comparing every dropped line with every added one: not for huge rewrites of huge notes.
    if b.len().saturating_mul(e.len()) > MAX_COMPARED {
        return None;
    }
    let kb: Vec<_> = b.iter().map(|l| unnumbered(l)).collect();
    let ke: Vec<_> = e.iter().map(|l| unnumbered(l)).collect();
    // Every pair of a dropped run and an added run, with the longest block of lines they share,
    // longest first: a column that moved and lost a card in the same edit is still one move.
    let mut found: Vec<(usize, usize, usize)> = Vec::new();
    for ins in &inserted {
        for del in &deleted {
            let mut best = (0, 0, 0);
            let mut prev = vec![0usize; del.len() + 1];
            for j in ins.clone() {
                let mut cur = vec![0usize; del.len() + 1];
                for (d, i) in del.clone().enumerate() {
                    if ke[j] == kb[i] {
                        cur[d + 1] = prev[d] + 1;
                        if cur[d + 1] > best.2 {
                            best = (i + 1 - cur[d + 1], j + 1 - cur[d + 1], cur[d + 1]);
                        }
                    }
                }
                prev = cur;
            }
            if best.2 > 0 {
                found.push(best);
            }
        }
    }
    found.sort_by_key(|x| std::cmp::Reverse(x.2));
    for (bu, es, n) in found {
        if !usable(&b[bu..bu + n]) {
            continue;
        }
        // Its lines in the file: one each, in a row.
        let Some(ou) = omap[bu] else {
            continue;
        };
        if (0..n).any(|k| omap[bu + k] != Some(ou + k)) || ou + n > o.len() {
            continue;
        }
        // Where it goes: after the last line before it in `edited` that `base` has too.
        let (base_to, orig_to) = match (0..es).rev().find_map(|j| of_e[j]) {
            Some(q) => match omap[q] {
                Some(oq) => (q + 1, oq + 1),
                None => continue,
            },
            None => (0, 0),
        };
        if base_to >= bu && base_to <= bu + n {
            continue; // Already there.
        }
        return Some(Move {
            base: bu..bu + n,
            edited: es..es + n,
            orig: ou..ou + n,
            base_to,
            orig_to,
        });
    }
    None
}

/// `line` with a numbered item's number left out, so an item renumbered in its new place still
/// matches itself: `"  3. x"` and `"  1. x"` are both `"  #. x"`.
fn unnumbered(line: &str) -> std::borrow::Cow<'_, str> {
    let rest = line.trim_start();
    let indent = line.len() - rest.len();
    let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
    if digits > 0 && matches!(rest.as_bytes().get(digits), Some(b'.' | b')')) {
        format!("{}#{}", &line[..indent], &rest[digits..]).into()
    } else {
        line.into()
    }
}

/// `line` roughly as the editor writes it back, for lining up the file with the editor's
/// Markdown: no list number, a fence without its language tag, `-` for any bullet, and no
/// escaping backslash at the start.
fn written(line: &str) -> String {
    let l = unnumbered(line);
    let rest = l.trim_start();
    let indent = &l[..l.len() - rest.len()];
    let rest = rest.strip_prefix('\\').unwrap_or(rest);
    if let Some(f) = ["```", "~~~"].into_iter().find(|f| rest.starts_with(f)) {
        return format!("{indent}{f}");
    }
    match rest.strip_prefix("* ").or_else(|| rest.strip_prefix("+ ")) {
        Some(item) => format!("{indent}- {item}"),
        None => format!("{indent}{rest}"),
    }
}

/// How finely [`keep_untouched`] merges a line both sides changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Granularity {
    /// Merge such lines character by character.
    Chars,
    /// Take such lines from `edited` whole.
    Lines,
}

/// Applies the change from `base` to `edited` onto `original` (see the module docs).
pub fn keep_untouched(original: &str, base: &str, edited: &str, g: Granularity) -> String {
    let o: Vec<&str> = original.split_inclusive('\n').collect();
    let b: Vec<&str> = base.split_inclusive('\n').collect();
    let e: Vec<&str> = edited.split_inclusive('\n').collect();
    let line = |l: &&str| (*l).to_owned();
    merge3(&b, &o, &e, line, &mut |base, orig, ed| {
        let joined = |s: &[&str]| s.concat();
        match g {
            Granularity::Lines => ed.iter().map(|l| (*l).to_owned()).collect::<Vec<_>>(),
            Granularity::Chars => {
                let (bs, os, es) = (joined(base), joined(orig), joined(ed));
                let small = [&bs, &os, &es]
                    .iter()
                    .all(|s| s.chars().count() <= MAX_CHAR_MERGE);
                if !small {
                    return ed.iter().map(|l| (*l).to_owned()).collect();
                }
                let bc: Vec<char> = bs.chars().collect();
                let oc: Vec<char> = os.chars().collect();
                let ec: Vec<char> = es.chars().collect();
                let merged = merge3(&bc, &oc, &ec, |c| *c, &mut |base, orig, ed| {
                    if base.is_empty() {
                        // Both sides added text at the same point: the user's text first, then
                        // what the file had there (a code fence's ``` gains a ` and keeps its
                        // language tag after it).
                        ed.iter().chain(orig).copied().collect()
                    } else if !orig.is_empty() && ed.len() > base.len() && ed.ends_with(base) {
                        // The user typed just before what the file changed: both stay.
                        ed[..ed.len() - base.len()]
                            .iter()
                            .chain(orig)
                            .copied()
                            .collect()
                    } else {
                        ed.to_vec()
                    }
                });
                vec![merged.into_iter().collect()]
            }
        }
    })
    .concat()
}

/// What a merge does with a region both sides changed: `(base, a, c)` in, the merged items out.
type Resolve<'f, T, U> = &'f mut dyn FnMut(&[T], &[T], &[T]) -> Vec<U>;

/// Three-way merge of sequences: `a` and `c` are two edits of `base`. Regions only one side
/// changed take that side; regions both changed go to `conflict`. `own` turns a kept item into
/// an output item.
fn merge3<T: PartialEq, U>(
    base: &[T],
    a: &[T],
    c: &[T],
    own: fn(&T) -> U,
    conflict: Resolve<'_, T, U>,
) -> Vec<U> {
    let mut out = Vec::new();
    for part in walk3(base, a, c) {
        match part {
            Part::Same(r) => out.extend(base[r].iter().map(own)),
            Part::Changed {
                base: rb,
                a: ra,
                c: rc,
            } => {
                let (pb, pa, pc) = (&base[rb], &a[ra], &c[rc]);
                if pa == pb {
                    out.extend(pc.iter().map(own));
                } else if pc == pb || pa == pc {
                    out.extend(pa.iter().map(own));
                } else {
                    out.extend(conflict(pb, pa, pc));
                }
            }
        }
    }
    out
}

enum Part {
    /// The same in all three; a range of `base`.
    Same(std::ops::Range<usize>),
    /// A region where `a` or `c` (or both) differ from `base`.
    Changed {
        base: std::ops::Range<usize>,
        a: std::ops::Range<usize>,
        c: std::ops::Range<usize>,
    },
}

/// Splits three sequences into regions that are the same in all three and regions between them.
fn walk3<T: PartialEq>(base: &[T], a: &[T], c: &[T]) -> Vec<Part> {
    let in_a = matched(base, a);
    let in_c = matched(base, c);
    let (mut ib, mut ia, mut ic) = (0, 0, 0);
    let mut parts = Vec::new();
    loop {
        // The run the three share from here.
        let mut k = 0;
        while ib + k < base.len() && in_a[ib + k] == Some(ia + k) && in_c[ib + k] == Some(ic + k) {
            k += 1;
        }
        if k > 0 {
            parts.push(Part::Same(ib..ib + k));
            ib += k;
            ia += k;
            ic += k;
        }
        if ib >= base.len() && ia >= a.len() && ic >= c.len() {
            break;
        }
        // The next place the three line up again, or the ends.
        let next = (ib..base.len()).find_map(|j| match (in_a[j], in_c[j]) {
            (Some(x), Some(y)) if x >= ia && y >= ic => Some((j, x, y)),
            _ => None,
        });
        let (jb, ja, jc) = next.unwrap_or((base.len(), a.len(), c.len()));
        parts.push(Part::Changed {
            base: ib..jb,
            a: ia..ja,
            c: ic..jc,
        });
        (ib, ia, ic) = (jb, ja, jc);
    }
    parts
}

/// For each item of `x`, the index of the item of `y` it lines up with in a diff, if any.
fn matched<T: PartialEq>(x: &[T], y: &[T]) -> Vec<Option<usize>> {
    let mut out = vec![None; x.len()];
    for (i, j) in common(x, y) {
        out[i] = Some(j);
    }
    out
}

/// Pairs `(i, j)` with `x[i] == y[j]`, increasing in both: a longest common subsequence, found
/// with Myers' diff after trimming the common start and end. Past [`MAX_EDITS`] the middle is
/// left unmatched.
fn common<T: PartialEq>(x: &[T], y: &[T]) -> Vec<(usize, usize)> {
    let mut pre = 0;
    while pre < x.len() && pre < y.len() && x[pre] == y[pre] {
        pre += 1;
    }
    let mut suf = 0;
    while suf < x.len() - pre && suf < y.len() - pre && x[x.len() - 1 - suf] == y[y.len() - 1 - suf]
    {
        suf += 1;
    }
    let mut out: Vec<(usize, usize)> = (0..pre).map(|i| (i, i)).collect();
    let (xm, ym) = (&x[pre..x.len() - suf], &y[pre..y.len() - suf]);
    if let Some(mid) = myers(xm, ym, MAX_EDITS) {
        out.extend(mid.into_iter().map(|(i, j)| (i + pre, j + pre)));
    }
    out.extend((0..suf).map(|k| (x.len() - suf + k, y.len() - suf + k)));
    out
}

/// Myers' O(ND) diff. `None` when more than `max_d` insertions and deletions are needed.
fn myers<T: PartialEq>(x: &[T], y: &[T], max_d: usize) -> Option<Vec<(usize, usize)>> {
    let (n, m) = (x.len() as isize, y.len() as isize);
    if n == 0 || m == 0 {
        return Some(Vec::new());
    }
    let max = ((n + m) as usize).min(max_d) as isize;
    let off = max + 1;
    let mut v = vec![0isize; (2 * max + 3) as usize];
    let mut trace: Vec<Vec<isize>> = Vec::new();
    let at = |k: isize| (k + off) as usize;
    for d in 0..=max {
        trace.push(v.clone());
        let mut k = -d;
        while k <= d {
            let mut px = if k == -d || (k != d && v[at(k - 1)] < v[at(k + 1)]) {
                v[at(k + 1)]
            } else {
                v[at(k - 1)] + 1
            };
            let mut py = px - k;
            while px < n && py < m && x[px as usize] == y[py as usize] {
                px += 1;
                py += 1;
            }
            v[at(k)] = px;
            if px >= n && py >= m {
                return Some(backtrack(x, y, &trace, d, off));
            }
            k += 2;
        }
    }
    None
}

fn backtrack<T: PartialEq>(
    x: &[T],
    y: &[T],
    trace: &[Vec<isize>],
    d_end: isize,
    off: isize,
) -> Vec<(usize, usize)> {
    let at = |k: isize| (k + off) as usize;
    let (mut px, mut py) = (x.len() as isize, y.len() as isize);
    let mut out = Vec::new();
    for d in (0..=d_end).rev() {
        let v = &trace[d as usize];
        let k = px - py;
        let prev_k = if k == -d || (k != d && v[at(k - 1)] < v[at(k + 1)]) {
            k + 1
        } else {
            k - 1
        };
        let prev_x = v[at(prev_k)];
        let prev_y = prev_x - prev_k;
        while px > prev_x && py > prev_y {
            px -= 1;
            py -= 1;
            out.push((px as usize, py as usize));
        }
        if d > 0 {
            px = prev_x;
            py = prev_y;
        }
    }
    out.reverse();
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lcs_len(a: &str, b: &str) -> usize {
        let a: Vec<char> = a.chars().collect();
        let b: Vec<char> = b.chars().collect();
        let pairs = common(&a, &b);
        for w in pairs.windows(2) {
            assert!(w[0].0 < w[1].0 && w[0].1 < w[1].1, "increasing");
        }
        for &(i, j) in &pairs {
            assert_eq!(a[i], b[j]);
        }
        pairs.len()
    }

    #[test]
    fn diff_finds_a_longest_common_subsequence() {
        assert_eq!(lcs_len("abcabba", "cbabac"), 4);
        assert_eq!(lcs_len("", "abc"), 0);
        assert_eq!(lcs_len("abc", "abc"), 3);
        assert_eq!(lcs_len("kitten", "sitting"), 4);
        assert_eq!(lcs_len("xaxbxc", "abc"), 3);
    }

    #[test]
    fn a_diff_past_the_limit_is_coarser_but_still_valid() {
        let a: Vec<u32> = (0..5000).collect();
        let b: Vec<u32> = (0..5000).rev().collect();
        // Nothing in common but the middle: Myers gives up and leaves it unmatched.
        let pairs = common(&a, &b);
        assert!(pairs.len() <= 1);
    }

    fn merge(o: &str, b: &str, e: &str) -> String {
        keep_untouched(o, b, e, Granularity::Chars)
    }

    #[test]
    fn untouched_lines_come_from_the_file() {
        let o = "```rust\nfn main() {}\n```\n\n3. a\n4. b\n";
        let b = "```\nfn main() {}\n```\n\n1. a\n2. b\n";
        let e = "```\nfn main() {}\n```\n\n1. a\n2. b\nnew line\n";
        assert_eq!(merge(o, b, e), format!("{o}new line\n"));
    }

    #[test]
    fn typing_in_a_line_keeps_what_the_file_had_in_it() {
        let o = "3. apples\n4. pears\n";
        let b = "1. apples\n2. pears\n";
        let e = "1. green apples\n2. pears\n";
        assert_eq!(merge(o, b, e), "3. green apples\n4. pears\n");
    }

    #[test]
    fn a_longer_fence_keeps_its_language_tag() {
        let o = "```rust\nx\n```\n";
        let b = "```\nx\n```\n";
        let e = "````\nx\n```\n````\n";
        assert_eq!(merge(o, b, e), "````rust\nx\n```\n````\n");
    }

    #[test]
    fn line_granularity_takes_changed_lines_whole() {
        let o = "Title\n3. apples\nmiddle\n4. pears\n";
        let b = "Title\n1. apples\nmiddle\n2. pears\n";
        let e = "Title\n1. green apples\nmiddle\n2. pears\n";
        assert_eq!(
            keep_untouched(o, b, e, Granularity::Lines),
            "Title\n1. green apples\nmiddle\n4. pears\n"
        );
    }

    #[test]
    fn deleting_lines_deletes_them_from_the_file() {
        let o = "* one\n* two\n* three\n";
        let b = "- one\n- two\n- three\n";
        let e = "- one\n- three\n";
        assert_eq!(merge(o, b, e), "* one\n* three\n");
    }

    #[test]
    fn the_same_text_saves_the_file_as_it_was() {
        let saved = Saved {
            original: "*  x*\n".into(),
            base: "*x*\n".into(),
        };
        let text = text_to_save(&saved, "*x*\n", |_| unreachable!("no merge needed"));
        assert_eq!(text, saved.original);
    }

    fn canonical(md: &str) -> String {
        crate::editor::Editor::from_markdown(md).to_markdown()
    }

    fn save(original: &str, edited: &str) -> String {
        text_to_save(&Saved::new(original.into(), canonical), edited, canonical)
    }

    fn lines(text: &str) -> Vec<String> {
        text.split_inclusive('\n').map(str::to_owned).collect()
    }

    #[test]
    fn code_lines_follow_the_editors_fences() {
        let text = "1. a\n   ```sh\n2. in code\n   ```\n````\n```\n````\n    ```\nx\\\n```\n~~~\nopen to the end\n";
        let want = [
            false, true, true, true, // a fence up to 3 spaces in
            true, true, true,  // a shorter fence inside doesn't close a longer one
            false, // 4 spaces in is no fence
            false, false, // after a hard-break backslash, ``` continues the line
            true, true, // a fence never closed runs to the end
        ];
        assert_eq!(code_lines(&lines(text)), want);
        // The editor reads the same lines as code.
        let doc = crate::editor::markdown::markdown_to_doc(text);
        let code = doc
            .blocks
            .iter()
            .filter(|b| **b == rune::Block::Code)
            .count();
        assert_eq!(code, 3, "in code, ```, open to the end");
    }

    #[test]
    fn numbers_inside_code_are_never_list_items() {
        // `3. x` moves from one code block to another; the code left behind keeps `4. y` as is.
        let o = "T\n## A\n```text\n3. x\n4. y\n```\n## B\n```\nz\n```\n";
        let edited = "T\n## A\n```\n4. y\n```\n## B\n```\nz\n3. x\n```\n";
        assert_eq!(canonical(edited), edited);
        let (moved_o, moved_b) = with_moves(o, &canonical(o), edited).expect("a move");
        assert_eq!(
            moved_o,
            "T\n## A\n```text\n4. y\n```\n## B\n```\nz\n3. x\n```\n"
        );
        assert_eq!(moved_b, edited);
        assert_eq!(
            save(o, edited),
            "T\n## A\n```text\n4. y\n```\n## B\n```\nz\n3. x\n```\n"
        );
    }

    #[test]
    fn a_code_block_ends_the_list_before_it() {
        // The editor reads `7. b` as a new list after the code block, so moving `3. a` away
        // leaves `7. b` as it was instead of giving it the 3.
        let o = "T\n## A\n3. a\n   ```sh\n   cmd\n   ```\n7. b\n## B\n- x\n";
        let base = canonical(o);
        assert_eq!(base, "T\n## A\n1. a\n```\n   cmd\n```\n1. b\n## B\n- x\n");
        let edited = "T\n## A\n```\n   cmd\n```\n1. b\n## B\n- x\n1. a\n";
        assert_eq!(canonical(edited), edited);
        let saved = save(o, edited);
        assert_eq!(
            saved,
            "T\n## A\n   ```sh\n   cmd\n   ```\n7. b\n## B\n- x\n3. a\n"
        );
        assert_eq!(canonical(&saved), edited);
    }

    #[test]
    fn a_heading_inside_code_is_no_place_for_a_list() {
        // B holds a Markdown sample with a `## A` line. Moving `3. a` under B still leaves A's
        // list starting at 3.
        let o = "T\n## A\n3. a\n4. b\n## B\n```md\n## A\n```\n- x\n";
        let edited = "T\n## A\n1. b\n## B\n```\n## A\n```\n- x\n1. a\n";
        assert_eq!(canonical(edited), edited);
        let saved = save(o, edited);
        assert_eq!(saved, "T\n## A\n3. b\n## B\n```md\n## A\n```\n- x\n3. a\n");
        assert_eq!(canonical(&saved), edited);
    }

    #[test]
    fn a_moved_card_keeps_its_code_fence_language() {
        let o = "T\n## A\n- run this\n```rust\nfn main() {}\n```\n- other\n## B\n- b\n";
        let base = canonical(o);
        assert!(
            base.contains("```\nfn main"),
            "the editor drops the tag: {base}"
        );
        // The card and its block moved under B.
        let edited = "T\n## A\n- other\n## B\n- b\n- run this\n```\nfn main() {}\n```\n";
        assert_eq!(canonical(edited), edited);
        assert_eq!(
            save(o, edited),
            "T\n## A\n- other\n## B\n- b\n- run this\n```rust\nfn main() {}\n```\n"
        );
    }

    #[test]
    fn a_moved_numbered_item_keeps_its_number() {
        let o = "T\n## A\n3. three\n4. four\n## B\n";
        let base = canonical(o);
        let edited = base.replace("1. three\n", "").replace("2. four", "1. four") + "1. three\n";
        assert_eq!(canonical(&edited), edited, "{edited}");
        let saved = save(o, &edited);
        assert!(saved.ends_with("## B\n3. three\n"), "{saved}");
        assert!(saved.contains("## A\n"), "{saved}");
        assert_eq!(
            canonical(&saved),
            edited,
            "reads back as the editor shows it"
        );
    }

    #[test]
    fn a_moved_item_the_editor_renumbers_keeps_its_number() {
        let o = "T\n## A\n3. three\n4. four\n## B\n- b\n";
        let edited = "T\n## A\n1. three\n## B\n- b\n1. four\n";
        assert_eq!(canonical(edited), edited);
        let saved = save(o, edited);
        assert_eq!(saved, "T\n## A\n3. three\n## B\n- b\n4. four\n");
    }

    #[test]
    fn a_line_typed_just_above_a_renumbered_item_keeps_its_number() {
        let o = "T\n- x\n3. b\n";
        let e = "T\n- x\n- new\n1. b\n";
        assert_eq!(canonical(e), e);
        assert_eq!(save(o, e), "T\n- x\n- new\n3. b\n");
    }

    #[test]
    fn moving_a_lists_first_item_keeps_the_lists_start() {
        for (start, rest) in [("1", "2. b\n3. c"), ("3", "4. b\n5. c")] {
            let first = format!("{start}. a");
            let o = format!("T\n## A\n{first}\n{rest}\n## B\n- x\n");
            let edited = "T\n## A\n1. b\n2. c\n## B\n- x\n1. a\n";
            assert_eq!(canonical(edited), edited);
            let saved = save(&o, edited);
            assert!(
                saved.starts_with(&format!("T\n## A\n{start}. b\n")),
                "the list still starts at {start}: {saved}"
            );
            assert!(saved.ends_with(&format!("- x\n{first}\n")), "{saved}");
            assert_eq!(canonical(&saved), edited);
        }
    }

    #[test]
    fn a_two_item_list_and_a_first_item_moved_down_its_own_list() {
        let o = "T\n## A\n5. a\n6. b\n## B\n- x\n";
        let edited = "T\n## A\n1. b\n## B\n- x\n1. a\n";
        assert_eq!(save(o, edited), "T\n## A\n5. b\n## B\n- x\n5. a\n");
        let edited = "T\n## A\n1. b\n2. a\n## B\n- x\n";
        let saved = save(o, edited);
        assert!(saved.starts_with("T\n## A\n5. b\n"), "{saved}");
        assert_eq!(canonical(&saved), edited);
    }

    #[test]
    fn moving_a_later_item_leaves_the_lists_start_alone() {
        let o = "T\n## A\n3. a\n4. b\n5. c\n## B\n- x\n";
        let edited = "T\n## A\n1. a\n2. c\n## B\n- x\n1. b\n";
        let saved = save(o, edited);
        assert!(saved.starts_with("T\n## A\n3. a\n"), "{saved}");
        assert_eq!(canonical(&saved), edited);
    }

    #[test]
    fn several_moves_and_an_edit_in_one_save() {
        let o = "T\n## A\n* a\n* b\n```py\nx\n```\n## B\n* c\n";
        let edited = "T\n## A\n- c\n## B\n- b\n```\nx\n```\n- a changed\n";
        assert_eq!(canonical(edited), edited);
        assert_eq!(
            save(o, edited),
            "T\n## A\n* c\n## B\n* b\n```py\nx\n```\n- a changed\n"
        );
    }

    #[test]
    fn no_move_no_change() {
        assert_eq!(with_moves("a\nb\n", "a\nb\n", "a\nb\nc\n"), None);
        assert_eq!(
            with_moves("a\n\nb\n", "a\n\nb\n", "a\nb\n\n"),
            None,
            "blank lines alone"
        );
    }

    #[test]
    fn a_merge_that_reads_back_differently_falls_back_to_the_editor_text() {
        let saved = Saved {
            original: "A\n".into(),
            base: "a\n".into(),
        };
        // A round trip that only accepts the editor's own text.
        let text = text_to_save(&saved, "a\nb\n", |t| {
            if t == "a\nb\n" { t.into() } else { "?".into() }
        });
        assert_eq!(text, "a\nb\n");
    }
}
