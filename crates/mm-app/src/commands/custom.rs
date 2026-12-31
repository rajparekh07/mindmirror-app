//! `/custom`: the window that makes, changes and deletes the user's own slash commands.
//!
//! A command is a name and a prompt. `{input}` in the prompt stands for what the command is
//! about: the words typed after it, else its line, the selection or the note. The window lists
//! the commands there are, to pick one to change. They're kept in the settings file
//! (`mm_settings::Settings::commands`), so they're there again after a restart and an agent's
//! edits never reach them.
//!
//! A name a built-in command has is refused, and so is one another of the user's own has. A click
//! outside the window doesn't close it, so a prompt half written isn't lost to a stray click; Esc
//! and Cancel do.

use rune::{El, ScrollSpec, TextEdit, TextStyle, Tx, col, el, row, text, text_input};

use super::{CUSTOM, INPUT, builtin};
use crate::State;
use crate::agent_window::{System, send_fill, surface};
use crate::ask::block;
use crate::editor::Look;
use crate::shell::Chrome;

/// The window's width.
pub const WIDTH: f32 = 440.0;
const TOP: f32 = 84.0;
/// The name field, for focus.
pub const NAME: &str = "custom-name";
/// The prompt field, for focus.
pub const PROMPT: &str = "custom-prompt";
/// The most of the user's commands listed at once; the rest scroll.
const LIST_H: f32 = 116.0;

const HEADING: TextStyle = TextStyle::new(14.0, 700.0).lh(18.0);
const LABEL: TextStyle = TextStyle::new(12.0, 600.0).lh(16.0);
const NOTE: TextStyle = TextStyle::new(12.0, 400.0).lh(16.0);
const FIELD: TextStyle = TextStyle::new(13.0, 400.0).lh(18.0);

/// The open window.
#[derive(Clone, Debug, Default)]
pub struct Window {
    /// The command being changed: its place in the settings' list, and the name it's kept under.
    /// `None` for a new one.
    pub editing: Option<(usize, String)>,
    pub name: TextEdit,
    pub prompt: TextEdit,
    /// Why it couldn't be saved.
    pub problem: Option<String>,
    /// Delete was pressed once and asks again.
    pub deleting: bool,
}

/// Opens the window for a new command, `name` filled in. The name of one of the user's own opens
/// that one.
pub fn open(s: &mut State, name: &str, tx: &mut Tx) {
    s.notes.open_mut().editor.doc.focused = false;
    s.agent_window = None;
    s.asks.release_named_spare();
    let known = mm_settings::command_name(name)
        .and_then(|n| s.prefs.settings().commands.iter().position(|c| c.name == n));
    if let Some(known) = known {
        edit(s, known, tx);
        return;
    }
    let mut w = Window {
        name: field(name.trim().trim_start_matches('/')),
        prompt: field(""),
        ..Window::default()
    };
    let focus = if name.trim().is_empty() { NAME } else { PROMPT };
    w.name.focused = focus == NAME;
    w.prompt.focused = focus == PROMPT;
    s.custom = Some(w);
    tx.focus(focus, false);
}

fn field(text: &str) -> TextEdit {
    let mut e = TextEdit::new(text);
    e.set_caret(text.len());
    e
}

/// Fills the window with the user's command at `at` in the settings' list, to change it.
fn edit(s: &mut State, at: usize, tx: &mut Tx) {
    let Some(c) = s.prefs.settings().commands.get(at) else {
        return;
    };
    let mut w = Window {
        editing: Some((at, c.name.clone())),
        name: field(&c.name),
        prompt: field(&c.prompt),
        ..Window::default()
    };
    w.prompt.focused = true;
    s.custom = Some(w);
    tx.focus(PROMPT, false);
}

/// Closes the window without saving, focus back in the note.
pub fn close(s: &mut State, tx: &mut Tx) {
    if s.custom.take().is_some() {
        s.notes.open_mut().editor.doc.focused = true;
        tx.focus("note", false);
    }
}

/// Where the command being changed is in the settings' list now (`None` for a new one), or why it
/// can't be changed: it isn't there any more.
fn place(s: &State, w: &Window) -> Result<Option<usize>, String> {
    let Some((at, name)) = &w.editing else {
        return Ok(None);
    };
    let there = s.prefs.settings().commands.get(*at);
    if there.is_none_or(|c| c.name != *name) {
        return Err(format!("/{name} changed meanwhile. Pick it again below."));
    }
    Ok(Some(*at))
}

/// What the fields hold, as a command: its place in the list, name and prompt, or why it can't be
/// saved.
fn read(s: &State, w: &Window) -> Result<(Option<usize>, String, String), String> {
    let at = place(s, w)?;
    if w.name.text.trim().trim_start_matches('/').trim().is_empty() {
        return Err("Give it a name to type after the slash.".into());
    }
    let Some(name) = mm_settings::command_name(&w.name.text) else {
        return Err(format!(
            "A name is letters, digits, - and _, {} at most.",
            mm_settings::MAX_COMMAND_NAME
        ));
    };
    let own = &s.prefs.settings().commands;
    let kept = at.is_some_and(|i| own[i].name == name);
    let built_in = name == CUSTOM
        || builtin::BUILTINS.iter().any(|b| b.name == name)
        || crate::answer_style::commands().any(|c| c.name == name);
    // One that had the name before mindmirror did keeps it.
    if built_in && !kept {
        return Err(format!("/{name} is built in. Pick another name."));
    }
    // Two of one name can only come from a settings file changed by hand.
    if own
        .iter()
        .enumerate()
        .any(|(i, c)| c.name == name && Some(i) != at)
    {
        return Err(if kept {
            format!("You have another /{name}. Pick another name, or delete one of them.")
        } else {
            format!("You already have /{name}. Pick another name.")
        });
    }
    let prompt = w.prompt.text.trim();
    if prompt.is_empty() {
        return Err("Say what the agent should do.".into());
    }
    if prompt.chars().count() > mm_settings::MAX_COMMAND_PROMPT {
        return Err(format!(
            "That's too long: {} characters at most.",
            mm_settings::MAX_COMMAND_PROMPT
        ));
    }
    Ok((at, name, prompt.to_owned()))
}

/// Save: keeps the command in settings and closes. What can't be saved says why and stays open.
pub fn save(s: &mut State, tx: &mut Tx) {
    let Some(w) = &s.custom else { return };
    let kept = read(s, w).and_then(|(at, name, prompt)| {
        if s.prefs.file.settings.put_command(at, &name, &prompt) {
            Ok(())
        } else {
            Err(format!("You already have /{name}. Pick another name."))
        }
    });
    match kept {
        Ok(()) => {
            s.save_settings();
            close(s, tx);
        }
        Err(why) => say(s, why),
    }
}

fn say(s: &mut State, why: String) {
    if let Some(w) = &mut s.custom {
        w.problem = Some(why);
    }
}

/// Delete: asks once more, then takes the command out of settings.
fn delete(s: &mut State, tx: &mut Tx) {
    let Some(w) = &mut s.custom else { return };
    if w.editing.is_none() {
        return;
    }
    if !w.deleting {
        w.deleting = true;
        return;
    }
    let Some(w) = &s.custom else { return };
    let at = match place(s, w) {
        Ok(Some(at)) => at,
        Ok(None) => return,
        Err(why) => return say(s, why),
    };
    s.prefs.file.settings.remove_command(at);
    s.save_settings();
    open(s, "", tx);
}

fn button(key: &str, label: &str, c: &Chrome, f: fn(&mut State, &mut Tx)) -> El {
    row()
        .key(key)
        .role("button")
        .label(label.to_owned())
        .focusable(true)
        .press_on_return()
        .h(28.0)
        .px(12.0)
        .center_y()
        .radius(6.0)
        .hover(c.hover)
        .press(c.press)
        .on_press(f)
        .child(text(label.to_owned()).font(LABEL).color(c.text))
}

/// The window, in the middle of a window of `size`. In one too low for it, it scrolls.
pub fn view(s: &State, look: &Look, system: System, size: (f32, f32)) -> Option<El> {
    let (width, height) = size;
    let panel_w = WIDTH.min(width - 24.0);
    let top = TOP.min(((height - 560.0) / 2.0).max(8.0));
    let w = s.custom.as_ref()?;
    let dark = look.dark;
    let c = Chrome::new(dark);
    let tint = block::accent(dark);
    let title = match &w.editing {
        Some((_, n)) => format!("Change /{n}"),
        None => "New command".to_owned(),
    };
    let mut panel = col().key("custom-body").w_full().padding(16.0).gap(10.0);
    let name = row()
        .key("name-box")
        .w_full()
        .h(30.0)
        .px(8.0)
        .gap(1.0)
        .center_y()
        .radius(6.0)
        .fill(c.field)
        .child(text("/").font(FIELD).color(look.secondary).a11y_hidden())
        .child(
            text_input(&w.name, FIELD)
                .key(NAME)
                .label("Name")
                .single_line()
                .grow(1.0)
                .min_w(0.0)
                .color(look.text)
                .placeholder("standup", look.secondary)
                .on_edit(|s: &mut State| &mut custom(s).name)
                .on_submit(|_: &mut State, tx: &mut Tx| tx.focus(PROMPT, false)),
        );
    let prompt = col()
        .key("prompt-box")
        .w_full()
        .h(132.0)
        .radius(6.0)
        .fill(c.field)
        .child(
            col()
                .key("prompt-scroll")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .scroll(ScrollSpec::default())
                .child(
                    text_input(&w.prompt, FIELD)
                        .key(PROMPT)
                        .label("What the agent should do")
                        .w_full()
                        .min_h(132.0)
                        .px(8.0)
                        .py(7.0)
                        .color(look.text)
                        .return_inserts_newline(true)
                        .indent_with_tab(false)
                        .placeholder(
                            "Write my standup from this note: what I did, what's next, what's \
                             in the way. One line each.",
                            look.secondary,
                        )
                        .on_edit(|s: &mut State| &mut custom(s).prompt)
                        .on_submit(save),
                ),
        );
    panel = panel
        .child(
            text(title.clone())
                .key("custom-title")
                .role("heading")
                .font(HEADING)
                .color(look.text),
        )
        .child(labelled("Name", name, look))
        .child(labelled("What the agent should do", prompt, look))
        .child(
            text(format!(
                "Type {INPUT} where the words after the command should go, as in “A recipe for \
                 {INPUT}”. Without it, the command works on the line, the selection or the note."
            ))
            .key("custom-help")
            .font(NOTE)
            .color(look.secondary)
            .wrap(),
        );
    if let Some(why) = &w.problem {
        panel = panel.child(
            text(why.as_str())
                .key("custom-problem")
                .role("status")
                .font(LABEL)
                .color(crate::settings::danger(dark))
                .wrap(),
        );
    }
    let mut buttons = row().key("custom-buttons").w_full().gap(8.0).items_center();
    if let Some((_, n)) = &w.editing {
        let label = if w.deleting {
            format!("Delete /{n} for good?")
        } else {
            "Delete".to_owned()
        };
        buttons = buttons.child(
            row()
                .key("custom-delete")
                .role("button")
                .label(label.clone())
                .focusable(true)
                .press_on_return()
                .h(28.0)
                .px(12.0)
                .ml(-12.0)
                .center_y()
                .radius(6.0)
                .hover(c.hover)
                .press(c.press)
                .on_press(delete)
                .child(text(label).font(LABEL).color(crate::settings::danger(dark))),
        );
    }
    buttons = buttons
        .child(el().grow(1.0))
        .child(button("custom-cancel", "Cancel", &c, close))
        .child(
            row()
                .key("custom-save")
                .role("button")
                .label("Save")
                .focusable(true)
                .press_on_return()
                .h(28.0)
                .px(14.0)
                .center_y()
                .radius(6.0)
                .fill(send_fill(dark))
                .on_press(save)
                .child(text("Save").font(LABEL).color(rune::Color::WHITE)),
        );
    panel = panel.child(buttons);

    let own = &s.prefs.settings().commands;
    if !own.is_empty() {
        let mut list = col()
            .key("custom-list")
            .role("listbox")
            .label("Your commands");
        for (i, o) in own.iter().enumerate() {
            let on = w.editing.as_ref().is_some_and(|(at, _)| *at == i);
            let line = crate::settings::one_line(&o.prompt);
            let mut r = row()
                .key(format!("own-{i}"))
                .role("option")
                .label(format!("Change /{}", o.name))
                .a11y_selected(on)
                .focusable(true)
                .press_on_return()
                .w_full()
                .px(8.0)
                .py(5.0)
                .gap(8.0)
                .items_center()
                .radius(6.0)
                .hover(c.hover)
                .press(c.press)
                .on_press(move |s: &mut State, tx: &mut Tx| edit(s, i, tx))
                .child(
                    text(format!("/{}", crate::settings::one_line(&o.name)))
                        .font(LABEL)
                        .color(look.text)
                        .a11y_hidden(),
                )
                .child(
                    text(line)
                        .font(NOTE)
                        .color(look.secondary)
                        .grow(1.0)
                        .min_w(0.0)
                        .truncate()
                        .a11y_hidden(),
                );
            if on {
                r = r.fill(tint.alpha(if dark { 0.22 } else { 0.12 }));
            }
            list = list.child(r);
        }
        panel = panel
            .child(el().w_full().h(1.0).fill(look.secondary.alpha(0.2)))
            .child(
                text("Your commands")
                    .font(LABEL)
                    .color(look.secondary)
                    .a11y_hidden(),
            )
            .child(
                // Rows line up with the fields; their highlight reaches past them.
                list.scroll(ScrollSpec::default())
                    .w(panel_w - 16.0)
                    .max_h(LIST_H)
                    .min_h(0.0)
                    .ml(-8.0),
            );
    }
    let window = col()
        .key("custom")
        .role("dialog")
        .label(title)
        .w(panel_w)
        .max_h(height - top - 8.0)
        .radius(14.0)
        .child(panel.scroll(ScrollSpec::default()).min_h(0.0));
    let x = ((width - panel_w) / 2.0).max(0.0).round();
    Some(
        surface(window, look, system)
            .modal_tx(false, |s: &mut State, tx: &mut Tx| close(s, tx))
            .absolute(x, top),
    )
}

fn labelled(label: &'static str, field: El, look: &Look) -> El {
    col()
        .w_full()
        .gap(4.0)
        .child(text(label).font(LABEL).color(look.secondary).a11y_hidden())
        .child(field)
}

/// The open window's fields. The view draws them only while it's open; a stray edit after that
/// goes nowhere.
fn custom(s: &mut State) -> &mut Window {
    s.custom.get_or_insert_with(Window::default)
}
