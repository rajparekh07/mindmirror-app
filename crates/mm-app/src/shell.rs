//! The window around the note: a notes sidebar you can hide, and the page.
//!
//! Spacing, sizes and colours follow Apple Notes on macOS: a 260 pt list column on a quiet grey,
//! two-line rows (bold title, grey preview) with a soft rounded selection, a hairline between the
//! list and the page, and a plain page. Light and dark come from the system unless a scene sets
//! them.

use rune::color::oklch;
use rune::tok;
use std::collections::HashSet;

use rune::{
    Color, El, Icon, PointerPress, ScrollSpec, TextEdit, TextStyle, Tx, col, el, icon, row, text,
    text_input,
};

use crate::notes::{NoteId, Notes};

/// The list column's width, as Notes' note list at its default size.
pub const SIDEBAR_W: f32 = 260.0;
/// The bar above the list and the page: room for the window's buttons and two toolbar buttons.
pub const BAR_H: f32 = 52.0;
/// The space between the window's own controls (the macOS traffic lights) and the bar's first
/// button, as in Notes' toolbar. The lights sit on the bar's line, so without it the sidebar button
/// would touch the green one.
pub const AFTER_CONTROLS: f32 = 12.0;

/// Where a bar's first button starts: past the window's own controls (`leading`, from
/// `Cx::chrome_insets`) with room to spare, or `edge` from the window's edge when there are none.
pub fn bar_start(leading: f32, edge: f32) -> f32 {
    if leading > 0.0 {
        leading + AFTER_CONTROLS
    } else {
        edge
    }
}

/// The room to leave at a bar's end: past the window's own controls (`trailing`, from
/// `Cx::chrome_insets`), or `edge` from the window's edge when there are none. A Mac has none
/// there; GNOME puts the close button there.
pub fn bar_end(trailing: f32, edge: f32) -> f32 {
    if trailing > 0.0 {
        trailing + AFTER_CONTROLS
    } else {
        edge
    }
}

/// Row title: Notes' 13 pt bold. Preview: 12 pt regular.
const ROW_TITLE: TextStyle = TextStyle::new(13.0, 700.0).lh(17.0);
const ROW_PREVIEW: TextStyle = TextStyle::new(12.0, 400.0).lh(16.0);
/// A group's heading in the list, as Notes' bold "Today".
const GROUP: TextStyle = TextStyle::new(14.0, 700.0).lh(18.0);
const SEARCH_TEXT: TextStyle = TextStyle::new(13.0, 400.0).lh(17.0);
const STATUS_TEXT: TextStyle = TextStyle::new(12.0, 400.0).lh(16.0);

/// A window with its leading pane drawn in: Show and Hide Sidebar.
static SIDEBAR_ICON: Icon = Icon {
    name: "mm-sidebar",
    view: 16.0,
    body: r#"<rect x="1.75" y="2.75" width="12.5" height="10.5" rx="2.25" stroke="currentColor" stroke-width="1.2" fill="none"/><path d="M6 3V13" stroke="currentColor" stroke-width="1.2"/>"#,
};
/// A square with a pencil: New Note.
static COMPOSE_ICON: Icon = Icon {
    name: "mm-compose",
    view: 16.0,
    body: r#"<path d="M7.5 2.75H4.25A1.5 1.5 0 0 0 2.75 4.25V11.75A1.5 1.5 0 0 0 4.25 13.25H11.75A1.5 1.5 0 0 0 13.25 11.75V8.5" stroke="currentColor" stroke-width="1.2" stroke-linecap="round" fill="none"/><path d="M12.2 2.3L13.7 3.8L8.2 9.3L6.2 9.8L6.7 7.8Z" stroke="currentColor" stroke-width="1.2" stroke-linejoin="round" fill="none"/>"#,
};
static SEARCH_ICON: Icon = Icon {
    name: "mm-search",
    view: 16.0,
    body: r#"<circle cx="7" cy="7" r="4.5" stroke="currentColor" stroke-width="1.3" fill="none"/><path d="M10.4 10.4L13.75 13.75" stroke="currentColor" stroke-width="1.3" stroke-linecap="round"/>"#,
};

/// The window's colours for one appearance.
#[derive(Clone, Copy, Debug)]
pub struct Chrome {
    pub page: Color,
    pub sidebar: Color,
    pub separator: Color,
    pub text: Color,
    pub secondary: Color,
    /// The open note's row.
    pub selected: Color,
    pub hover: Color,
    pub press: Color,
    pub field: Color,
}

impl Chrome {
    pub fn new(dark: bool) -> Chrome {
        let t = tok::theme(dark);
        if dark {
            Chrome {
                // Notes' dark page (#1E1E1E) and its slightly lifted list column.
                page: oklch(0.235, 0.0, 0.0),
                sidebar: oklch(0.265, 0.002, 265.0),
                separator: oklch(0.0, 0.0, 0.0).alpha(0.5),
                text: t.text,
                secondary: t.text_secondary,
                selected: oklch(1.0, 0.0, 0.0).alpha(0.1),
                hover: oklch(1.0, 0.0, 0.0).alpha(0.05),
                press: oklch(1.0, 0.0, 0.0).alpha(0.08),
                field: oklch(1.0, 0.0, 0.0).alpha(0.07),
            }
        } else {
            Chrome {
                // A white page beside Notes' light grey list column.
                page: oklch(1.0, 0.0, 0.0),
                sidebar: oklch(0.972, 0.002, 265.0),
                separator: oklch(0.0, 0.0, 0.0).alpha(0.1),
                text: t.text,
                secondary: t.text_secondary,
                selected: oklch(0.2, 0.01, 265.0).alpha(0.08),
                hover: oklch(0.2, 0.01, 265.0).alpha(0.04),
                press: oklch(0.2, 0.01, 265.0).alpha(0.07),
                field: oklch(0.2, 0.01, 265.0).alpha(0.055),
            }
        }
    }
}

/// What the window's buttons do. Each runs on the app's state; `main` passes them in so this
/// module doesn't need the state's shape.
pub struct Actions<S> {
    pub toggle_sidebar: fn(&mut S, &mut Tx),
    pub new_note: fn(&mut S, &mut Tx),
    pub select: fn(&mut S, crate::notes::NoteId, &mut Tx),
    /// Up and Down in the list: open the next (`true`) or previous note.
    pub step: fn(&mut S, bool, &mut Tx) -> bool,
    /// The search field's text.
    pub query: fn(&mut S) -> &mut TextEdit,
    /// ⌘⌫ on a note's row: move that note to Recently Deleted.
    pub delete: fn(&mut S, NoteId, &mut Tx),
    /// A right-click (or the Menu key) on a note's row: its menu, at that point.
    pub row_menu: fn(&mut S, NoteId, PointerPress, &mut Tx),
    /// Show Recently Deleted in the sidebar (`true`) or the notes again.
    pub show_trash: fn(&mut S, bool, &mut Tx),
    /// Show or hide the open note's history.
    pub history: fn(&mut S, &mut Tx),
    /// A click on the page's empty space, while the note's text is on the page.
    pub press_page: fn(&mut S, &mut Tx),
    /// A drag that starts there.
    pub drag_page: fn(&mut S, &mut rune::Drag, &mut Tx),
    /// A trackpad pinch (or Ctrl+wheel) anywhere over the page column: zoom the note.
    pub magnify: fn(&mut S, rune::MagnifyEvent, &mut Tx) -> bool,
}

/// The bars' state.
pub struct Bar {
    pub sidebar: bool,
    /// The room the window's own controls take at the bar's leading edge (the macOS traffic
    /// lights, once the app draws its titlebar); 0 under a standard title bar.
    pub leading: f32,
    /// The room they take at the bar's end, as GNOME's close button does; 0 on a Mac.
    pub trailing: f32,
    /// The History view is showing.
    pub history: bool,
    /// The toolbar's glass, for this appearance.
    pub glass: crate::toolbar::Glass,
    /// The formatting capsule ([`crate::toolbar::format_capsule`]), at the page bar's start,
    /// while the note's text is on the page.
    pub tools: Option<El>,
    /// Share ([`crate::share::open_menu`]), in the trailing capsule before History.
    pub share: Option<El>,
    /// The menu for what a Mac has in its menu bar, last in the bar ([`crate::desktop`]).
    pub menu: Option<El>,
    /// Search in the note, in a round capsule at the bar's end. A slot for its own change.
    pub search: Option<El>,
    /// The line about a newer version, under the page while the list is hidden.
    pub update: Option<El>,
}

/// What the sidebar shows.
pub struct List<'a> {
    pub notes: &'a Notes,
    /// The notes the search found, or `None` for every note.
    pub shown: Option<&'a HashSet<NoteId>>,
    pub query: &'a TextEdit,
    /// A line about saving (an error, a conflicted copy), under the search field.
    pub status: Option<&'a str>,
    /// How many notes are in Recently Deleted. Its row shows under the list when there are any.
    pub deleted: usize,
    /// Recently Deleted, drawn in place of the search field and the list while it's shown.
    pub trash: Option<El>,
    /// Groups the rows by when each note was edited (Today, Yesterday, ...).
    pub clock: &'a crate::dates::Clock,
    /// The folder list, over the notes, when there are folders.
    pub folders: Option<El>,
    /// A line about a newer version of the app, under everything else.
    pub update: Option<El>,
}

/// The whole window: the sidebar (when shown), and the page column holding `page`, with the
/// agent's margin cards beside it.
pub fn window<S: 'static>(
    c: &Chrome,
    notes: List,
    bar: Bar,
    page: El,
    margin: Option<El>,
    toggle: Option<El>,
    act: &Actions<S>,
) -> El {
    let (sidebar_shown, leading) = (bar.sidebar, bar.leading);
    let mut win = row()
        .key("window")
        .w_full()
        .h_full()
        .fill(c.page)
        .items_stretch();
    if sidebar_shown {
        win = win.child(sidebar(c, notes, leading, act));
    }
    let leading = if sidebar_shown { 0.0 } else { leading };
    win.child(main(
        c,
        sidebar_shown,
        leading,
        bar,
        page,
        margin,
        toggle,
        act,
    ))
}

fn sidebar<S: 'static>(c: &Chrome, l: List, leading: f32, act: &Actions<S>) -> El {
    let notes = l.notes;
    let bar = row()
        .key("sidebar-bar")
        .h(BAR_H)
        .w_full()
        .pl(bar_start(leading, 12.0))
        .pr(12.0)
        .center_y()
        .justify_between()
        .window_drag()
        .child(toggle_button(c, true, act.toggle_sidebar))
        .child(new_note_button(c, act.new_note));
    let open = notes.open_id();
    let mut list = col()
        .key("list")
        .role("listbox")
        .label("Notes")
        .w_full()
        .px(10.0)
        .pb(10.0)
        .gap(2.0)
        .on_key({
            let step = act.step;
            move |s: &mut S, ev: &rune::KeyEvent, tx: &mut Tx| match ev.key {
                rune::Key::Down if ev.mods == rune::Mods::default() => step(s, true, tx),
                rune::Key::Up if ev.mods == rune::Mods::default() => step(s, false, tx),
                _ => false,
            }
        });
    let mut group = None;
    let any_pinned = notes.pinned_count() > 0;
    for n in notes.iter() {
        let id = n.id;
        if l.shown.is_some_and(|s| !s.contains(&id)) {
            continue;
        }
        // A heading where the group changes. Notes with no date (kept in memory) have none,
        // unless they're pinned.
        if let Some(g) = heading_of(n, l.clock, any_pinned)
            && group != Some(g)
        {
            group = Some(g);
            let count = group_count(notes, l.shown, l.clock, g, any_pinned);
            list = list.child(group_heading(c, g, count));
        }
        let selected = id == open;
        let (select, menu, delete) = (act.select, act.row_menu, act.delete);
        let mut item = col()
            .key(id.key())
            .role("option")
            .label(n.title())
            .a11y_selected(selected)
            .focusable(true)
            .w_full()
            .px(10.0)
            .py(8.0)
            .gap(2.0)
            .radius(8.0)
            .on_press(move |s: &mut S, tx: &mut Tx| select(s, id, tx))
            .on_secondary_press(move |s: &mut S, at, tx: &mut Tx| menu(s, id, at, tx))
            // Dragged onto a folder in the folder list, the note moves there.
            .drag_payload(crate::notes::NoteDrag(id))
            .drag_preview_label(n.title())
            // ⌘⌫ (Ctrl+Backspace off macOS): Delete, for the row that has the focus.
            .on_key(move |s: &mut S, ev: &rune::KeyEvent, tx: &mut Tx| {
                let m = ev.mods;
                if ev.key == rune::Key::Backspace && m.primary() && !m.shift && !m.alt {
                    delete(s, id, tx);
                    true
                } else {
                    false
                }
            })
            .child(
                text(n.title())
                    .key("title")
                    .font(ROW_TITLE)
                    .color(c.text)
                    .truncate()
                    .a11y_hidden(),
            )
            .child(
                text(n.preview())
                    .key("preview")
                    .font(ROW_PREVIEW)
                    .color(c.secondary)
                    .truncate()
                    .a11y_hidden(),
            );
        item = if selected {
            item.fill(c.selected)
        } else {
            item.hover(c.hover).press(c.press)
        };
        list = list.child(item);
    }
    col()
        .key("sidebar")
        .role("navigation")
        .label("Notes list")
        .w(SIDEBAR_W)
        .min_w(SIDEBAR_W)
        .h_full()
        .fill(c.sidebar)
        .border_sides([0.0, 1.0, 0.0, 0.0], c.separator)
        .child(bar)
        .children(
            match l.trash {
                Some(trash) => vec![status_or_none(c, l.status), Some(trash), l.update],
                None => vec![
                    Some(search_field(c, l.query, act.query)),
                    status_or_none(c, l.status),
                    l.folders,
                    Some(list.scroll(ScrollSpec::default()).grow(1.0).min_h(0.0)),
                    (l.deleted > 0)
                        .then(|| crate::trash_view::footer(c, l.deleted, act.show_trash)),
                    l.update,
                ],
            }
            .into_iter()
            .flatten(),
        )
}

/// A heading in the list: the pinned notes, then the others by when they were edited.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Heading {
    Pinned,
    Edited(crate::dates::Group),
    /// Notes with no date (kept in memory) under pinned ones.
    Others,
}

impl Heading {
    fn label(self) -> String {
        match self {
            Heading::Pinned => "Pinned".into(),
            Heading::Edited(g) => g.label(),
            Heading::Others => "Notes".into(),
        }
    }

    fn key(self) -> String {
        match self {
            Heading::Pinned => "group-pinned".into(),
            Heading::Edited(g) => g.key(),
            Heading::Others => "group-notes".into(),
        }
    }
}

/// The heading a note's row goes under. A note with no date has none, unless pinned notes sit
/// above it, so it doesn't read as one of them.
fn heading_of(
    n: &crate::notes::Note,
    clock: &crate::dates::Clock,
    any_pinned: bool,
) -> Option<Heading> {
    if n.pinned {
        return Some(Heading::Pinned);
    }
    match n.edited {
        Some(t) => Some(Heading::Edited(clock.group(t))),
        None if any_pinned => Some(Heading::Others),
        None => None,
    }
}

/// How many of the shown notes go under `g`, for the heading's label.
fn group_count(
    notes: &Notes,
    shown: Option<&HashSet<NoteId>>,
    clock: &crate::dates::Clock,
    g: Heading,
    any_pinned: bool,
) -> usize {
    notes
        .iter()
        .filter(|n| shown.is_none_or(|s| s.contains(&n.id)))
        .filter(|n| heading_of(n, clock, any_pinned) == Some(g))
        .count()
}

/// A heading in the list: "Pinned", "Today", "Previous 7 Days", "November", "2023".
fn group_heading(c: &Chrome, g: Heading, count: usize) -> El {
    let label = g.label();
    let notes = if count == 1 { "note" } else { "notes" };
    text(label.clone())
        .key(g.key())
        .role("heading")
        .label(format!("{label}, {count} {notes}"))
        .font(GROUP)
        .color(c.text)
        .px(10.0)
        .pt(10.0)
        .pb(4.0)
}

fn status_or_none(c: &Chrome, t: Option<&str>) -> Option<El> {
    t.map(|t| status_line(c, t))
}

/// Notes' search field: finds notes by title and text as you type.
fn search_field<S: 'static>(
    c: &Chrome,
    query: &TextEdit,
    access: fn(&mut S) -> &mut TextEdit,
) -> El {
    row()
        .key("search")
        .mx(12.0)
        .mb(10.0)
        .h(28.0)
        .px(8.0)
        .gap(6.0)
        .center_y()
        .radius(7.0)
        .fill(c.field)
        .child(icon(&SEARCH_ICON, 14.0).color(c.secondary).a11y_hidden())
        .child(
            text_input(query, SEARCH_TEXT)
                .key("query")
                .role("searchbox")
                .label("Search notes")
                .grow(1.0)
                .min_w(0.0)
                .color(c.text)
                .placeholder("Search", c.secondary)
                .on_edit(move |s: &mut S| access(s)),
        )
}

/// A short line about saving, in the list's secondary colour.
fn status_line(c: &Chrome, t: &str) -> El {
    text(t.to_owned())
        .key("save-status")
        .role("status")
        .font(STATUS_TEXT)
        .color(c.secondary)
        .wrap()
        .mx(20.0)
        .mb(10.0)
}

#[allow(clippy::too_many_arguments)]
fn main<S: 'static>(
    c: &Chrome,
    sidebar_shown: bool,
    leading: f32,
    slots: Bar,
    page: El,
    margin: Option<El>,
    toggle: Option<El>,
    act: &Actions<S>,
) -> El {
    // With the list hidden, its two buttons move to the page's bar, as in Notes.
    let mut bar = row()
        .key("page-bar")
        .h(BAR_H)
        .w_full()
        .pl(bar_start(leading, 12.0))
        .pr(bar_end(slots.trailing, 12.0))
        .gap(4.0)
        .center_y()
        .window_drag();
    if !sidebar_shown {
        bar = bar
            .child(toggle_button(c, false, act.toggle_sidebar))
            .child(new_note_button(c, act.new_note));
    }
    let g = slots.glass;
    let text_shown = slots.tools.is_some();
    if let Some(tools) = slots.tools {
        bar = bar.child(tools.ml(if sidebar_shown { 0.0 } else { 6.0 }));
    }
    bar = bar.child(el().grow(1.0).a11y_hidden());
    // Text or Board, near the bar's far end, when the note has a whole-note view.
    if let Some(t) = toggle {
        bar = bar.child(t.mr(6.0));
    }
    // Share and History in one capsule, Search in its own, as in Notes.
    let trailing = slots
        .share
        .into_iter()
        .chain([history_button(c, &g, slots.history, act.history)])
        .collect();
    bar = bar.child(crate::toolbar::capsule(&g, "note-tools", "Note", trailing));
    if let Some(search) = slots.search {
        bar = bar.child(
            crate::toolbar::capsule(&g, "search-tools", "Search", vec![search])
                .ml(crate::toolbar::CAPSULE_GAP),
        );
    }
    if let Some(menu) = slots.menu {
        bar = bar.child(
            crate::toolbar::capsule(&g, "menu-tools", "Menu", vec![menu])
                .ml(crate::toolbar::CAPSULE_GAP),
        );
    }
    // A long note scrolls here, under the bar.
    let mut scroll = col()
        .key("page-scroll")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .items_center()
        .child(page)
        .scroll(ScrollSpec::default());
    if text_shown {
        scroll = scroll
            .on_background_press(act.press_page)
            .on_drag(act.drag_page)
            // A finger that moves up or down scrolls the page.
            .touch_drag_axis(true);
    }
    let body = match margin {
        // The margin stays put beside the page while the note scrolls.
        Some(m) => row()
            .key("page-row")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .items_stretch()
            .child(col().grow(1.0).min_w(0.0).h_full().child(scroll))
            .child(
                col()
                    .key("margin")
                    .role("complementary")
                    .label("Margin")
                    .w(MARGIN_W)
                    .h_full()
                    .px(12.0)
                    .pb(16.0)
                    .gap(12.0)
                    .child(m)
                    .scroll(ScrollSpec::default()),
            ),
        None => scroll,
    };
    col()
        .key("main")
        .role("main")
        .grow(1.0)
        .min_w(0.0)
        .h_full()
        .fill(c.page)
        .on_magnify(act.magnify)
        .child(bar)
        .child(body)
        .children(slots.update)
}

/// Width of the margin column beside the page, where agents' margin cards go.
pub const MARGIN_W: f32 = 260.0;

fn toggle_button<S: 'static>(c: &Chrome, shown: bool, f: fn(&mut S, &mut Tx)) -> El {
    let label = if shown {
        "Hide sidebar"
    } else {
        "Show sidebar"
    };
    bar_button(c, "toggle-sidebar", label, "⌃⌘S", &SIDEBAR_ICON, f)
}

fn new_note_button<S: 'static>(c: &Chrome, f: fn(&mut S, &mut Tx)) -> El {
    bar_button(c, "new-note", "New note", "⌘N", &COMPOSE_ICON, f)
}

/// The note's history, at the bar's trailing end. Shown pressed while the History view is open.
fn history_button<S: 'static>(
    c: &Chrome,
    g: &crate::toolbar::Glass,
    open: bool,
    f: fn(&mut S, &mut Tx),
) -> El {
    let b = crate::toolbar::button(
        c,
        g,
        "history",
        "History",
        Some("⌘Y"),
        crate::toolbar::glyph(&crate::history::view::HISTORY_ICON),
        f,
    )
    .a11y_selected(open);
    if open { b.fill(c.selected) } else { b }
}

fn bar_button<S: 'static>(
    c: &Chrome,
    key: &'static str,
    label: &'static str,
    keys: &'static str,
    glyph: &'static Icon,
    f: fn(&mut S, &mut Tx),
) -> El {
    let keys = crate::desktop::words(keys);
    el().key(key)
        .role("button")
        .label(label)
        .help(format!("{label} ({keys})"))
        .shortcut_hint(keys)
        .focusable(true)
        .size(30.0, 28.0)
        .center()
        .radius(6.0)
        .hover(c.hover)
        .press(c.press)
        .on_press(f)
        .child(icon(glyph, 17.0).color(c.secondary).a11y_hidden())
}
