//! Arranging a note the way an agent asks: checking the layout against the limits, finding which
//! of its columns and cards the note doesn't have yet, and moving the note's cards into place.

use mm_ui::ColumnSpec;

use super::lines::Line;
use super::note::{Body, Column, Note, Origin, Place, heading};

/// Text compared loosely: case and spacing don't matter.
fn same(a: &str, b: &str) -> bool {
    let n = |s: &str| mm_ui::board::clean(s).unwrap_or_default().to_lowercase();
    n(a) == n(b)
}

/// The most characters a column title from an agent may have.
pub const MAX_TITLE: usize = 80;

/// The most characters a card's text in an agent's layout may have.
pub const MAX_CARD_TEXT: usize = 300;

/// `spec` cleaned up for [`arrange`]: `None` when it's over the limits (more than
/// [`mm_ui::board::MAX_COLUMNS`] columns, [`mm_ui::board::MAX_CARDS`] cards in one, a title
/// longer than [`MAX_TITLE`] or a card longer than [`MAX_CARD_TEXT`]), so an oversized layout is
/// ignored rather than cut. Later columns with a title used already are dropped.
pub fn checked(spec: &[ColumnSpec]) -> Option<Vec<ColumnSpec>> {
    if spec.len() > mm_ui::board::MAX_COLUMNS
        || spec.iter().any(|c| {
            c.cards.len() > mm_ui::board::MAX_CARDS
                || c.title.chars().count() > MAX_TITLE
                || c.cards
                    .iter()
                    .any(|k| k.text.chars().count() > MAX_CARD_TEXT)
        })
    {
        return None;
    }
    let mut out: Vec<ColumnSpec> = Vec::new();
    for c in spec {
        if !out.iter().any(|o| same(&o.title, &c.title)) {
            out.push(c.clone());
        }
    }
    Some(out)
}

/// What `spec` asks for that the note doesn't have: columns it names that aren't headings yet,
/// and, for each of the note's columns, card texts it names that are nowhere in the note. The
/// board offers these; nothing is written until the user adds one.
pub fn missing(lines: &[Line], spec: &[ColumnSpec]) -> (Vec<String>, Vec<Vec<String>>) {
    let note = Note::read(lines);
    let all: Vec<String> = note
        .columns
        .iter()
        .flat_map(|c| c.body.cards.iter())
        .chain(note.lead.cards.iter())
        .map(|c| c[0].shown())
        .collect();
    let shift = usize::from(note.lead_shown());
    let mut cards = vec![Vec::new(); note.columns.len() + shift];
    let mut columns = Vec::new();
    for s in spec {
        match note
            .columns
            .iter()
            .position(|c| same(&c.heading.shown(), &s.title))
            .map(|i| i + shift)
        {
            Some(i) => {
                for c in &s.cards {
                    if !all.iter().any(|a| same(a, &c.text))
                        && !cards[i].iter().any(|x: &String| same(x, &c.text))
                    {
                        cards[i].push(c.text.clone());
                    }
                }
            }
            None => columns.push(s.title.clone()),
        }
    }
    (columns, cards)
}

/// `lines` arranged as the agent's `spec` asks, or `None` when they already are.
///
/// - Only the note's own lines move: a card in `spec` is the note's card with the same text (in
///   any column, or before the first column), moved with the lines under it. A card the note
///   doesn't have is left out; [`missing`] lists it for the user to add.
/// - A column in `spec` is the note's column with the same name. With `add_columns` (the user
///   pressed "Use this layout"), a column the note doesn't have becomes a new empty heading;
///   without it, it's left out.
/// - Columns come in `spec`'s order, then the note's other columns as they were. A column's
///   cards come in `spec`'s order, then its other cards as they were.
/// - A column whose cards don't change is left exactly as it was. In one that changes, text
///   between cards stays after the card it followed.
pub fn arrange(lines: &[Line], spec: &[ColumnSpec], add_columns: bool) -> Option<Vec<Line>> {
    let spec = checked(spec)?;
    let mut note = Note::read(lines);
    let level = note.level;
    let n_old = note.columns.len();
    let was_last = n_old.checked_sub(1);

    let picks: Vec<Option<usize>> = spec
        .iter()
        .map(|s| (0..n_old).find(|&i| same(&note.columns[i].heading.shown(), &s.title)))
        .collect();
    let mut claimed_col = vec![vec![false; 0]; n_old];
    for (i, c) in note.columns.iter().enumerate() {
        claimed_col[i] = vec![false; c.body.cards.len()];
    }
    let mut claimed_lead = vec![false; note.lead.cards.len()];

    // Each kept spec column's cards: where they come from, in spec order.
    let mut wanted: Vec<Option<Vec<Origin>>> = Vec::new();
    for (s, pick) in spec.iter().zip(&picks) {
        if pick.is_none() && !add_columns {
            wanted.push(None);
            continue;
        }
        let mut got = Vec::new();
        for c in &s.cards {
            let order: Vec<usize> = pick
                .iter()
                .copied()
                .chain((0..n_old).filter(|i| Some(*i) != *pick))
                .collect();
            let found =
                order
                    .iter()
                    .find_map(|&i| {
                        let k = note.columns[i].body.cards.iter().enumerate().position(
                            |(j, card)| !claimed_col[i][j] && same(&card[0].shown(), &c.text),
                        )?;
                        claimed_col[i][k] = true;
                        Some((Place::Column(i), k))
                    })
                    .or_else(|| {
                        let k = note.lead.cards.iter().enumerate().position(|(j, card)| {
                            !claimed_lead[j] && same(&card[0].shown(), &c.text)
                        })?;
                        claimed_lead[k] = true;
                        Some((Place::Lead, k))
                    });
            if let Some(o) = found {
                got.push(o);
            }
        }
        wanted.push(Some(got));
    }

    let card_of = |o: &Origin| -> Vec<Line> {
        match o {
            (Place::Lead, j) => note.lead.cards[*j].clone(),
            (Place::Column(i), j) => note.columns[*i].body.cards[*j].clone(),
        }
    };
    let rest_of = |i: usize| -> Vec<Origin> {
        (0..note.columns[i].body.cards.len())
            .filter(|&j| !claimed_col[i][j])
            .map(|j| (Place::Column(i), j))
            .collect()
    };

    // The new column order, with each column's cards.
    let mut plan: Vec<(Option<usize>, Option<&ColumnSpec>, Vec<Origin>)> = Vec::new();
    for ((s, pick), want) in spec.iter().zip(&picks).zip(&wanted) {
        let Some(want) = want else { continue };
        let mut cards = want.clone();
        if let Some(i) = pick {
            cards.extend(rest_of(*i));
        }
        plan.push((*pick, Some(s), cards));
    }
    for i in 0..n_old {
        if !picks.contains(&Some(i)) {
            plan.push((Some(i), None, rest_of(i)));
        }
    }
    let lead_rest: Vec<Origin> = (0..note.lead.cards.len())
        .filter(|&j| !claimed_lead[j])
        .map(|j| (Place::Lead, j))
        .collect();

    type Planned = (Option<usize>, Option<String>, Vec<(Origin, Vec<Line>)>);
    let resolved: Vec<Planned> = plan
        .iter()
        .map(|(pick, s, cards)| {
            (
                *pick,
                s.map(|s| s.title.clone()),
                cards.iter().map(|o| (*o, card_of(o))).collect(),
            )
        })
        .collect();
    let lead_cards: Vec<(Origin, Vec<Line>)> = lead_rest.iter().map(|o| (*o, card_of(o))).collect();

    let unchanged = |me: Place, len: usize, cards: &[(Origin, Vec<Line>)]| {
        cards.len() == len && cards.iter().enumerate().all(|(k, (o, _))| *o == (me, k))
    };
    if !unchanged(Place::Lead, note.lead.cards.len(), &lead_cards) {
        note.lead.rebuild(Place::Lead, lead_cards);
    }
    let mut old: Vec<Option<Column>> = note.columns.drain(..).map(Some).collect();
    let mut columns: Vec<(Column, Option<usize>)> = Vec::new();
    for (pick, title, cards) in resolved {
        let mut col = match pick.and_then(|i| old[i].take()) {
            Some(c) => c,
            None => Column {
                heading: heading(title.as_deref().unwrap_or_default(), level),
                body: Body::default(),
            },
        };
        let me = Place::Column(pick.unwrap_or(usize::MAX));
        if !unchanged(me, col.body.cards.len(), &cards) {
            col.body.rebuild(me, cards);
        }
        columns.push((col, pick));
    }
    // Spacing: a blank line after a column that is new, moved, or was the note's last, when
    // another column now follows it. Columns that keep their place keep their spacing.
    let n = columns.len();
    for (k, (col, was)) in columns.iter_mut().enumerate() {
        let moved = was.is_none_or(|i| i != k || Some(i) == was_last);
        if k + 1 < n && moved && !col.body.ends_blank() {
            col.body.push_blank();
        }
    }
    if let Some((last, was)) = columns.last_mut()
        && *was != was_last
        && !lines.last().is_some_and(Line::is_blank)
    {
        last.body.trim_end();
    }
    let first_moved = columns.first().is_some_and(|(_, was)| *was != Some(0));
    if n > 0 && first_moved {
        let mut before = note.title.clone();
        note.lead.write(&mut before);
        if before.last().is_some_and(|l| !l.is_blank()) {
            note.lead.push_blank();
        }
    }
    note.columns = columns.into_iter().map(|(c, _)| c).collect();
    let written = note.write();
    (written != lines).then_some(written)
}
