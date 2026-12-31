//! Reading inline Markdown: backslash escapes, code spans, `<u>`, `<s>` and `<del>` tags, and
//! `*`/`_` emphasis by CommonMark's delimiter algorithm (left/right-flanking runs, the rule of
//! three, `**` before `*`).

use rune::{Mark, MarkRange};

use super::normalize_marks;
use crate::editor::media;

enum Tok {
    Text(String),
    Code(String),
    Delim {
        ch: char,
        n: usize,
        can_open: bool,
        can_close: bool,
        active: bool,
    },
    Open(Mark),
    Close(Mark),
    /// An image or attachment: pill id and label.
    Pill(String, String),
    /// A tag from [`TAGS`] (its name) opening (true) or closing, not yet matched;
    /// [`match_tags`] pairs them.
    Tag(&'static str, bool),
}

/// The HTML tags read as marks: underline, and strikethrough as the writer's `<s>` or `<del>`.
pub(super) const TAGS: [(&str, Mark); 3] = [
    ("u", Mark::Underline),
    ("s", Mark::Strike),
    ("del", Mark::Strike),
];

/// `Some(open)` and the tag's length when `s` starts with `<name>` or `</name>`.
pub(super) fn tag_at(s: &str, name: &str) -> Option<(bool, usize)> {
    let rest = s.strip_prefix('<')?;
    let (open, rest) = match rest.strip_prefix('/') {
        Some(r) => (false, r),
        None => (true, rest),
    };
    let after = rest.strip_prefix(name)?.strip_prefix('>')?;
    Some((open, s.len() - after.len()))
}

/// Pairs each tag with the next closing tag of its name into a mark, innermost first. Tags left
/// unpaired, and an empty pair (`<u></u>`), stay text.
fn match_tags(toks: &mut [Tok]) {
    let mut open: Vec<(&str, usize)> = Vec::new();
    for i in 0..toks.len() {
        match toks[i] {
            Tok::Tag(name, true) => open.push((name, i)),
            Tok::Tag(name, false) => {
                let Some(at) = open.iter().rposition(|(n, _)| *n == name) else {
                    continue;
                };
                let (_, o) = open.remove(at);
                if o + 1 < i
                    && let Some((_, mark)) = TAGS.iter().find(|(n, _)| *n == name)
                {
                    toks[o] = Tok::Open(mark.clone());
                    toks[i] = Tok::Close(mark.clone());
                }
            }
            _ => {}
        }
    }
}

fn is_punct(c: char) -> bool {
    c.is_ascii_punctuation() || (!c.is_alphanumeric() && !c.is_whitespace() && !c.is_control())
}

/// Inline Markdown to plain text and marks (offsets into the returned text). Links the editor has
/// no pill for (web pages, absolute paths) stay text.
pub fn parse_inline(src: &str) -> (String, Vec<MarkRange>) {
    parse_inline_with(src, &|_| None)
}

/// [`parse_inline`], asking `other_link` about each link the editor has no pill for: the id and
/// label to give it one, or `None` to leave it as text.
pub(crate) fn parse_inline_with(
    src: &str,
    other_link: &dyn Fn(&media::Link) -> Option<(String, String)>,
) -> (String, Vec<MarkRange>) {
    let chars: Vec<char> = src.chars().collect();
    let mut toks: Vec<Tok> = Vec::new();
    let mut text = String::new();
    let flush = |toks: &mut Vec<Tok>, text: &mut String| {
        if !text.is_empty() {
            toks.push(Tok::Text(std::mem::take(text)));
        }
    };
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == '\\' && i + 1 < chars.len() && chars[i + 1].is_ascii_punctuation() {
            text.push(chars[i + 1]);
            i += 2;
            continue;
        }
        if c == '['
            && let Some(link) = media::parse_link(&chars, i)
            && let Some((id, label)) = crate::mention::from_link(&link)
                .or_else(|| crate::guide::from_link(&link, &chars[i..link.end]))
        {
            flush(&mut toks, &mut text);
            toks.push(Tok::Pill(id, label));
            i = link.end;
            continue;
        }
        if (c == '[' || (c == '!' && chars.get(i + 1) == Some(&'[')))
            && let Some(link) = media::parse_link(&chars, i)
            && let Some((id, label)) = media::from_link(&link)
                .map(|m| (media::pill_id(m.kind, &m.target), m.label))
                .or_else(|| other_link(&link))
        {
            flush(&mut toks, &mut text);
            toks.push(Tok::Pill(id, label));
            i = link.end;
            continue;
        }
        if c == '`' {
            let n = chars[i..].iter().take_while(|&&c| c == '`').count();
            // Find a closing run of exactly n backticks.
            let mut j = i + n;
            let mut found = None;
            while j < chars.len() {
                if chars[j] == '`' {
                    let m = chars[j..].iter().take_while(|&&c| c == '`').count();
                    if m == n {
                        found = Some(j);
                        break;
                    }
                    j += m;
                } else {
                    j += 1;
                }
            }
            if let Some(j) = found {
                let mut code: String = chars[i + n..j].iter().collect();
                if code.len() >= 2
                    && code.starts_with(' ')
                    && code.ends_with(' ')
                    && !code.trim().is_empty()
                {
                    code = code[1..code.len() - 1].to_owned();
                }
                flush(&mut toks, &mut text);
                toks.push(Tok::Code(code));
                i = j + n;
            } else {
                for _ in 0..n {
                    text.push('`');
                }
                i += n;
            }
            continue;
        }
        if c == '<' {
            let rest: String = chars[i..chars.len().min(i + 6)].iter().collect();
            let tag = TAGS
                .iter()
                .find_map(|(name, _)| tag_at(&rest, name).map(|t| (*name, t)));
            if let Some((name, (open, len))) = tag {
                flush(&mut toks, &mut text);
                toks.push(Tok::Tag(name, open));
                i += len; // tags are ASCII: bytes are chars
                continue;
            }
        }
        if c == '*' || c == '_' || c == '~' {
            let n = chars[i..].iter().take_while(|&&d| d == c).count();
            let prev = if i == 0 { ' ' } else { chars[i - 1] };
            let next = chars.get(i + n).copied().unwrap_or(' ');
            let left = !next.is_whitespace()
                && (!is_punct(next) || prev.is_whitespace() || is_punct(prev));
            let right = !prev.is_whitespace()
                && (!is_punct(prev) || next.is_whitespace() || is_punct(next));
            let (can_open, can_close) = if c == '*' || c == '~' {
                (left, right)
            } else {
                (
                    left && (!right || is_punct(prev)),
                    right && (!left || is_punct(next)),
                )
            };
            flush(&mut toks, &mut text);
            toks.push(Tok::Delim {
                ch: c,
                n,
                can_open,
                can_close,
                active: true,
            });
            i += n;
            continue;
        }
        text.push(c);
        i += 1;
    }
    flush(&mut toks, &mut text);

    match_tags(&mut toks);
    process_emphasis(&mut toks);

    // Linearize.
    let mut out = String::new();
    let mut marks: Vec<MarkRange> = Vec::new();
    let mut open: Vec<(Mark, usize)> = Vec::new();
    for t in toks {
        match t {
            Tok::Text(s) => out.push_str(&s),
            Tok::Code(s) => {
                let start = out.len();
                out.push_str(&s);
                if out.len() > start {
                    marks.push(MarkRange::new(start..out.len(), Mark::Code));
                }
            }
            Tok::Delim { ch, n, .. } => {
                for _ in 0..n {
                    out.push(ch);
                }
            }
            Tok::Tag(name, open) => {
                out.push('<');
                if !open {
                    out.push('/');
                }
                out.push_str(name);
                out.push('>');
            }
            Tok::Pill(id, label) => {
                let start = out.len();
                out.push_str(&label);
                marks.push(MarkRange::new(start..out.len(), Mark::Pill(id)));
            }
            Tok::Open(m) => open.push((m, out.len())),
            Tok::Close(m) => {
                if let Some(pos) = open.iter().rposition(|(o, _)| *o == m) {
                    let (_, start) = open.remove(pos);
                    if out.len() > start {
                        marks.push(MarkRange::new(start..out.len(), m));
                    }
                }
            }
        }
    }
    (out, normalize_marks(marks))
}

fn process_emphasis(toks: &mut Vec<Tok>) {
    let mut c = 0;
    while c < toks.len() {
        let (cch, cn, c_open) = match &toks[c] {
            Tok::Delim {
                ch,
                n,
                can_open,
                can_close,
                active: true,
            } if *n > 0 && *can_close => (*ch, *n, *can_open),
            _ => {
                c += 1;
                continue;
            }
        };
        // Look back for an opener.
        let mut o = c;
        let mut found = None;
        while o > 0 {
            o -= 1;
            if let Tok::Delim {
                ch,
                n,
                can_open,
                can_close,
                active: true,
            } = &toks[o]
                && *ch == cch
                && *n > 0
                && *can_open
            {
                let odd = if cch == '~' {
                    // GFM strikethrough: `~~` closes `~~` only.
                    *n != 2 || cn != 2
                } else {
                    (*can_close || c_open) && (n + cn) % 3 == 0 && !(n % 3 == 0 && cn % 3 == 0)
                };
                if !odd {
                    found = Some(o);
                    break;
                }
            }
        }
        let Some(o) = found else {
            if !c_open && let Tok::Delim { active, .. } = &mut toks[c] {
                *active = false;
            }
            c += 1;
            continue;
        };
        let on = match &toks[o] {
            Tok::Delim { n, .. } => *n,
            _ => 0,
        };
        let k = if on >= 2 && cn >= 2 { 2 } else { 1 };
        let mark = match (cch, k) {
            ('~', _) => Mark::Strike,
            (_, 2) => Mark::Bold,
            _ => Mark::Italic,
        };
        if let Tok::Delim { n, .. } = &mut toks[o] {
            *n -= k;
        }
        if let Tok::Delim { n, .. } = &mut toks[c] {
            *n -= k;
        }
        // Delimiters between them can no longer match.
        for t in &mut toks[o + 1..c] {
            if let Tok::Delim { active, .. } = t {
                *active = false;
            }
        }
        toks.insert(o + 1, Tok::Open(mark.clone()));
        let c_idx = c + 1;
        toks.insert(c_idx, Tok::Close(mark));
        c = c_idx + 1; // the closer
        // If the closer still has characters, try it again (loop reads toks[c]).
    }
}
