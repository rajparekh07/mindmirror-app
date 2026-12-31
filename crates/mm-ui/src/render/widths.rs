//! How wide a table's columns are: the shares someone set (an agent's `width`, or the user
//! dragging a column's edge), and for the rest a size that fits what's in them.
//!
//! Every row of a grid is laid out by itself, so a column's size here never depends on one
//! cell's content: all rows get the same numbers and line up.

use rune::{Color, Cursor, Direction, El, Phase, Transition, Tx, el, memo, row};

use super::state::{InstanceKey, UiState};
use super::table::GridLook;
use crate::table::{MAX_COLUMN_WIDTH, MIN_COLUMN_WIDTH, Table};

/// The space a cell keeps at each side of its text, in points at actual size, when there's room.
pub const CELL_PAD: f32 = 10.0;
/// The most room one column's text asks for; longer text wraps.
const MAX_NATURAL: f32 = 360.0;
/// The most room one long word asks for; a longer one breaks.
const MAX_WORD: f32 = 160.0;
/// The narrowest a column with little in it is drawn, padding included.
const MIN_NATURAL: f32 = 44.0;
/// The share of the table each column without a width keeps, however much the others were set to.
const KEPT_SHARE: f32 = 0.06;
/// Characters of a cell looked at to size its column.
const LOOKED_AT: usize = 120;
/// The narrowest the user can drag a column, and a set width is drawn, in points at actual size.
const MIN_DRAGGED: f32 = 32.0;
/// How wide a column edge's grab area is.
const HANDLE_W: f32 = 9.0;
/// The line that shows where a column's edge can be grabbed.
const HANDLE_LINE: f32 = 2.0;

/// One column's size in every row of a grid.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ColumnSize {
    /// This share of the table's width, from 0 to 1.
    Set(f32),
    /// `natural` points for its longest text on one line, at actual size. It gets more when
    /// there's room and gives way when there isn't, down to `least`, a share of the table that
    /// holds its longest word.
    Auto { natural: f32, least: f32 },
}

impl ColumnSize {
    /// Sizes `cell` as this column.
    pub(super) fn size(self, cell: El, zoom: f32) -> El {
        match self {
            ColumnSize::Set(share) => cell
                .grow(0.0)
                .flex_basis_frac(share)
                .shrink_by(0.0)
                .min_w(0.0),
            ColumnSize::Auto { natural, least } => cell
                .grow(natural)
                .flex_basis(natural * zoom)
                // A long column gives way well before a short one, so a date or an amount
                // stays on one line beside a description that wraps anyway. Never under 1: less
                // than 1 in all gives back only a part of what's too much.
                .shrink_by((natural / MIN_NATURAL).max(1.0).powi(2))
                .min_w_frac(least),
        }
    }
}

/// About how wide `c` is, in points, in the grid's 15-point text.
fn char_width(c: char) -> f32 {
    match c {
        'i' | 'j' | 'l' | 'I' | '.' | ',' | ':' | ';' | '\'' | '|' | '!' => 4.5,
        ' ' | 'f' | 't' | 'r' | '(' | ')' | '[' | ']' | '-' | '/' => 5.5,
        'm' | 'w' | 'M' | 'W' | '@' | '%' | '…' | '—' => 13.5,
        'A'..='Z' => 10.5,
        '0'..='9' => 9.8,
        c if c.is_ascii() => 8.7,
        // Chinese, Japanese and Korean characters, and emoji, are square.
        '\u{1100}'..='\u{11ff}' | '\u{2e80}'..='\u{a4cf}' | '\u{ac00}'..='\u{d7ff}' => 15.5,
        '\u{f900}'..='\u{faff}' | '\u{ff00}'..='\u{ff60}' | '\u{1f000}'.. => 15.5,
        _ => 9.5,
    }
}

/// About how wide `s` is on one line, and its longest word.
fn text_width(s: &str) -> (f32, f32) {
    let (mut line, mut word, mut longest) = (0.0_f32, 0.0_f32, 0.0_f32);
    for c in s.chars().take(LOOKED_AT) {
        let w = char_width(c);
        line += w;
        // Text breaks at spaces, and between two square characters.
        if c.is_whitespace() || w > 15.0 {
            word = if c.is_whitespace() { 0.0 } else { w };
        } else {
            word += w;
        }
        longest = longest.max(word);
    }
    (line, longest)
}

/// The space each cell of a table keeps at each side of its text, in points at actual size: less
/// than [`CELL_PAD`] when `columns` are crowded into `room`, so the space alone never makes a row
/// wider than its table.
pub fn cell_pad(columns: usize, room: f32) -> f32 {
    (room_or_one(room) / columns.max(1) as f32 / 5.0).min(CELL_PAD)
}

fn room_or_one(room: f32) -> f32 {
    if room.is_finite() { room.max(1.0) } else { 1.0 }
}

/// Brings each of `widths` up to its `floors`, taking what that needs from the wider ones in
/// proportion, so they still add up to `total`. The floors must fit in `total`.
pub fn with_floors(widths: &mut [f32], floors: &[f32], total: f32) {
    let mut held = vec![false; widths.len()];
    // Each round holds at least one more column at its floor, or is the last.
    for _ in 0..widths.len() {
        let sum = |held: &[bool], on: bool, of: &[f32]| -> f32 {
            let kept = held.iter().zip(of).filter(|(h, _)| **h == on);
            kept.map(|(_, w)| w).sum()
        };
        let left = (total - sum(&held, true, widths)).max(0.0);
        let scale = left / sum(&held, false, widths).max(f32::MIN_POSITIVE);
        let mut again = false;
        for ((w, floor), held) in widths.iter_mut().zip(floors).zip(&mut held) {
            if *held {
                continue;
            }
            *w *= scale;
            if *w < *floor {
                *w = *floor;
                *held = true;
                again = true;
            }
        }
        if !again {
            break;
        }
    }
}

/// The size of each of a table's columns. `set` holds the widths someone set, in percent of the
/// table, `texts` every cell's text with its column, and `room` about how wide the table is, in
/// points at actual size.
///
/// The table always fills its place and never runs past it. When every column has a width they
/// are taken in proportion; otherwise columns without one share what's left, each with a little
/// room kept for it. A width too small to hold a cell gets what it needs from the wide ones.
pub fn column_sizes<'a>(
    set: &[Option<f64>],
    texts: impl IntoIterator<Item = (usize, &'a str)>,
    room: f32,
) -> Vec<ColumnSize> {
    let mut asked = vec![(0.0_f32, 0.0_f32); set.len()];
    for (c, t) in texts {
        if let Some((line, word)) = asked.get_mut(c) {
            let (l, w) = text_width(t);
            *line = line.max(l);
            *word = word.max(w);
        }
    }
    let room = room_or_one(room);
    let share = |w: &Option<f64>| {
        w.filter(|w| w.is_finite() && *w > 0.0)
            .map(|w| w as f32 / 100.0)
    };
    let mut shares: Vec<f32> = set.iter().filter_map(share).collect();
    let open = set.len() - shares.len();
    // What the set columns take between them: all of it when no other column is left, else what
    // they ask for, as long as both kinds keep enough.
    let taken = if open == 0 {
        1.0
    } else if shares.is_empty() {
        0.0
    } else {
        let most = 1.0 - (KEPT_SHARE.max(MIN_NATURAL / room) * open as f32).min(0.5);
        let least = (MIN_DRAGGED / room * shares.len() as f32).min(most);
        shares.iter().sum::<f32>().clamp(least, most)
    };
    let floor = (MIN_DRAGGED / room).min(taken / shares.len().max(1) as f32);
    let floors = vec![floor; shares.len()];
    with_floors(&mut shares, &floors, taken);

    let pad = 2.0 * CELL_PAD + 1.0;
    let least = |word: f32| ((word.min(MAX_WORD) + pad).max(MIN_NATURAL)) / room;
    let words = set.iter().zip(&asked).filter(|(w, _)| share(w).is_none());
    let crowded = words.map(|(_, (_, word))| least(*word)).sum::<f32>() > 1.0 - taken;
    let mut shares = shares.into_iter();
    set.iter()
        .zip(asked)
        .map(
            |(w, (line, word))| match share(w).and_then(|_| shares.next()) {
                Some(s) => ColumnSize::Set(s),
                None => ColumnSize::Auto {
                    natural: (line.min(MAX_NATURAL) + pad).max(MIN_NATURAL),
                    least: if crowded {
                        (1.0 - taken) / open as f32
                    } else {
                        least(word)
                    },
                },
            },
        )
        .collect()
}

/// A column edge being dragged. Kept apart from the card until the pointer lets go, so a drag
/// is one change to the note, and one step to undo.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ColumnDrag {
    /// The drawn table being dragged.
    pub table: InstanceKey,
    /// The column at the left of the edge.
    pub column: usize,
    /// Every column's width when the drag began, in points.
    from: Vec<f32>,
    /// Every column's width now, in percent of the table.
    pub widths: Vec<f64>,
    least: f32,
    moved: bool,
}

impl ColumnDrag {
    fn new(table: InstanceKey, column: usize, from: Vec<f32>, least: f32) -> Option<ColumnDrag> {
        let total: f32 = from.iter().sum();
        (column + 1 < from.len() && total.is_finite() && total > 0.0).then(|| ColumnDrag {
            table,
            column,
            widths: percents(&from),
            from,
            least,
            moved: false,
        })
    }

    /// Moves the edge `dx` points from where it was grabbed: what one column gains, the one
    /// beside it gives.
    fn drag_to(&mut self, dx: f32) {
        let (a, b) = (self.from[self.column], self.from[self.column + 1]);
        // A column that is narrower than the least already can stay so.
        let low = self.least.min(a) - a;
        let high = b - self.least.min(b);
        if !dx.is_finite() || low > high {
            return;
        }
        let dx = dx.clamp(low, high);
        self.moved |= dx != 0.0;
        let mut now = self.from.clone();
        now[self.column] = a + dx;
        now[self.column + 1] = b - dx;
        self.widths = percents(&now);
    }
}

/// `widths` in percent of their sum, to a hundredth.
fn percents(widths: &[f32]) -> Vec<f64> {
    let total: f64 = widths.iter().map(|w| f64::from(*w)).sum();
    widths
        .iter()
        .map(|w| {
            let p = (f64::from(*w) / total * 10_000.0).round() / 100.0;
            p.clamp(MIN_COLUMN_WIDTH, MAX_COLUMN_WIDTH)
        })
        .collect()
}

impl UiState {
    /// The widths the table drawn as `key` shows while one of its edges is dragged.
    fn dragged_widths(&self, key: &InstanceKey) -> Option<&ColumnDrag> {
        self.column_drag.as_ref().filter(|d| &d.table == key)
    }

    /// Each column's width in percent, for drawing `t` as `key`: as dragged now, else as set.
    pub(super) fn column_widths(&self, t: &Table, key: &InstanceKey) -> Vec<Option<f64>> {
        match self.dragged_widths(key) {
            Some(d) if d.widths.len() == t.columns.len() => {
                d.widths.iter().copied().map(Some).collect()
            }
            _ => t.columns.iter().map(|c| c.width).collect(),
        }
    }

    /// Sets the widths of every column of the table `key` is a copy of, or with `None` clears
    /// them, so its columns fit their content again.
    fn set_column_widths(&mut self, key: &InstanceKey, widths: Option<&[f64]>) {
        let id = key.1.split('@').next().unwrap_or(&key.1);
        if self.surfaces.set_column_widths(&key.0, id, widths) {
            self.changed();
        }
    }
}

/// What the grid needs to let the user drag its columns' edges.
pub(super) struct Resize<'a, S> {
    pub ui: &'a UiState,
    pub lens: fn(&mut S) -> &mut UiState,
    /// The drawn table: its surface and instance.
    pub key: InstanceKey,
    /// The grid's own key.
    pub grid: String,
}

/// The key of the strip of edges over a table's grid; its cells are `c<n>`, their handles
/// `edge<n>`.
const EDGES: &str = "edges";

impl<S: 'static> Resize<'_, S> {
    /// How wide the grid is, in points, once it has been drawn.
    pub(super) fn drawn_width(&self) -> Option<f32> {
        memo::layout_with(&self.grid, |r| r[2]).filter(|w| *w > 0.0)
    }

    /// The edges between `sizes`' columns, to lay over the grid: each can be dragged, shows a
    /// line only under the pointer or while dragged, and goes back to fitting the content on a
    /// double-click.
    pub(super) fn edges(&self, sizes: &[ColumnSize], look: &GridLook) -> El {
        let mut strip = row()
            .key(EDGES)
            .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
            .items_stretch()
            .a11y_hidden();
        // As drawn last, to work out the drag from.
        let drawn: Vec<Option<f32>> = (0..sizes.len())
            .map(|j| memo::layout_with(&format!("{}/{EDGES}/c{j}", self.grid), |r| r[2]))
            .collect();
        let drawn: Option<Vec<f32>> = drawn.into_iter().collect();
        let line = look.secondary.alpha(0.55);
        for (j, size) in sizes.iter().enumerate() {
            let mut cell = size.size(el().key(format!("c{j}")), look.zoom);
            if j + 1 < sizes.len() {
                let held = self.ui.dragged_widths(&self.key).map(|d| d.column) == Some(j);
                let mut mark = el().w(HANDLE_LINE).h_full().fill(Color::TRANSPARENT);
                mark = if held {
                    mark.fill(line)
                } else {
                    mark.group_fill(line)
                };
                // Centred on the hairline at the column's right.
                let out = -(HANDLE_W + 1.0) / 2.0 + 1.0;
                let handle = row()
                    .key(format!("edge{j}"))
                    .pin(None, Some(0.0), Some(out), Some(0.0))
                    .w(HANDLE_W)
                    .justify_center()
                    .items_stretch()
                    .fill(Color::TRANSPARENT)
                    .transition(Transition::none())
                    .cursor(Cursor::ResizeEw)
                    .hover_group()
                    .focusable(false)
                    .child(mark);
                cell = cell.child(self.drag(handle, j, drawn.clone(), look.z(MIN_DRAGGED)));
            }
            strip = strip.child(cell);
        }
        strip
    }

    fn drag(&self, handle: El, column: usize, drawn: Option<Vec<f32>>, least: f32) -> El {
        let lens = self.lens;
        let (key, table) = (self.key.clone(), self.key.clone());
        handle
            .on_drag(move |s: &mut S, d: &mut rune::Drag, tx: &mut Tx| {
                let ui = lens(s);
                // The columns stay under the pointer rather than glide after it.
                tx.instant();
                match d.phase {
                    Phase::Down => {
                        ui.column_drag = drawn
                            .clone()
                            .and_then(|from| ColumnDrag::new(key.clone(), column, from, least));
                    }
                    Phase::Move => {
                        let dx = if d.direction() == Direction::Rtl {
                            -d.dx
                        } else {
                            d.dx
                        };
                        if let Some(drag) = ui.column_drag.as_mut().filter(|c| c.table == key) {
                            drag.drag_to(dx);
                        }
                    }
                    Phase::Up => {
                        if let Some(drag) = ui.column_drag.take()
                            && drag.table == key
                            && drag.moved
                            && !d.cancelled()
                        {
                            ui.set_column_widths(&key, Some(&drag.widths));
                        }
                    }
                }
            })
            .on_double_press(move |s: &mut S| lens(s).set_column_widths(&table, None))
    }
}
