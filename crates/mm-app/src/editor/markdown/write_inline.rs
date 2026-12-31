//! Writing one line's text and marks as inline Markdown: which delimiters or tags each mark
//! gets, checking that the result reads back as the same text and marks, code spans, pills, and
//! backslash escapes for text that would read as syntax.

use rune::{Block, Mark, MarkRange};

use super::read_inline::{TAGS, parse_inline, tag_at};
use super::{Doc, normalize_marks, ui_body, ui_fence};
use crate::editor::{media, table};

/// Mark kinds the writer knows, in nesting order (outermost first).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum M {
    Bold,
    Italic,
    Code,
    Strike,
    Underline,
}

/// Every kind, for the writer's loop.
const KINDS: [M; 5] = [M::Underline, M::Bold, M::Italic, M::Strike, M::Code];

/// How the writer spells marks. The first mode is the plain one; the others are tried, in
/// order, when a line doesn't read back (see [`write_inline_checked`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Mode {
    /// Strikethrough as `<s>…</s>`, which needs no flanking, in place of `~~`.
    strike_tag: bool,
    tags: Tags,
}

/// Where tags (`<u>`, and `<s>` in a `strike_tag` mode) go among the emphasis delimiters.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tags {
    /// Nested with them, like any mark: `**This is <u>very</u> important**`.
    Nested,
    /// Opening outside whatever is open: `**a**<u>**b**</u>c`, as `**` can't close between a
    /// tag and a letter.
    Out,
    /// Apart from them: emphasis matches across raw HTML, so a tag opens and closes where its
    /// mark starts and ends, crossing `**` (`<s>a **b</s> c**`). `Inner` puts the tags next to
    /// the text, `Outer` outside the delimiters.
    Inner,
    Outer,
}

const MODES: [Mode; 8] = {
    let t = [Tags::Nested, Tags::Out, Tags::Inner, Tags::Outer];
    let mut out = [Mode {
        strike_tag: false,
        tags: Tags::Nested,
    }; 8];
    let mut i = 0;
    while i < 8 {
        out[i] = Mode {
            strike_tag: i % 2 == 1,
            tags: t[i / 2],
        };
        i += 1;
    }
    out
};

impl M {
    /// Written as an HTML tag in `mode`.
    fn is_tag(self, mode: Mode) -> bool {
        self == M::Underline || (self == M::Strike && mode.strike_tag)
    }

    /// Outermost first when two cover the same text: tags, then bold, italic, `~~` and code.
    fn rank(self, mode: Mode) -> usize {
        match self {
            M::Underline => 0,
            M::Strike if mode.strike_tag => 1,
            M::Bold => 2,
            M::Italic => 3,
            M::Strike => 4,
            M::Code => 5,
        }
    }

    fn open(self, mode: Mode) -> &'static str {
        match self {
            M::Bold => "**",
            M::Italic => "*",
            M::Strike if mode.strike_tag => "<s>",
            M::Strike => "~~",
            M::Underline => "<u>",
            M::Code => "",
        }
    }

    fn close(self, mode: Mode) -> &'static str {
        match self {
            M::Underline => "</u>",
            M::Strike if mode.strike_tag => "</s>",
            other => other.open(mode),
        }
    }
}

fn kind(m: &Mark) -> Option<M> {
    match m {
        Mark::Bold => Some(M::Bold),
        Mark::Italic => Some(M::Italic),
        Mark::Code => Some(M::Code),
        Mark::Strike => Some(M::Strike),
        Mark::Underline => Some(M::Underline),
        _ => None,
    }
}

/// Most marks in one cluster that [`write_inline_checked`] tries one by one; a bigger cluster
/// that can't be written loses its marks, as each try writes the whole cluster.
const MAX_CLUSTER: usize = 256;

/// [`write_inline`], read back. When the Markdown wouldn't read back as the line's text and
/// marks (emphasis that CommonMark can't open or close where it sits), the other [`MODES`] are
/// tried: `~~` as `<s>` (`<s>**重要**</s>的`), then tags outside the emphasis
/// (`**a**<u>**b**</u>c`), then tags apart from it. What still can't be written (`**a`b`**c`)
/// is left out, so the file never gets delimiters that come back as text, and only that is
/// left out: the line's marks are taken in clusters (marks that overlap or sit next to each
/// other), each checked on its own. In a cluster that can't be written, its marks join one at
/// a time (code, bold, italic, underline, then strikethrough) and each stays only if the
/// cluster can still be written. Every cluster is checked with only its own marks, so a line
/// with hundreds of them still saves at once.
pub(super) fn write_inline_checked(
    doc: &Doc,
    ls: usize,
    le: usize,
    pill: &dyn Fn(&str, &str) -> Option<String>,
) -> String {
    // The line on its own, so the tries below copy a line, not the note.
    let line = Doc {
        text: doc.text[ls..le].to_owned(),
        marks: doc
            .marks
            .iter()
            .filter_map(|m| {
                let (s, e) = (m.start.max(ls), m.end.min(le));
                (s < e).then(|| MarkRange::new(s - ls..e - ls, m.mark.clone()))
            })
            .collect(),
        blocks: vec![Block::Paragraph],
        soft_breaks: Vec::new(),
    };
    let len = line.text.len();
    let write_in = |d: &Doc, mode: Mode| {
        let mut body = String::new();
        write_inline(&mut body, d, 0, len, pill, mode);
        reads_back(&body, d, 0, len).then_some(body)
    };
    // The plain way first; the other modes are tried cluster by cluster below, which finds a
    // line that reads back whole in another mode too.
    let mut first = String::new();
    write_inline(&mut first, &line, 0, len, pill, MODES[0]);
    if reads_back(&first, &line, 0, len) {
        return first;
    }

    let with = |keep: &[usize]| {
        let mut kept = vec![false; line.marks.len()];
        for &i in keep {
            kept[i] = true;
        }
        Doc {
            marks: line
                .marks
                .iter()
                .enumerate()
                .filter(|(i, m)| kind(&m.mark).is_none() || kept[*i])
                .map(|(_, m)| m.clone())
                .collect(),
            ..line.clone()
        }
    };
    let pills: Vec<(usize, usize)> = line
        .marks
        .iter()
        .filter(|m| m.mark.pill_id().is_some())
        .map(|m| (m.start, m.end))
        .collect();
    // Only the part of the line `marks` sit on, with a character either side (all that decides
    // whether a delimiter can open or close) and any pill it touches whole.
    let span = |marks: &[usize]| {
        let t = &line.text;
        let (mut a, mut b) = marks.iter().fold((len, 0), |(a, b), &i| {
            (a.min(line.marks[i].start), b.max(line.marks[i].end))
        });
        a = t[..a].char_indices().next_back().map_or(0, |(i, _)| i);
        b = t[b..].chars().next().map_or(b, |c| b + c.len_utf8());
        for &(s, e) in &pills {
            if s < b && a < e {
                a = a.min(s);
                b = b.max(e);
            }
        }
        let shift = |m: &MarkRange| MarkRange::new(m.start - a..m.end - a, m.mark.clone());
        Doc {
            text: t[a..b].to_owned(),
            marks: marks
                .iter()
                .map(|&i| shift(&line.marks[i]))
                .chain(
                    line.marks
                        .iter()
                        .filter(|m| m.mark.pill_id().is_some() && a <= m.start && m.end <= b)
                        .map(shift),
                )
                .collect(),
            blocks: vec![Block::Paragraph],
            soft_breaks: Vec::new(),
        }
    };
    let fits = |marks: &[usize], mode: Mode, local: bool| {
        if marks.is_empty() {
            return true;
        }
        if !local {
            return write_in(&with(marks), mode).is_some();
        }
        let d = span(marks);
        let n = d.text.len();
        let mut body = String::new();
        write_inline(&mut body, &d, 0, n, pill, mode);
        reads_back(&body, &d, 0, n)
    };
    // Clusters: style marks that overlap or touch, or have one character between them.
    let mut style: Vec<usize> = (0..line.marks.len())
        .filter(|&i| kind(&line.marks[i].mark).is_some())
        .collect();
    style.sort_by_key(|&i| (line.marks[i].start, line.marks[i].end));
    let mut clusters: Vec<Vec<usize>> = Vec::new();
    let mut reach = 0;
    for i in style {
        let m = &line.marks[i];
        match clusters.last_mut() {
            Some(c) if m.start <= reach + 1 => {
                c.push(i);
                reach = reach.max(m.end);
            }
            _ => {
                clusters.push(vec![i]);
                reach = m.end;
            }
        }
    }
    // Which marks a cluster keeps first: code, bold, italic, underline, then strikethrough.
    let order = |i: &usize| {
        [M::Code, M::Bold, M::Italic, M::Underline, M::Strike]
            .iter()
            .position(|k| kind(&line.marks[*i].mark) == Some(*k))
            .unwrap_or(5)
    };
    // In each mode, the marks of every cluster that can be written, then the whole line with
    // them; the mode that keeps the most marks wins. Clusters are checked on their own part of
    // the line first, so the time a save takes grows with the marks, not marks × line; if the
    // line then doesn't read back, they're checked again on the whole line.
    let mut best: Option<(usize, String)> = None;
    for (mode, local) in MODES
        .iter()
        .map(|&m| (m, true))
        .chain(MODES.iter().map(|&m| (m, false)))
    {
        if !local && best.is_some() {
            break;
        }
        let mut keep: Vec<usize> = Vec::new();
        for c in &clusters {
            if fits(c, mode, local) {
                keep.extend(c);
                continue;
            }
            if c.len() > MAX_CLUSTER {
                continue; // too many to try one by one: the cluster's marks are left out
            }
            // One pass: each mark joins the ones kept so far if they can still be written.
            let mut tries = c.clone();
            tries.sort_by_key(order);
            let mut kept: Vec<usize> = Vec::new();
            for j in tries {
                kept.push(j);
                if !fits(&kept, mode, local) {
                    kept.pop();
                }
            }
            keep.extend(kept);
        }
        if best.as_ref().is_some_and(|(n, _)| *n >= keep.len()) {
            continue;
        }
        if let Some(body) = write_in(&with(&keep), mode) {
            best = Some((keep.len(), body));
        }
    }
    if let Some((_, body)) = best {
        return body;
    }
    if let Some(body) = MODES.iter().find_map(|&mode| write_in(&with(&[]), mode)) {
        return body;
    }
    // Not even the plain text reads back, so a mark isn't the cause (a pill written its own
    // way): dropping marks would only lose them. Write the line as it is.
    first
}

/// Whether inline Markdown `body` reads back as `doc.text[ls..le]` with its marks. Pills are
/// left out of both sides (some write nothing, some write their own Markdown), and marks lose
/// edge spaces as the writer moves them outside the delimiters.
fn reads_back(body: &str, doc: &Doc, ls: usize, le: usize) -> bool {
    if body.contains('\n') {
        // A card written as its own block: not a line of text to check.
        return true;
    }
    let text = &doc.text[ls..le];
    let mut want: Vec<MarkRange> = Vec::new();
    for m in &doc.marks {
        let (s, e) = (m.start.max(ls), m.end.min(le));
        if s >= e {
            continue;
        }
        let (mut s, mut e) = (s - ls, e - ls);
        if matches!(kind(&m.mark), Some(k) if k != M::Code) {
            let seg = &text[s..e];
            s += seg.len() - seg.trim_start().len();
            e -= seg.len() - seg.trim_end().len();
        }
        if s < e {
            want.push(MarkRange::new(s..e, m.mark.clone()));
        }
    }
    let (got_text, got_marks) = parse_inline(body);
    without_pills(text, &want) == without_pills(&got_text, &got_marks)
}

/// `text` with its pills cut out, and its style marks moved to match.
fn without_pills(text: &str, marks: &[MarkRange]) -> (String, Vec<MarkRange>) {
    let mut pills: Vec<(usize, usize)> = marks
        .iter()
        .filter(|m| m.mark.pill_id().is_some())
        .map(|m| (m.start, m.end))
        .collect();
    pills.sort_unstable();
    let map = |at: usize| {
        at - pills
            .iter()
            .map(|&(s, e)| e.min(at).saturating_sub(s))
            .sum::<usize>()
    };
    let mut out = String::with_capacity(text.len());
    let mut last = 0;
    for &(s, e) in &pills {
        if s >= last {
            out.push_str(&text[last..s]);
            last = e;
        }
    }
    out.push_str(&text[last.min(text.len())..]);
    let styles = marks
        .iter()
        .filter(|m| kind(&m.mark).is_some())
        .map(|m| MarkRange::new(map(m.start)..map(m.end), m.mark.clone()))
        .filter(|m| m.start < m.end)
        .collect();
    (out, normalize_marks(styles))
}

/// Write `doc.text[ls..le]` with its marks as inline Markdown.
fn write_inline(
    out: &mut String,
    doc: &Doc,
    ls: usize,
    le: usize,
    pill: &dyn Fn(&str, &str) -> Option<String>,
    mode: Mode,
) {
    let text = &doc.text;
    // Clip marks to the line; bold and italic leave edge whitespace outside the delimiters.
    let mut ranges: Vec<(usize, usize, M)> = Vec::new();
    let mut pills: Vec<(usize, usize, &str)> = Vec::new();
    for m in &doc.marks {
        let (s, e) = (m.start.max(ls), m.end.min(le));
        if s >= e {
            continue;
        }
        if let Some(id) = m.mark.pill_id() {
            pills.push((s, e, id));
            continue;
        }
        let Some(k) = kind(&m.mark) else { continue };
        let (s, e) = if k == M::Code {
            (s, e)
        } else {
            let seg = &text[s..e];
            let s2 = s + (seg.len() - seg.trim_start().len());
            let e2 = e - (seg.len() - seg.trim_end().len());
            (s2, e2)
        };
        if s < e {
            ranges.push((s, e, k));
        }
    }
    // Tags written apart from the emphasis (`Tags::Inner`, `Tags::Outer`): their own list.
    let free = matches!(mode.tags, Tags::Inner | Tags::Outer);
    let tags: Vec<(usize, usize, M)> = if free {
        ranges
            .iter()
            .copied()
            .filter(|r| r.2.is_tag(mode))
            .collect()
    } else {
        Vec::new()
    };
    // Free tags closing at a cut (the innermost first) and opening there (outermost first).
    let mut tag_ends: std::collections::HashMap<usize, Vec<(usize, M)>> = Default::default();
    let mut tag_starts: std::collections::HashMap<usize, Vec<(usize, M)>> = Default::default();
    for &(s, e, k) in &tags {
        tag_ends.entry(e).or_default().push((s, k));
        tag_starts.entry(s).or_default().push((e, k));
    }
    let tag_closes = |at: usize| {
        let mut here = tag_ends.get(&at).cloned().unwrap_or_default();
        here.sort_by_key(|t| std::cmp::Reverse(t.0));
        here.iter().map(|t| t.1.close(mode)).collect::<String>()
    };
    let tag_opens = |at: usize| {
        let mut here = tag_starts.get(&at).cloned().unwrap_or_default();
        here.sort_by_key(|t| std::cmp::Reverse(t.0));
        here.iter().map(|t| t.1.open(mode)).collect::<String>()
    };
    let mut cuts: Vec<usize> = vec![ls, le];
    for &(s, e, _) in &tags {
        cuts.push(s);
        cuts.push(e);
    }
    if free {
        ranges.retain(|r| !r.2.is_tag(mode));
    }
    for &(s, e, _) in &ranges {
        cuts.push(s);
        cuts.push(e);
    }
    for &(s, e, _) in &pills {
        cuts.push(s);
        cuts.push(e);
    }
    cuts.sort_unstable();
    cuts.dedup();

    // The ranges covering the window being written, by kind: their ends, counted. Every range
    // starts and ends on a cut, so a window is covered by the ranges that started at or before
    // it and haven't ended yet. The latest end opens first, so it sits outside and the inner
    // one closes without reopening the outer.
    let mut active: [std::collections::BTreeMap<usize, usize>; 5] = Default::default();
    let mut starting: std::collections::HashMap<usize, Vec<(usize, M)>> = Default::default();
    let mut ending: std::collections::HashMap<usize, Vec<(usize, M)>> = Default::default();
    for &(s, e, k) in &ranges {
        starting.entry(s).or_default().push((e, k));
        ending.entry(e).or_default().push((e, k));
    }
    let slot = |k: M| k as usize;
    let mut pill_at: std::collections::HashMap<usize, (usize, &str)> = Default::default();
    for &(s, e, id) in &pills {
        pill_at.entry(s).or_insert((e, id));
    }
    let mut cur_pill: Option<(usize, usize, &str)> = None;
    let link_brackets = local_link_brackets(text, ls, le, &doc.marks);
    let mut strike_edges: Vec<usize> = ranges
        .iter()
        .filter(|r| r.2 == M::Strike && !mode.strike_tag)
        .flat_map(|r| [r.0, r.1])
        .collect();
    strike_edges.sort_unstable();
    let mut stack: Vec<M> = Vec::new();
    let mut code_buf: Option<String> = None;
    // Whitespace that ended the last segment, held back so delimiters can sit on the word side
    // of it (`**a** b`, not `**a **b`, which CommonMark can't read).
    let mut pending = String::new();
    let close = |out: &mut String, m: M, code_buf: &mut Option<String>| match m {
        M::Code => {
            if let Some(code) = code_buf.take() {
                out.push_str(&code_span(&code));
            }
        }
        other => out.push_str(other.close(mode)),
    };
    for w in cuts.windows(2) {
        let (a, b) = (w[0], w[1]);
        for &(e, k) in ending.get(&a).into_iter().flatten() {
            let ends = &mut active[slot(k)];
            if let Some(n) = ends.get_mut(&e) {
                *n -= 1;
                if *n == 0 {
                    ends.remove(&e);
                }
            }
        }
        for &(e, k) in starting.get(&a).into_iter().flatten() {
            *active[slot(k)].entry(e).or_insert(0) += 1;
        }
        if cur_pill.is_some_and(|(_, e, _)| e <= a) {
            cur_pill = None;
        }
        if let Some(&(e, id)) = pill_at.get(&a) {
            cur_pill = Some((a, e, id));
        }
        let mut want: Vec<(M, usize)> = KINDS
            .into_iter()
            .filter_map(|k| active[slot(k)].keys().next_back().map(|&e| (k, e)))
            .collect();
        // Outermost first: later end first, code always innermost. Ties put tags, which need no
        // flanking, outside `**`: `<u>**a**</u>b` reads back.
        want.sort_by_key(|&(k, e)| (k == M::Code, std::cmp::Reverse(e), k.rank(mode)));
        let want_kinds: Vec<M> = want.iter().map(|&(k, _)| k).collect();
        // Keep the longest prefix of the open stack that is still wanted; code stays innermost,
        // so opening bold or italic inside code closes the code span first.
        let opens_non_code = want_kinds
            .iter()
            .any(|k| *k != M::Code && !stack.contains(k));
        let mut keep = stack.iter().take_while(|k| want_kinds.contains(k)).count();
        if mode.tags == Tags::Out
            && want_kinds
                .iter()
                .any(|k| k.is_tag(mode) && !stack.contains(k))
        {
            keep = 0;
        }
        if opens_non_code && let Some(ci) = stack.iter().position(|k| *k == M::Code) {
            keep = keep.min(ci);
        }
        if mode.tags == Tags::Inner {
            out.push_str(&tag_closes(a));
        }
        while stack.len() > keep {
            let m = stack.pop().unwrap_or(M::Bold);
            close(out, m, &mut code_buf);
        }
        if mode.tags == Tags::Outer {
            out.push_str(&tag_closes(a));
        }
        out.push_str(&std::mem::take(&mut pending));
        let mut seg = &text[a..b];
        // Where `seg` starts in the note: past any leading spaces written before the delimiters.
        let mut seg_at = a;
        let opening: Vec<M> = want_kinds
            .iter()
            .copied()
            .filter(|k| !stack.contains(k))
            .collect();
        // Leading spaces go before the first `**`, `*` or `~~` that opens, so it can open; a
        // tag needs no flanking and opens before them, keeping its mark joined to the one
        // before (`</s>*<s> b` would split it).
        let mut lead = (code_buf.is_none()).then(|| seg.len() - seg.trim_start().len());
        if free {
            if opening.iter().any(|k| *k != M::Code)
                && let Some(n) = lead.take()
            {
                out.push_str(&seg[..n]);
                seg = &seg[n..];
                seg_at += n;
            }
            if mode.tags == Tags::Outer {
                out.push_str(&tag_opens(a));
            }
        }
        let inner_opens = (mode.tags == Tags::Inner).then(|| tag_opens(a));
        for k in opening {
            if k != M::Code
                && !k.is_tag(mode)
                && let Some(n) = lead.take()
            {
                out.push_str(&seg[..n]);
                seg = &seg[n..];
                seg_at += n;
            }
            match k {
                M::Code => code_buf = Some(String::new()),
                other => out.push_str(other.open(mode)),
            }
            stack.push(k);
        }
        if let Some(o) = inner_opens {
            out.push_str(&o);
        }
        if let Some((ps, _, id)) = cur_pill.filter(|&(s, e, _)| s <= a && b <= e) {
            // A pill is written once, at its start.
            if ps == a {
                match &mut code_buf {
                    Some(code) => code.push_str(seg),
                    None => {
                        // A card sharing its line with text still keeps its block, on lines of
                        // its own; it reads back as a line of its own.
                        let md = pill(id, seg)
                            .or_else(|| media_markdown(id, seg))
                            .or_else(|| crate::mention::to_markdown(id, seg))
                            .or_else(|| crate::guide::to_markdown(id, seg))
                            .or_else(|| ui_body(id).map(|b| format!("\n{}\n", ui_fence(b))))
                            .or_else(|| table::markdown_of(id).map(|t| format!("\n{t}\n")))
                            .unwrap_or_else(|| escape_text(seg));
                        out.push_str(&md);
                    }
                }
            }
            continue;
        }
        match &mut code_buf {
            Some(code) => code.push_str(seg),
            None => {
                let body = seg.trim_end();
                out.push_str(&escape_text_at(
                    body,
                    seg_at,
                    &link_brackets,
                    text,
                    &strike_edges,
                ));
                if stack.iter().any(|k| *k != M::Code) {
                    pending.push_str(&seg[body.len()..]);
                } else {
                    out.push_str(&seg[body.len()..]);
                }
            }
        }
    }
    if mode.tags == Tags::Inner {
        out.push_str(&tag_closes(le));
    }
    while let Some(m) = stack.pop() {
        close(out, m, &mut code_buf);
    }
    if mode.tags == Tags::Outer {
        out.push_str(&tag_closes(le));
    }
    out.push_str(&pending);
}

/// A CommonMark code span for `code`: a backtick fence longer than any run inside, padded with a
/// space where the content starts or ends with a backtick or has spaces at both ends.
fn code_span(code: &str) -> String {
    let mut longest = 0;
    let mut run = 0;
    for c in code.chars() {
        if c == '`' {
            run += 1;
            longest = longest.max(run);
        } else {
            run = 0;
        }
    }
    let fence = "`".repeat(longest + 1);
    let pad = code.starts_with('`')
        || code.ends_with('`')
        || (code.starts_with(' ') && code.ends_with(' ') && !code.trim().is_empty());
    if pad {
        format!("{fence} {code} {fence}")
    } else {
        format!("{fence}{code}{fence}")
    }
}

/// The Markdown of an image or attachment pill.
fn media_markdown(id: &str, label: &str) -> Option<String> {
    let (kind, target) = media::parse_id(id)?;
    let label = if label.is_empty() {
        media::file_name(target)
    } else {
        label.to_owned()
    };
    Some(media::to_markdown(kind, &label, target))
}

/// Byte offsets of the `[`s in `text[ls..le]` (plain text, outside pills and code) to escape so
/// nothing reads back as a link to a local file: every `[` before the last `](` that opens a
/// local destination. That's more than strictly needed, but never too few, however the brackets
/// nest or are split by marks.
fn local_link_brackets(text: &str, ls: usize, le: usize, marks: &[MarkRange]) -> Vec<usize> {
    let line = &text[ls..le];
    let skip = |at: usize| {
        marks.iter().any(|m| {
            m.start <= at && at < m.end && (m.mark.pill_id().is_some() || m.mark == Mark::Code)
        })
    };
    // The last `](` followed by a local destination.
    let mut last = None;
    for (q, _) in line.match_indices("](") {
        if skip(ls + q) {
            continue;
        }
        let probe: Vec<char> = "[".chars().chain(line[q..].chars()).collect();
        if media::parse_link(&probe, 0)
            .is_some_and(|l| media::is_local(&l.dest) || crate::mention::is_dest(&l.dest))
        {
            last = Some(q);
        }
    }
    let Some(last) = last else {
        return Vec::new();
    };
    line[..last]
        .match_indices('[')
        .map(|(i, _)| ls + i)
        .filter(|&at| !skip(at))
        .collect()
}

/// [`escape_text`] for `s` starting at byte `at` of the note's `text`, also escaping the `[`s
/// listed in `brackets`. `strike_edges` are where this line's strikethrough delimiters go: a `~`
/// next to one would join it.
fn escape_text_at(
    s: &str,
    at: usize,
    brackets: &[usize],
    text: &str,
    strike_edges: &[usize],
) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    for (i, c) in s.char_indices() {
        if matches!(c, '\\' | '*' | '_' | '`')
            || (c == '[' && brackets.contains(&(at + i)))
            || needs_escape(text, at + i, c, strike_edges)
            || (c == '<' && TAGS.iter().any(|(t, _)| tag_at(&s[i..], t).is_some()))
        {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// Backslash-escape the characters inline parsing would take as syntax.
fn escape_text(s: &str) -> String {
    escape_text_at(s, 0, &[], s, &[])
}

/// A `~` that would read as part of a strikethrough: one next to another `~` in the text, or
/// next to where a strikethrough delimiter is written (`strike_edges`). A lone `~` (`~/x`,
/// `cd ~`) is written as it is.
fn needs_escape(text: &str, at: usize, c: char, strike_edges: &[usize]) -> bool {
    c == '~'
        && (text.get(..at).is_some_and(|t| t.ends_with('~'))
            || text.get(at + 1..).is_some_and(|t| t.starts_with('~'))
            || strike_edges.binary_search(&at).is_ok()
            || strike_edges.binary_search(&(at + 1)).is_ok())
}
