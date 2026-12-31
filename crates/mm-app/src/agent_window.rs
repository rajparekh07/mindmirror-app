//! The agent window: a small popover at the pointer for asking an agent without typing in the
//! note.
//!
//! - In the note's text, the text's own menu (Cut, Copy, Paste…) gets "Ask {agent}…" as its first
//!   item. Picking it opens the window at the point that was right-clicked. Sending asks exactly
//!   as ⌘Return does from that line ([`crate::ask::AskFrom::request`]): the typed text is the
//!   request, the line goes with it, and the answer lands as a block under that line.
//! - Right-click on an answer block, or on one of its inline or margin cards, opens the window
//!   straight away for that answer's agent and session: what is typed goes to that session as a
//!   follow-up ([`crate::ask::Asks::follow_up`]), and the reply streams into the same block, so
//!   "make the bars blue" changes the card that was clicked. A line that already has an answer
//!   counts as that answer.
//! - "Ask {agent}…" in the menu of a card in the note or in the preview ([`crate::copy_card`]),
//!   or the card's small pencil button, opens the window for that card ([`Target::Card`]): the agent is sent the card as it is now, and its
//!   answer changes that card where it is ([`State::ask_card`]).
//! - Typing `@` in a note and picking an agent (Return, Tab or a click) takes the typed `@query`
//!   out again, so the note reads as it did before the `@`, and opens the window just under the
//!   caret for that agent ([`State::open_for_mention`]). Send asks that agent from that line, as
//!   ⌘Return would; when the line already has an answer from that agent, it follows up in that
//!   answer instead. Esc closes the window and leaves the note as it is. Undo gives back the
//!   typed `@query`, never a pill.
//! - Picking a slash command that needs words opens the window to ask for them
//!   ([`crate::commands`]): Send runs the command with what's typed. A request typed here that
//!   starts with a command's name (`/shorten`) runs that command.
//! - ⇧⌘Return, or Edit › Ask Agent…, opens it from anywhere in the app for the caret's line, just
//!   under it ([`State::toggle_agent_window`]), or for the board while that's what shows. Pressed
//!   again, it closes it.
//! - Return sends, Esc or a click outside closes. Empty text sends nothing.
//! - Under the text box, a small line names the agent's model, effort and access; each opens its
//!   own choices (see [`crate::agent_picker::window_row`]).
//! - With no agent set up, the window says so in one line instead of offering a field.
//!
//! The window is liquid glass, drawn the way the note's toolbar is ([`crate::toolbar`]): inside
//! the app's own window, over the note. With Reduce Transparency or Increase Contrast on, it is a
//! solid card instead. AppKit's own Liquid Glass (Rune's `SystemMaterial::Glass`)
//! only blurs what is behind the app's window, so it can't be used for a pop-up inside it.

use rune::{
    Align, BackdropBlur, El, FieldMenuContext, PointerPress, PopupItem, PopupMenu, Shadow, Side,
    TextEdit, TextStyle, Tx, col, row, text, text_input,
};

use crate::State;
use crate::answer_style::{self, AnswerStyle};
use crate::ask::{AskId, CardAsk, block};
use crate::asking::{AskAt, Cards};
use crate::commands::{self, Command};
use crate::editor::Look;
use crate::notes::NoteId;

/// The menu item that opens the window.
pub const ITEM: &str = "mm-ask-agent";
/// The key that opens the window, as Rune writes it: ⇧⌘Return (Ctrl+Shift+Enter off macOS), next
/// to ⌘Return, which asks without it.
pub const KEYS: &str = "mod+shift+enter";
/// The window's width.
pub const WIDTH: f32 = 340.0;
/// The page's scroll view, under the bar.
const PAGE: &str = "page-scroll";
/// The window's field, for focus.
pub const FIELD: &str = "agent-window-field";

const SMALL: TextStyle = TextStyle::new(12.0, 600.0).lh(16.0);
const NOTE: TextStyle = TextStyle::new(12.0, 400.0).lh(16.0);
const FIELD_TEXT: TextStyle = TextStyle::new(13.0, 400.0).lh(18.0);

/// What the window's Send asks about.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    /// A new ask from the line holding this byte of the note, as ⌘Return asks.
    Line(usize),
    /// As `Line`, from `@agent` picked in the note: that agent (its id) asks, even when the line
    /// mentions another agent first.
    Mention(usize, String),
    /// A follow-up in this answer's session.
    Answer(AskId),
    /// A change to this card (its surface), in the note or waiting in a preview.
    Card(String),
}

/// Where an ask about a card goes ([`State::card_place`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CardPlace {
    Answer(AskId),
    /// The line holding this byte.
    Line(usize),
}

/// Card `surface` for an ask, as it is now.
pub fn card_ask(ui: &crate::agent_ui::NoteUi, surface: &str, only: bool) -> Option<CardAsk> {
    Some(CardAsk {
        surface: surface.to_owned(),
        pill: ui.pill_of(surface).map(str::to_owned),
        json: ui.json_for_agent(surface)?,
        made_by: ui.made_by(surface),
        only,
    })
}

/// The open window.
#[derive(Clone, Debug)]
pub struct AgentWindow {
    /// Where it was opened, in window points: the pointer, or the top of the caret line.
    pub at: (f32, f32),
    /// The height of the line it hangs from (the caret's, for `@agent`; 0 at the pointer). It
    /// hangs under that line, or flips above it near the window's bottom, never over it.
    pub line_h: f32,
    pub target: Target,
    /// The note it was opened in: Send does nothing if another note is open by then.
    pub note: NoteId,
    /// The slash command Send runs with what's typed, and the byte of the note it was picked at.
    pub command: Option<(Command, usize)>,
}

/// `menu` with "Ask {agent}…" put first and the slash `commands` under it, above the menu's own
/// items.
pub fn with_item(menu: PopupMenu, agent: &str, commands: PopupMenu) -> PopupMenu {
    let title = format!("Ask {agent}…");
    let mut out = PopupMenu::new()
        .item(crate::menus::with_keys(PopupItem::new(ITEM, title), KEYS))
        .submenu("Commands", commands);
    if !menu.entries().is_empty() {
        out = out.separator();
    }
    crate::menus::append(out, &menu, |_| None)
}

/// The note text's menu: "Ask {agent}…" first, for the line right-clicked.
pub fn note_menu(s: &mut State, ctx: &FieldMenuContext, menu: PopupMenu) -> PopupMenu {
    let at = ctx.hit_offset().unwrap_or(ctx.caret());
    let name = s
        .window_agent(&s.line_target(at))
        .unwrap_or_else(|| "an Agent".into());
    with_item(menu, &name, commands::submenu(s))
}

/// A pick in the note text's menu: ours opens the window; Rune handles its own items.
pub fn pick_note_menu(s: &mut State, id: &str, ctx: &FieldMenuContext, tx: &mut Tx) {
    let at = ctx.hit_offset().unwrap_or(ctx.caret());
    if commands::pick_menu(s, id, at, ctx.point(), tx) || id != ITEM {
        return;
    }
    let target = s.line_target(at);
    s.open_agent_window(ctx.point(), target, tx);
}

/// Right-click on answer `id`'s block or cards.
pub fn answer_menu(s: &mut State, id: &str, at: PointerPress, tx: &mut Tx) {
    if s.asks.answers.contains_key(id) {
        s.open_agent_window(at, Target::Answer(id.to_owned()), tx);
    }
}

/// Right-click on card `surface`: opens the window for that card.
pub fn card_menu(s: &mut State, surface: &str, at: PointerPress, tx: &mut Tx) {
    if s.card_place(surface).is_some() {
        s.open_agent_window(at, Target::Card(surface.to_owned()), tx);
    }
}

/// The small pencil on card `surface`: change it with an agent. The window hangs under it.
pub fn edit_button(surface: &str, look: &Look) -> El {
    let key = format!("card-edit/{}", mm_ui::render::surface_key(surface));
    let surface = surface.to_owned();
    let id = key.clone();
    block::icon_button(
        key,
        "Change this card with an agent",
        "Change this card: ask an agent (or right-click it)",
        &block::EDIT_ICON,
        look,
        move |_: &mut State, tx: &mut Tx| {
            let surface = surface.clone();
            tx.read_layout(id.clone(), move |s: &mut State, rect, tx: &mut Tx| {
                if let Some(r) = rect {
                    s.open_agent_window_over(r, Target::Card(surface), tx);
                }
            });
        },
    )
}

fn text_of(s: &mut State) -> &mut TextEdit {
    &mut s.agent_text
}

impl State {
    /// What a window opened on the line holding `at` asks about: the answer on that line, if
    /// there is one, else a new ask from the line.
    pub(crate) fn line_target(&self, at: usize) -> Target {
        let ed = &self.notes.open().editor;
        match self.asks.answer_on_line(ed, at) {
            Some(id) => Target::Answer(id),
            None => Target::Line(at),
        }
    }

    /// Where an ask to change card `surface` goes: the answer it waits in, or the one on its
    /// line in the note, else a new ask from that line. `None` when the card is gone.
    pub(crate) fn card_place(&self, surface: &str) -> Option<CardPlace> {
        let open = self.notes.open();
        if let Some(id) = open.ui.places.get(surface) {
            return Some(CardPlace::Answer(id.clone()));
        }
        let pill = open.ui.pill_of(surface)?;
        let (r, _) = open.editor.doc.pills().find(|(_, id)| *id == pill)?;
        Some(match self.asks.answer_on_line(&open.editor, r.start) {
            Some(id) => CardPlace::Answer(id),
            None => CardPlace::Line(r.start),
        })
    }

    /// Asks an agent to change card `surface` as `request` says. True when it was asked.
    pub(crate) fn ask_card(&mut self, surface: &str, request: &str) -> bool {
        // What the user did in the card goes into the note first, so Discard and undo put back
        // the card as it was when they asked.
        self.flush_cards(std::time::Instant::now());
        let Some(place) = self.card_place(surface) else {
            return false;
        };
        let Some(card) = card_ask(&self.notes.open().ui, surface, true) else {
            return false;
        };
        match place {
            CardPlace::Answer(id) => self.asks.follow_up_on(&id, request, card),
            CardPlace::Line(at) => {
                // Only this card, as read above: the line's other cards stay behind.
                let with = AskAt {
                    cards: Cards::Only(card),
                    ..AskAt::request(request, None)
                };
                self.ask_at(at, with)
            }
        }
    }

    /// The name of the agent `target` would go to; `None` when no agent is set up.
    pub(crate) fn window_agent(&self, target: &Target) -> Option<String> {
        match target {
            Target::Answer(id) => Some(self.asks.follow_up_agent_of(id).to_owned()),
            Target::Card(surface) => match self.card_place(surface)? {
                CardPlace::Answer(id) => Some(self.asks.follow_up_agent_of(&id).to_owned()),
                CardPlace::Line(at) => {
                    let open = self.notes.open();
                    let made_by = open.ui.made_by(surface);
                    match self.asks.agent_for_card(&open.editor, at, made_by) {
                        Some((_, name)) => Some(name),
                        None if self.roster.agents.is_empty() => None,
                        None => Some(self.asks.running_default_name().to_owned()),
                    }
                }
            },
            Target::Mention(_, agent) => Some(
                self.roster
                    .agents
                    .iter()
                    .find(|a| &a.id == agent)
                    .map_or_else(|| agent.clone(), |a| a.name.clone()),
            ),
            Target::Line(at) => {
                let ed = &self.notes.open().editor;
                if let Some((_, name)) = self.asks.agent_for_line(ed, *at) {
                    return Some(name);
                }
                // The agent the ask goes to now: an old default still finishing its turns
                // after a switch in settings (by its last Settings name, even if it was removed
                // since), else the default.
                if self.roster.agents.is_empty() {
                    return None;
                }
                Some(self.asks.running_default_name().to_owned())
            }
        }
    }

    /// A follow-up in answer `id`. One that was about a card in the note gets the card as it is
    /// now, which may have changed since.
    pub(crate) fn follow_up_answer(&mut self, id: &str, request: &str, style: AnswerStyle) -> bool {
        self.flush_cards(std::time::Instant::now());
        self.asks.style = style;
        let ui = &self.notes.open().ui;
        let card = self
            .asks
            .cards_lent(id)
            .last()
            .filter(|c| ui.pill_of(c).is_some())
            .and_then(|c| card_ask(ui, c, false));
        match card {
            Some(card) => self.asks.follow_up_on(id, request, card),
            None => self.asks.follow_up(id, request),
        }
    }

    /// Opens the window at `at` for `target`, its field focused.
    pub(crate) fn open_agent_window(&mut self, at: PointerPress, target: Target, tx: &mut Tx) {
        self.open_agent_window_over([at.x, at.y, 0.0, 0.0], target, tx);
    }

    /// Opens the window hanging from `line` (`[x, y, w, h]` in window points: a point, or the
    /// caret line) for `target`, its field focused.
    fn open_agent_window_over(&mut self, line: [f32; 4], target: Target, tx: &mut Tx) {
        self.agent_text = TextEdit::new("");
        self.agent_text.focused = true;
        self.notes.open_mut().editor.doc.focused = false;
        self.picker = crate::mention::Picker::default();
        // The agent starts while the user types, so Send doesn't wait for it.
        if !matches!(target, Target::Answer(_))
            && let Some(agent) = crate::agent_picker::window_agent_id(self, &target)
        {
            self.asks.warm_named(&agent);
        }
        self.agent_window = Some(AgentWindow {
            at: (line[0], line[1]),
            line_h: line[3].max(0.0),
            target,
            note: self.notes.open_id(),
            command: None,
        });
        tx.focus(FIELD, false);
    }

    /// ⇧⌘Return: opens the window for the caret's line, or closes the one that's open. From the
    /// History view or Recently Deleted it goes back to the note first. Settings and the window
    /// for a command of the user's own keep what's being typed in them: nothing opens over those.
    /// True when it did either.
    pub(crate) fn toggle_agent_window(&mut self, tx: &mut Tx) -> bool {
        if self.agent_window.is_some() {
            self.close_agent_window(tx);
            return true;
        }
        if self.prefs.open || self.custom.is_some() {
            return false;
        }
        if self.history_view.is_some() {
            self.toggle_history();
        }
        self.trash.shown = false;
        let open = self.notes.open();
        let at = open.editor.doc.focus;
        // A board in place of the text has no line to ask from: the board is what's asked about.
        let target = match crate::board::showing(&open.ui) {
            Some(sf) => Target::Card(sf.id.clone()),
            None => self.line_target(at),
        };
        self.open_under_line(at, target, true, tx);
        true
    }

    /// Opens the window just under the note's line holding byte `at`, or at the page's top when
    /// the text isn't on the page (a board, the History view). A line scrolled out of view is
    /// scrolled back first, when `scroll`, so what's asked about shows.
    fn open_under_line(&self, at: usize, target: Target, scroll: bool, tx: &mut Tx) {
        let view = std::rc::Rc::new(std::cell::Cell::new([0.0; 4]));
        let seen = view.clone();
        tx.read_layout(PAGE, move |_: &mut State, r, _: &mut Tx| {
            seen.set(r.unwrap_or_default())
        });
        tx.text_line("note", at, move |s: &mut State, line, tx: &mut Tx| {
            let [vx, vy, vw, vh] = view.get();
            let Some(line) = line else {
                let x = vx + ((vw - WIDTH) / 2.0).max(0.0);
                return s.open_agent_window_over([x, vy, 0.0, 0.0], target, tx);
            };
            let [x, y, _, h] = line.rect;
            if !scroll || (y >= vy && y + h <= vy + vh) {
                return s.open_agent_window_over([x, y, 0.0, h], target, tx);
            }
            tx.read_scroll_offset(PAGE, move |s: &mut State, offset, tx: &mut Tx| {
                if let Some(pos) = offset {
                    let [ox, oy] = pos.offset;
                    // A third of the way down, with room for the window under it.
                    tx.scroll_to_instant(PAGE, ox, (oy + y - vy - vh / 3.0).max(0.0));
                }
                s.open_under_line(at, target, false, tx);
            });
        });
    }

    /// Opens the window for `target` just under the line kept in `picker_caret` (see
    /// `hang_from`).
    pub(crate) fn open_hung_window(&mut self, target: Target, tx: &mut Tx) {
        // Taken, so it never goes stale.
        let line = self.picker_caret.take().unwrap_or([0.0; 4]);
        self.open_agent_window_over([line[0], line[1], 0.0, line[3]], target, tx);
    }

    /// Send can go: there is text, or a command that can do without.
    fn can_send(&self) -> bool {
        !self.agent_text.text.trim().is_empty()
            || self
                .agent_window
                .as_ref()
                .and_then(|w| w.command.as_ref())
                .is_some_and(|(c, _)| !self.needs_words(c))
    }

    /// An agent picked in the @mention picker (its `@query` already taken out): opens the window
    /// just under the caret for agent `agent` (its id). Send asks that agent from the caret's
    /// line; a line whose answer is that agent's gets a follow-up instead.
    pub(crate) fn open_for_mention(&mut self, agent: &str, tx: &mut Tx) {
        let ed = &self.notes.open().editor;
        let at = ed.doc.focus;
        let target = match self.asks.answer_on_line(ed, at) {
            // The agent its follow-up reaches: after a switch in settings, the new default.
            Some(id) if self.asks.link_agent_of(&id).as_deref() == Some(agent) => {
                Target::Answer(id)
            }
            _ => Target::Mention(at, agent.to_owned()),
        };
        // The caret line the picker hung from, moved to where the `@` was when that caret was
        // drawn (see `pick_mention`).
        self.open_hung_window(target, tx);
    }

    /// Closes the window without sending, focus back in the note.
    pub(crate) fn close_agent_window(&mut self, tx: &mut Tx) {
        if self.agent_window.take().is_some() {
            self.asks.release_named_spare();
            self.back_to_note(tx);
        }
    }

    fn back_to_note(&mut self, tx: &mut Tx) {
        self.agent_text = TextEdit::new("");
        self.notes.open_mut().editor.doc.focused = true;
        tx.focus("note", false);
    }

    /// Send: asks with what was typed, then closes. Empty text sends nothing and keeps the
    /// window open. True when something was asked.
    pub(crate) fn send_agent_window(&mut self, tx: &mut Tx) -> bool {
        let asked = self.ask_from_window(tx);
        if self.agent_window.is_none() {
            // The ask took the session opened for the window, or went to one it had already.
            self.asks.release_named_spare();
        }
        asked
    }

    fn ask_from_window(&mut self, tx: &mut Tx) -> bool {
        let Some(w) = &self.agent_window else {
            return false;
        };
        let request = self.agent_text.text.trim().to_owned();
        if !self.can_send() {
            return false;
        }
        let (target, note, command) = (w.target.clone(), w.note, w.command.clone());
        if self.window_agent(&target).is_none() {
            return false;
        }
        self.agent_window = None;
        self.back_to_note(tx);
        if note != self.notes.open_id() {
            return false;
        }
        if let Some((cmd, at)) = command {
            return self.run_command(&cmd, &request, &[], &target, Some(at));
        }
        if let Some((cmd, words)) = commands::in_request(self, &request) {
            if let Some(style) = answer_style::of_command(&cmd) {
                self.set_answer_style(style);
                return !words.is_empty() && self.ask_target(target, &words);
            }
            let at = match target {
                Target::Line(at) | Target::Mention(at, _) => Some(at),
                Target::Answer(_) | Target::Card(_) => None,
            };
            return self.run_command(&cmd, &words, &[], &target, at);
        }
        self.ask_target(target, &request)
    }

    /// Asks `request` of what the window is about, answered as the note's asks are.
    fn ask_target(&mut self, target: Target, request: &str) -> bool {
        match target {
            Target::Line(at) => self.ask_at(at, AskAt::request(request, None)),
            Target::Mention(at, agent) => self.ask_at(at, AskAt::request(request, Some(&agent))),
            Target::Answer(id) => self.follow_up_answer(&id, request, self.answer_style()),
            Target::Card(surface) => self.ask_card(&surface, request),
        }
    }
}

/// The window, anchored at its point and kept inside the window: the agent's name, a one-line
/// field and Send; or, with no agent set up, a line that says so.
pub fn view(s: &State, look: &Look, system: System) -> Option<El> {
    let w = s.agent_window.as_ref()?;
    let dark = look.dark;
    let tint = block::accent(dark);
    let agent = s.window_agent(&w.target);
    let follow_up = matches!(w.target, Target::Answer(_));
    let on_card = matches!(w.target, Target::Card(_));
    let command = w.command.as_ref().map(|(c, _)| c);
    let label = match &agent {
        Some(name) if command.is_some() => {
            format!("/{} with {name}", command.map_or("", |c| c.name.as_str()))
        }
        Some(name) if on_card => format!("Change this card with {name}"),
        Some(name) if follow_up => format!("Follow up with {name}"),
        Some(name) => format!("Ask {name}"),
        None => "Ask an agent".to_owned(),
    };
    let mut panel = col()
        .key("agent-window")
        .role("dialog")
        .label(label)
        .w(WIDTH)
        .padding(10.0)
        .gap(8.0)
        .radius(RADIUS);
    panel = surface(panel, look, system)
        .modal_tx(true, |s: &mut State, tx: &mut Tx| s.close_agent_window(tx))
        // The page behind a modal hears no keys.
        .on_key_preview(crate::keys::agent_window_key);

    let Some(name) = agent else {
        panel = panel.child(
            text(crate::desktop::words(
                "No agent is set up. Add one in Settings (⌘,).",
            ))
            .key("agent-window-no-agent")
            .role("status")
            .font(NOTE)
            .color(look.secondary)
            .wrap(),
        );
        return Some(place(panel, w));
    };

    // Beside the name, so it's plain who gets the request.
    let face = crate::agent_picker::window_agent_id(s, &w.target)
        .map(|id| s.asks.face(&id))
        .unwrap_or_default();
    let mut head = row()
        .key("head")
        .gap(6.0)
        .items_center()
        .child(face.picture(16.0, dark));
    head = head.child(
        text(name.clone())
            .key("agent-window-agent")
            .font(SMALL)
            .color(look.secondary)
            .grow(1.0)
            .truncate(),
    );
    if let Some(c) = command {
        head = head.child(
            text(format!("/{}", c.name))
                .key("agent-window-command")
                .font(SMALL)
                .color(look.text),
        );
    } else if follow_up || on_card {
        head = head.child(
            text(if on_card {
                "Change this card"
            } else {
                "Follow-up"
            })
            .key("agent-window-follow-up")
            .font(NOTE)
            .color(look.secondary),
        );
    }

    // A choice of how it answers shows here too, where it can be changed.
    if command.is_none() && !on_card && s.answer_style() != AnswerStyle::Auto {
        head = head.child(answer_style::button(s, "agent-window-style", look));
    }

    let placeholder = if let Some(c) = command {
        c.hint.as_str()
    } else if on_card {
        "What should change?"
    } else if follow_up {
        "Ask about this answer"
    } else {
        "Ask about this line"
    };
    let ready = s.can_send();
    let field = row()
        .key("box")
        .grow(1.0)
        .min_w(0.0)
        .h(28.0)
        .px(8.0)
        .center_y()
        .radius(6.0)
        .fill(crate::shell::Chrome::new(dark).field)
        .child(
            text_input(&s.agent_text, FIELD_TEXT)
                .key(FIELD)
                .label(if on_card {
                    format!("Change for {name}")
                } else if follow_up {
                    format!("Follow-up for {name}")
                } else {
                    format!("Request for {name}")
                })
                .single_line()
                .grow(1.0)
                .min_w(0.0)
                .color(look.text)
                .placeholder(placeholder, look.secondary)
                .on_edit(text_of)
                .on_submit(|s: &mut State, tx: &mut Tx| {
                    s.send_agent_window(tx);
                }),
        );
    let send = row()
        .key("agent-window-send")
        .role("button")
        .label("Send")
        .focusable(true)
        .press_on_return()
        .disabled(!ready)
        .h(28.0)
        .px(12.0)
        .center_y()
        .radius(6.0)
        .fill(if ready {
            send_fill(dark)
        } else {
            tint.alpha(if dark { 0.25 } else { 0.18 })
        })
        .child(text("Send").font(SMALL).color(if ready {
            rune::Color::WHITE
        } else {
            rune::Color::WHITE.alpha(0.8)
        }))
        .on_press(|s: &mut State, tx: &mut Tx| {
            s.send_agent_window(tx);
        });
    panel = panel.child(head).child(
        row()
            .key("ask")
            .gap(8.0)
            .items_center()
            .child(field)
            .child(send),
    );
    if command.is_some_and(|c| !s.needs_words(c)) {
        panel = panel.child(
            text("Leave it empty to work from this note.")
                .key("agent-window-empty-ok")
                .font(NOTE)
                .color(look.secondary),
        );
    }
    // The agent's model, effort and access: a small line under the text box.
    if let Some(pick) = crate::agent_picker::window_row(s, &w.target, dark) {
        panel = panel.child(pick.mt(-2.0));
    }
    Some(place(panel, w))
}

/// Send's fill. In dark mode the agent's light accent leaves white text at about 2.5:1, so Send
/// takes a deeper blue of the same hue there, where white reads at about 5.7:1 (4.5:1 is the
/// floor for text this size). Light mode keeps the accent (about 5:1).
pub(crate) fn send_fill(dark: bool) -> rune::Color {
    if dark {
        rune::color::oklch(0.52, 0.16, 265.0)
    } else {
        block::accent(false)
    }
}

/// The window's corner radius.
const RADIUS: f32 = 14.0;

/// The system's display settings the window follows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct System {
    /// Reduce Transparency: the window is solid, as no blur is drawn under it.
    pub reduced_transparency: bool,
    /// Increase Contrast: the window is solid, with a stronger edge.
    pub increased_contrast: bool,
}

/// The window's surface: liquid glass, or with Reduce Transparency or Increase Contrast on, a
/// solid card, so the note's text never shows through behind the window's own.
pub(crate) fn surface(panel: El, look: &Look, system: System) -> El {
    if !(system.reduced_transparency || system.increased_contrast) {
        return glass(panel, look.dark);
    }
    let theme = rune::tok::theme(look.dark);
    let edge = match (system.increased_contrast, look.dark) {
        (true, true) => look.secondary.alpha(0.9),
        (true, false) => look.secondary.alpha(0.75),
        (false, true) => look.secondary.alpha(0.35),
        (false, false) => look.secondary.alpha(0.22),
    };
    panel
        .fill(theme.card)
        .border(if system.increased_contrast { 1.5 } else { 1.0 }, edge)
        .box_shadow(Shadow {
            x: 0.0,
            y: 4.0,
            blur: 18.0,
            spread: 0.0,
            color: crate::toolbar::Glass::new(look.dark).shadow,
            inset: false,
        })
}

/// The window's liquid glass, as the note's toolbar has it ([`crate::toolbar`]): a blur of the
/// note under it, a translucent tint, a top-lit rim, a soft shadow and a thin shine under its top
/// edge. The tint is thicker than the toolbar's (72% light and 76% dark, where the toolbar's is
/// 62%), so the window's own text stays easy to read over the note's.
fn glass(panel: El, dark: bool) -> El {
    let g = crate::toolbar::Glass::new(dark);
    panel
        .backdrop_blur(BackdropBlur::new(18.0).saturate(1.8))
        .fill(g.tint.alpha(if dark { 0.76 } else { 0.72 }))
        .border_gradient(1.0, g.rim_top, g.rim_bottom)
        .box_shadow(Shadow {
            x: 0.0,
            y: 4.0,
            blur: 18.0,
            spread: 0.0,
            color: g.shadow,
            inset: false,
        })
        .box_shadow(Shadow {
            x: 0.0,
            y: 1.0,
            blur: 2.0,
            spread: 0.0,
            color: g.shine,
            inset: true,
        })
}

/// Hangs the window under its point or line, flipped above it and shifted to stay inside the
/// window.
fn place(panel: El, w: &AgentWindow) -> El {
    panel.anchored_rect(
        [w.at.0, w.at.1, 0.0, w.line_h],
        Side::Bottom,
        Align::Start,
        4.0,
    )
}

#[cfg(test)]
#[path = "agent_window_tests.rs"]
mod tests;
