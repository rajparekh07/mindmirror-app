//! What the app's headless tests share: a window on a `State`, frames, keys, looking an element
//! up by its key, and agent links that record what they were sent. Each test file keeps its own
//! notes and state, and says how large its window is and how many frames it waits.

use std::cell::RefCell;
use std::rc::Rc;

use mm_acp::PromptBlock;
use rune::{Env, Key, KeyEvent, Mods, Runtime};

use crate::ask::{AgentLink, ToAgent};
use crate::page::view;
use crate::state::State;

/// The app's window on `s`, `size` points at `scale`, in light mode. No frame has run, and the
/// key handler, the key platform and `poll` are the caller's to set.
pub fn app_window(s: State, size: (f32, f32), scale: f32) -> Runtime<State> {
    let env = Env {
        system_dark: false,
        scale,
    };
    Runtime::new(s, view, size, env)
}

/// A first frame, then `frames` more at 60 a second.
pub fn settle(rt: &mut Runtime<State>, frames: usize) {
    rt.frame(0.0);
    for _ in 0..frames {
        rt.frame(1.0 / 60.0);
    }
}

/// A few frames, each running the app's poll as the window does.
pub fn polled_frames(rt: &mut Runtime<State>) {
    for i in 0..6 {
        rt.update(|s, tx| {
            crate::poll(s, 0.0, tx);
        });
        rt.frame(if i == 0 { 0.0 } else { 1.0 / 60.0 });
    }
}

/// Sends one key, then settles for `frames`.
pub fn key(rt: &mut Runtime<State>, key: Key, mods: Mods, frames: usize) {
    rt.key(KeyEvent { key, mods });
    settle(rt, frames);
}

/// Types `s` a character at a time, a newline as Return, settling for `frames` after each.
pub fn typ(rt: &mut Runtime<State>, s: &str, frames: usize) {
    for c in s.chars() {
        let k = if c == '\n' {
            Key::Enter
        } else {
            Key::Text(c.to_string())
        };
        key(rt, k, Mods::default(), frames);
    }
}

/// ⌘ on a Mac.
pub fn cmd() -> Mods {
    Mods {
        cmd: true,
        logo: true,
        ..Mods::default()
    }
}

/// Whether `key` is on screen: an element, link or highlight that isn't on its way out. `key` may
/// be a path such as `view/show-text`.
pub fn has(rt: &Runtime<State>, key: &str) -> bool {
    rt.find(key).is_some()
}

/// Whether an element keyed exactly `key` is in the tree, one on its way out included.
pub fn in_tree(rt: &Runtime<State>, key: &str) -> bool {
    rt.elements().iter().any(|e| e.key.as_deref() == Some(key))
}

/// The text blocks of a prompt.
pub fn texts(prompt: &[PromptBlock]) -> Vec<String> {
    prompt
        .iter()
        .filter_map(|b| match b {
            PromptBlock::Text(t) => Some(t.clone()),
            _ => None,
        })
        .collect()
}

/// What an agent link was sent.
pub type Sent = Rc<RefCell<Vec<ToAgent>>>;

/// An agent link that only records what it is sent.
pub struct Rec(pub Sent);

impl AgentLink for Rec {
    fn send(&mut self, msg: ToAgent) {
        self.0.borrow_mut().push(msg);
    }
}

/// What each link was sent: `""` for the default agent, else the agent's id.
pub type SentTo = Rc<RefCell<Vec<(String, ToAgent)>>>;

/// An agent link that records what it is sent under its agent's id.
pub struct RecFor(pub String, pub SentTo);

impl AgentLink for RecFor {
    fn send(&mut self, msg: ToAgent) {
        self.1.borrow_mut().push((self.0.clone(), msg));
    }
}
