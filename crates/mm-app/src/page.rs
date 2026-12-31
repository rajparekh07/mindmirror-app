//! Drawing the window: the open note's page with its answers and cards, and the whole view
//! around it.

use rune::{
    Cx, El, FieldMenuContext, LineWidgetHeight, PopupMenu, Span, TextStyle, Tx, col, el, row, text,
};

use crate::ask::block;
use crate::asking::{answer_settings, keep_answer};
use crate::editor::{BODY, Look, copy_image, markdown};
use crate::faces::Face;
use crate::keys::{agent_window_key, ask_keys, history_keys};
use crate::mention_app::{note_caret_drawn, pick_mention, picker_rows};
use crate::saving::{attachments_of, note_dir};
use crate::shell::Chrome;
use crate::state::{Disk, State, asks_of, editor_of, ui_of};
use crate::{ACTIONS, FIND_ACTS, HISTORY_ACTS, TOOLS};
use crate::{
    agent_ui, agent_window, ask, board, card_preview, commands, copy_card, desktop, editor, find,
    folders, guide, history, logos, mention, settings, share, shell, toolbar, trash_view, updates,
};

/// Page width and side padding, as `view` lays the page out.
const PAGE_MAX_W: f32 = 680.0;
const PAGE_PAD_X: f32 = 32.0;
/// A notice about something that couldn't be attached.
const NOTICE: TextStyle = TextStyle::new(12.0, 400.0).lh(16.0);

/// How cards draw in the open note: the theme, the note's folder for images, and loaded images.
fn card_look(s: &State, look: &Look) -> mm_ui::Look {
    let mut ui_look = mm_ui::Look::new(look.dark).zoomed(look.zoom);
    if let Disk::Open(lib) = &s.disk {
        ui_look = ui_look.note_dir(note_dir(lib, s.notes.open().folder.as_deref()));
    }
    if let Some(images) = &s.card_images {
        ui_look = ui_look.images(images.clone());
    }
    ui_look
}

/// Puts the logo or emoji of each agent the note mentions in place of its name.
fn show_faces(s: &State, look: &Look, shown: &mut editor::attachments::Shown) {
    let doc = &s.notes.open().editor.doc;
    let font = look.font(BODY).size;
    for (range, id) in doc.pills() {
        let Some((mention::Kind::Agent, agent)) = mention::parse_id(id) else {
            continue;
        };
        // One that isn't in settings any more keeps the name its mention carries.
        let agent = s.roster.agents.iter().find(|a| a.id == agent);
        let said = doc.text.get(range).unwrap_or_default();
        if let Some(image) = agent.and_then(|a| a.face().inline(font, look.dark, said)) {
            shown.put_inline(id, image);
        }
    }
}

/// How the agent that answered `e` shows in the history: as settings have it now, else by the
/// name the history kept.
pub(crate) fn face_in_history(s: &State, e: &history::Entry) -> Face {
    let name = || e.agent.clone().unwrap_or_else(|| "Agent".into());
    let mut called = s.roster.agents.iter().filter(|a| match &e.agent_id {
        Some(id) => a.id == *id,
        None => e.agent.as_ref() == Some(&a.name),
    });
    match (called.next(), called.next()) {
        (Some(a), None) => a.face(),
        _ => {
            let name = name();
            let id = e.agent_id.as_deref().unwrap_or_default();
            Face {
                logo: logos::ready_made(id).or_else(|| logos::named(&name)),
                emoji: None,
                name,
            }
        }
    }
}

/// The open note's field with its answer blocks, images, attachments and kept cards, and the
/// cards for the margin. `text_w` is the width the text gets, which images fill.
pub(super) fn note(s: &State, look: &Look, text_w: f32) -> (El, Vec<El>) {
    let open = s.notes.open();
    let ed = &open.editor;
    let cards = &open.ui;
    let mut margin = Vec::new();
    let hidden = s.asks.hidden_prompts(ed);
    let dim: Vec<Span> = s
        .asks
        .dimmed(ed)
        .into_iter()
        .filter(|r| !hidden.iter().any(|(_, h)| h == r))
        .map(|r| Span::new(r.start, r.end).color(look.secondary))
        .collect();
    let dark = look.dark;
    let secondary = look.secondary;
    let folder = match &s.disk {
        Disk::Open(lib) => Some(note_dir(lib, open.folder.as_deref())),
        _ => None,
    };
    // Cards in the page get the text's width; margin cards are narrow.
    let ui_look = card_look(s, look).width(text_w);
    let margin_look = card_look(s, look);
    let mut shown = s
        .attachments
        .show_zoomed(ed, folder.as_deref(), text_w, look.zoom);
    show_faces(s, look, &mut shown);
    let chips = shown.clone();
    let out_of_sight: Vec<ask::AskId> = hidden.iter().map(|(id, _)| id.clone()).collect();
    s.asks.hidden_drawn.replace(out_of_sight.clone());
    let mut field = editor::page(ed, look, &dim, &shown, editor_of, attachments_of)
        .pill_style(move |id| {
            if ask::is_answer(id) {
                block::mark_style(dark)
            } else if markdown::ui_body(id).is_some() {
                rune::PillStyle::new()
                    .fg(secondary.alpha(0.6))
                    .bg(rune::Color::TRANSPARENT)
            } else if editor::table::is_table(id) {
                editor::table_view::pill_style(secondary)
            } else if let Some(style) =
                mention::pill_style(id, dark).or_else(|| guide::pill_style(id, dark))
            {
                style
            } else {
                chips.pill_style(id, secondary)
            }
        })
        // No edit here takes a prompt that's out of sight ([`crate::ask::guard`]).
        .on_edit(|s: &mut State| {
            let (asks, ed) = asks_of(s);
            asks.before_edit(ed);
            &mut ed.doc
        })
        // An answered prompt is out of sight: its answer stands in its place.
        .conceal(
            editor::table_view::marks(&ed.doc)
                .into_iter()
                .chain(hidden.into_iter().map(|(_, r)| r)),
        )
        .field_menu(note_menu, pick_note_menu);
    if s.find.open {
        let found = s.find.found(&ed.doc);
        let current = s.find.current_of(&found);
        field = field.text_highlights(find::highlights(&found, current.as_ref(), dark));
    }
    for (range, id) in s.asks.anchors(ed) {
        let Some(a) = s.asks.answers.get(id) else {
            continue;
        };
        // Inline cards wait in the preview window until they're inserted; the block says how
        // many are ready.
        let waiting = cards.cards_of(id, mm_ui::Slot::Inline).len();
        let inline = if a.folded || waiting == 0 {
            Vec::new()
        } else {
            vec![card_preview::ready_line(s, id, waiting, look)]
        };
        margin.extend(
            cards
                .cards_of(id, mm_ui::Slot::Margin)
                .iter()
                .map(|sid| margin_card(card(cards, sid, &margin_look, look), sid, look)),
        );
        let face = s.asks.face_of(id);
        let block = block::answer_block(
            id,
            a,
            &face,
            look,
            asks_of,
            inline,
            keep_answer,
            agent_window::answer_menu,
            answer_settings,
        );
        // Given its height when that's known, so Rune needn't lay the whole text out again.
        let sized = (text_w.to_bits(), look.zoom.to_bits(), waiting, &face.name);
        let height = match s.asks.heights.known(id, a, sized) {
            Some(h) => LineWidgetHeight::Fixed(h),
            None => LineWidgetHeight::Auto,
        };
        field = field.line_widget_with_height(range.end, height, block);
        // With its prompt out of sight the mark is alone on its line.
        if !out_of_sight.iter().any(|h| h == id) {
            // Keep the mark with the ask's last word so it never wraps onto a line alone.
            let word = ed.doc.text[..range.start]
                .trim_end()
                .rfind(char::is_whitespace)
                .map_or(0, |i| i + 1);
            field = field.no_wrap_range(word.min(range.start)..range.end);
        }
    }
    let mut drawn_once = std::collections::HashSet::new();
    for (range, id) in ed.doc.pills() {
        let Some(kept) = cards.kept(id) else {
            continue;
        };
        let el = match kept {
            // The same card twice in the note (pasted again): it's drawn at its first place, and
            // both copies save together.
            Ok(sid) if !drawn_once.insert(sid.clone()) => {
                block::quiet("The same card is shown above.".to_string(), look)
                    .key(format!("kept-copy-{}", range.start))
            }
            Ok(sid) => {
                let slot = cards.ui.surfaces.get(sid).map(|s| s.slot);
                if slot == Some(mm_ui::Slot::WholeNote) {
                    // A kept board shows in place of the page, not under its line.
                    field = field.line_widget_auto(range.end, kept_view(look, range.start));
                    continue;
                }
                let drawn = card(cards, sid, &ui_look, look);
                if slot == Some(mm_ui::Slot::Margin) {
                    margin.push(margin_card(drawn, sid, look));
                    continue;
                }
                kept_card(drawn, sid, look)
            }
            Err(why) => block::quiet(format!("This card couldn't be shown. {why}"), look)
                .key(format!("kept-error-{}", range.start)),
        };
        field = field.line_widget_auto(range.end, col().w_full().py(6.0).child(el));
    }
    (field, margin)
}

/// The text's own menu, with "Ask {agent}…" first (it opens the agent window) and, on a picture,
/// Copy Image.
fn note_menu(s: &mut State, ctx: &FieldMenuContext, mut menu: PopupMenu) -> PopupMenu {
    if let Some(id) = s.attachments.menu_picture.take() {
        let a = attachments_of(s);
        a.ed.select_picture(&id, ctx.hit_offset());
        menu = copy_image::with_item(menu, a.files.folder().as_deref(), &id);
    }
    agent_window::note_menu(s, ctx, menu)
}

fn pick_note_menu(s: &mut State, id: &str, ctx: &FieldMenuContext, tx: &mut Tx) {
    if !copy_image::pick(&mut attachments_of(s), id, tx) {
        agent_window::pick_note_menu(s, id, ctx, tx);
    }
}

/// Where a kept whole-note view sits in the text: a quiet line that opens it.
fn kept_view(look: &Look, at: usize) -> El {
    row()
        .key(format!("kept-view-{at}"))
        .py(6.0)
        .gap(8.0)
        .items_center()
        .child(block::quiet("This note has a board view.", look))
        .child(block::button(
            format!("kept-view-{at}/open"),
            "Show board",
            look,
            |s: &mut State| s.notes.open_mut().ui.whole.showing = true,
        ))
}

/// A card in the note's text: the pencil in the page's side margin (faint until the pointer is
/// over the card) asks an agent to change it, and right-click has that and Copy Image.
fn kept_card(card: El, surface: &str, look: &Look) -> El {
    let (id, dark) = (surface.to_owned(), look.dark);
    col()
        .w_full()
        .hover_group()
        .on_secondary_press(move |s: &mut State, at, tx: &mut Tx| {
            copy_card::menu(s, &id, dark, at, tx)
        })
        .child(card)
        .child(
            row()
                .w_full()
                .h(0.0)
                .absolute(0.0, 0.0)
                .child(el().grow(1.0))
                .child(
                    el().w(0.0).child(
                        agent_window::edit_button(surface, look)
                            .absolute(2.0, 0.0)
                            .group_opacity(0.45, 1.0),
                    ),
                ),
        )
}

/// A card in the margin, on the agent's faint tint so it reads as the agent's. Its pencil asks
/// an agent to change it, and right-click has that and Copy Image.
pub(super) fn margin_card(card: El, surface: &str, look: &Look) -> El {
    let tint = block::accent(look.dark);
    let (id, dark) = (surface.to_owned(), look.dark);
    col()
        .hover_group()
        .on_secondary_press(move |s: &mut State, at, tx: &mut Tx| {
            copy_card::menu(s, &id, dark, at, tx)
        })
        .w_full()
        .padding(12.0)
        .radius(10.0)
        .fill(tint.alpha(if look.dark { 0.12 } else { 0.06 }))
        .border(1.0, tint.alpha(if look.dark { 0.22 } else { 0.13 }))
        .child(card)
        .child(
            row()
                .w_full()
                .child(el().grow(1.0))
                .child(agent_window::edit_button(surface, look).group_opacity(0.45, 1.0)),
        )
}

/// One card, with the address it asked to open when it is waiting for the user's word.
pub(super) fn card(
    cards: &agent_ui::NoteUi,
    surface: &str,
    ui_look: &mm_ui::Look,
    look: &Look,
) -> El {
    let drawn = mm_ui::render::surface(&cards.ui, surface, ui_look, ui_of);
    let Some((_, url)) = cards.link.as_ref().filter(|(s, _)| s == surface) else {
        return col().w_full().child(drawn);
    };
    let to = url.clone();
    let open = row()
        .key(format!("{}/open-link", mm_ui::render::surface_key(surface)))
        .role("button")
        .label("Open link")
        .focusable(true)
        .press_on_return()
        .px(10.0)
        .py(4.0)
        .radius(6.0)
        .border(1.0, look.secondary.alpha(0.4))
        .child(
            rune::text("Open")
                .font(look.font(rune::TextStyle::new(12.0, 600.0)))
                .color(look.text),
        )
        .on_press(move |s: &mut State, tx: &mut Tx| {
            // The renderer checked the address at the press; Rune checks it again here.
            let _ = tx.open_url(&to);
            s.notes.open_mut().ui.link = None;
        });
    let cancel = block::button(
        format!("{}/cancel-link", mm_ui::render::surface_key(surface)),
        "Cancel",
        look,
        |s: &mut State| s.notes.open_mut().ui.link = None,
    );
    col().w_full().gap(6.0).child(drawn).child(
        row()
            .gap(8.0)
            .items_center()
            .child(
                block::quiet(format!("Open {url}?"), look)
                    .key(format!("{}/link", mm_ui::render::surface_key(surface)))
                    .grow(1.0),
            )
            .child(open)
            .child(cancel),
    )
}

/// Text or Board, in the page's bar, while the note has a whole-note view.
fn view_toggle(s: &State, look: &Look) -> Option<El> {
    let ui = &s.notes.open().ui;
    board::live(ui)?;
    let on = ui.whole.showing;
    let part = |key: &'static str, label: &'static str, picked: bool, show: bool| {
        row()
            .key(key)
            .role("button")
            .label(if show {
                "Show as a board"
            } else {
                "Show the text"
            })
            .focusable(true)
            .press_on_return()
            .px(10.0)
            .py(3.0)
            .radius(6.0)
            .fill(if picked {
                look.secondary.alpha(0.16)
            } else {
                rune::Color::TRANSPARENT
            })
            .child(
                text(label)
                    .font(TextStyle::new(12.0, if picked { 600.0 } else { 400.0 }))
                    .color(if picked { look.text } else { look.secondary }),
            )
            .on_press(move |s: &mut State, tx: &mut Tx| {
                let note = s.notes.open_mut();
                // A half-typed card or column name waits on the board for when it comes back.
                note.ui.whole.showing = show;
                if !show {
                    note.editor.doc.focused = true;
                    tx.focus("note", false);
                }
            })
    };
    Some(
        row()
            .key("view")
            .role("group")
            .label("View")
            .gap(2.0)
            .padding(2.0)
            .radius(8.0)
            .border(1.0, look.secondary.alpha(0.25))
            .child(part("show-text", "Text", !on, false))
            .child(part("show-board", "Board", on, true)),
    )
}

pub(super) fn view(s: &State, cx: &mut Cx<State>) -> El {
    let dark = s.dark.unwrap_or_else(|| cx.system_dark());
    let chrome = Chrome::new(dark);
    let mut win = window(s, cx, dark, &chrome);
    if s.prefs.open {
        let insets = cx.chrome_insets();
        let room = settings::Room {
            w: cx.window_width(),
            h: cx.window_height(),
            leading: insets.leading,
            trailing: insets.trailing,
            contrast: cx.system_increased_contrast(),
        };
        win = win.children(settings::view(s, &chrome, dark, room));
    }
    match &s.popup {
        Some(menu) => win.children(desktop::popup_layer(menu, dark)),
        None => win,
    }
}

/// The line about a newer version, when this is its place. Settings show it themselves.
fn updates_line(s: &State, c: &Chrome, place: updates::Place, here: bool) -> Option<El> {
    let here = here && !s.prefs.open;
    here.then(|| updates::line(&s.updates, c, place)).flatten()
}

/// The list and the page, with what floats over them.
fn window(s: &State, cx: &mut Cx<State>, dark: bool, chrome: &Chrome) -> El {
    let look = Look::new(dark);
    let clock = s.clock();
    // The width text gets on the page, which images fill.
    let column = cx.window_width()
        - if s.sidebar { shell::SIDEBAR_W } else { 0.0 }
        - if s.notes.open().ui.has_margin() {
            shell::MARGIN_W
        } else {
            0.0
        };
    let text_w = column.min(PAGE_MAX_W) - 2.0 * PAGE_PAD_X;
    let mut margin = Vec::new();
    let open = s.notes.open();
    // A whole-note view in place of the text: the note as a board, or any other surface the
    // agent made for the whole page. The History view goes over both.
    let shown_board = board::showing(&open.ui)
        .filter(|_| s.history_view.is_none())
        .map(|sf| {
            let look = look.zoomed(s.zoom.level());
            let ui_look = card_look(s, &look).width(text_w);
            if mm_ui::board::board_of(sf).is_some() {
                let view = board::view_of(&open.ui, &open.editor);
                mm_ui::render::board(&view, &open.ui.ui, &sf.id, &ui_look, ui_of)
            } else {
                col()
                    .w_full()
                    .max_w(PAGE_MAX_W)
                    .px(PAGE_PAD_X)
                    .child(card(&open.ui, &sf.id, &ui_look, &look))
            }
        });
    let mut page = col()
        .key("page")
        .role("document")
        .label("Note")
        .w_full()
        .pt(4.0)
        // Under the last answer, room to scroll its floating card preview into view.
        .pb(32.0_f32.max(card_preview::room(s)));
    // The text keeps Notes' page width; a board takes the window's.
    if shown_board.is_none() {
        page = page.max_w(PAGE_MAX_W).px(PAGE_PAD_X);
    }
    let page = match &s.history_view {
        _ if s.trash.shown => page.child(trash_view::page(s, &look, text_w)),
        Some(v) => {
            let ed = &s.notes.open().editor;
            let live: Vec<String> = s
                .asks
                .anchors(ed)
                .filter_map(|(_, id)| s.history.key_of(id))
                .collect();
            let title = s.notes.open().title();
            let shown = history::view::Shown {
                title: &title,
                live: &live,
                now_ms: history::now_ms(),
                face: &|e| face_in_history(s, e),
            };
            page.on_key_preview(history_keys).child(history::view::page(
                v,
                &shown,
                &look,
                &HISTORY_ACTS,
            ))
        }
        None => {
            let mut page = page.on_key_preview(ask_keys);
            // When the note was last edited, centred over the text as in Notes.
            if shown_board.is_none()
                && let Some(t) = s.notes.open().edited
            {
                page = page.child(
                    row().key("edited").w_full().center().pb(10.0).child(
                        text(clock.edited_line(t))
                            .key("edited-line")
                            .font(NOTICE)
                            .color(look.secondary),
                    ),
                );
            }
            if let Some(notice) = &s.attachments.notice {
                page = page.child(
                    text(notice.as_str())
                        .key("attach-notice")
                        .role("status")
                        .font(NOTICE)
                        .color(look.secondary)
                        .pb(6.0),
                );
            }
            let (note, m) = note(s, &look.zoomed(s.zoom.level()), text_w);
            margin = m;
            match shown_board {
                Some(b) => page.child(b),
                None => page.child(note),
            }
        }
    };
    let toggle = view_toggle(s, &look).filter(|_| s.history_view.is_none());
    // The formatting buttons, while the note's text is on the page.
    let text_shown = s.text_shown();
    let glass = toolbar::Glass::with_system(
        dark,
        cx.system_reduced_transparency(),
        cx.system_increased_contrast(),
    );
    // Room for the full capsule beside the bar's other buttons (padding, the Share and History
    // capsule, the Text/Board toggle, and the sidebar's two buttons when the sidebar is hidden).
    let page_w = cx.window_width() - if s.sidebar { shell::SIDEBAR_W } else { 0.0 };
    let share_shown = !s.trash.shown;
    let insets = cx.chrome_insets();
    let menu_shown = !desktop::mac();
    let others = 12.0
        + shell::bar_end(insets.trailing, 12.0)
        + 40.0
        + if share_shown { toolbar::BUTTON_W } else { 0.0 }
        + 16.0
        + if toggle.is_some() { 112.0 } else { 0.0 }
        + if s.sidebar { 0.0 } else { 66.0 }
        + if menu_shown {
            toolbar::CAPSULE_GAP + toolbar::BUTTON_W + 6.0
        } else {
            0.0
        };
    let compact = page_w - others < toolbar::FULL_W;
    s.format_compact.set(compact);
    let tools = text_shown.then(|| toolbar::format_capsule(chrome, &glass, &TOOLS, compact));
    let shown = s.shown();
    let list = shell::List {
        notes: &s.notes,
        shown: shown.as_ref(),
        query: &s.query,
        status: s.status.as_ref().map(|st| st.text.as_str()),
        deleted: s.trash.count,
        trash: s.trash.shown.then(|| trash_view::sidebar(s, chrome)),
        folders: folders::block(s, chrome),
        update: updates_line(s, chrome, updates::Place::List, s.sidebar),
        clock: &clock,
    };
    let margin = (!margin.is_empty()).then(|| col().w_full().gap(12.0).children(margin));
    let bar = shell::Bar {
        sidebar: s.sidebar,
        leading: insets.leading,
        trailing: insets.trailing,
        history: s.history_view.is_some(),
        share: share_shown.then(|| share::button(chrome, &glass)),
        menu: menu_shown.then(|| desktop::menu_button(chrome, &glass)),
        glass,
        tools,
        search: None,
        update: updates_line(s, chrome, updates::Place::Bottom, !s.sidebar),
    };
    let mut win = shell::window(chrome, list, bar, page, margin, toggle, &ACTIONS)
        .on_key_preview(agent_window_key);
    // The agent window hangs from where it was opened, over everything.
    let system = agent_window::System {
        reduced_transparency: cx.system_reduced_transparency(),
        increased_contrast: cx.system_increased_contrast(),
    };
    if s.note_shown()
        && let Some(w) = agent_window::view(s, &look, system)
    {
        win = win.child(w);
    }
    // The find bar sits over the page's top right corner, under the bar.
    if s.find.open && s.text_shown() {
        let look = find::BarLook {
            fill: chrome.page,
            border: look.secondary.alpha(if dark { 0.35 } else { 0.22 }),
            field: chrome.field,
            text: chrome.text,
            secondary: chrome.secondary,
            hover: chrome.hover,
            press: chrome.press,
        };
        let n = s.find.found(&s.notes.open().editor.doc).len();
        let x = (cx.window_width() - find::BAR_W - 16.0).max(0.0);
        win = win.child(find::bar(&s.find, n, &look, &FIND_ACTS).absolute(x, shell::BAR_H + 6.0));
    }
    // The card preview hangs under its answer, over the note.
    if let Some(id) = s.previewing() {
        let open = s.notes.open();
        let ui_look = card_look(s, &look).width(text_w);
        let cards = open
            .ui
            .cards_of(&id, mm_ui::Slot::Inline)
            .into_iter()
            .map(|sid| {
                let drawn = card(&open.ui, &sid, &ui_look, &look);
                (sid, drawn)
            })
            .collect();
        win = win.child(card_preview::view(s, &id, cards, &look, text_w));
    }
    // The window for the user's own commands sits over the page.
    if s.note_shown()
        && let Some(w) =
            commands::custom::view(s, &look, system, (cx.window_width(), cx.window_height()))
    {
        win = win.child(w);
    }
    // The @mention picker or the slash commands' menu hangs from the caret, over everything.
    note_caret_drawn(s, cx);
    let caret = cx
        .caret("note")
        .filter(|_| !s.trash.shown && s.agent_window.is_none() && s.custom.is_none())
        .filter(|_| !s.prefs.open);
    if let Some(caret) = caret
        && let Some((_, rows)) = picker_rows(s)
    {
        let selected = s.picker.selected.min(rows.len() - 1);
        s.picker_caret.set(Some(caret));
        win = win.child(
            mention::picker(&rows, &s.roster, selected, &look, pick_mention).anchored_rect_fit(
                caret,
                rune::Side::Bottom,
                rune::Align::Start,
                4.0,
            ),
        );
    } else if let Some(caret) = caret
        && let Some(menu) = commands::view(s, caret, &look)
    {
        s.picker_caret.set(Some(caret));
        win = win.child(menu);
    }
    win
}
