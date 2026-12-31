//! The formatting toolbar in the window: where its capsules sit, and what its buttons do.

use super::*;
use crate::notes::Notes;
use crate::test_support::{self, app_window};
use rune::{KeyPlatform, Runtime};

fn rt(md: &str) -> Runtime<State> {
    let mut s = State {
        notes: Notes::from_markdown(&[md]),
        ..State::default()
    };
    s.notes.open_mut().editor.doc.focused = true;
    let mut rt = app_window(s, (1000.0, 680.0), 2.0);
    rt.on_key = Some(on_key);
    rt.set_key_platform(KeyPlatform::Mac);
    settle(&mut rt);
    rt
}

fn settle(rt: &mut Runtime<State>) {
    test_support::settle(rt, 30);
}

fn rect(rt: &Runtime<State>, key: &str) -> [f32; 4] {
    rt.elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some(key))
        .unwrap_or_else(|| panic!("{key} is on screen"))
        .rect
}

fn md(rt: &Runtime<State>) -> String {
    rt.state.notes.open().editor.to_markdown()
}

fn caret(rt: &mut Runtime<State>, at: usize) {
    rt.state.notes.open_mut().editor.doc.set_caret(at);
    settle(rt);
}

#[test]
fn the_capsules_sit_on_the_bars_line_clear_of_the_windows_controls() {
    let mac = titlebar().mac_chrome(rune::Chrome::DEFAULT);
    let lights = mac.traffic_light_rects().expect("traffic lights");
    let end = lights[2][0] + lights[2][2];
    let mut rt = rt("milk\n");
    rt.set_chrome_insets(rune::ChromeInsets::new(end, 0.0, titlebar().height()));
    settle(&mut rt);
    let middle = titlebar().height() / 2.0;
    for shown in [true, false] {
        if rt.state.sidebar != shown {
            rt.update(|s, _| s.toggle_sidebar());
            settle(&mut rt);
        }
        for key in [
            "format-tools",
            "note-tools",
            toolbar::FORMAT_KEY,
            "format-checklist",
            "format-table",
            "format-attach",
            "history",
        ] {
            let r = rect(&rt, key);
            let centre = r[1] + r[3] / 2.0;
            assert!(
                (centre - middle).abs() <= 0.5,
                "{key} is centred at {centre}, the bar's line at {middle} (sidebar {shown})"
            );
        }
        let tools = rect(&rt, "format-tools");
        let new_note = rect(&rt, "new-note");
        if shown {
            assert!(
                tools[0] >= shell::SIDEBAR_W,
                "the capsule starts on the page"
            );
        } else {
            assert!(
                tools[0] >= new_note[0] + new_note[2] && tools[0] > end,
                "the capsule starts after New Note and the traffic lights"
            );
        }
        // History sits in the trailing capsule, at the window's far end.
        let note_tools = rect(&rt, "note-tools");
        let history = rect(&rt, "history");
        assert!(
            history[0] >= note_tools[0] && history[0] + history[2] <= note_tools[0] + note_tools[2]
        );
        assert!(note_tools[0] + note_tools[2] <= 1000.0);
    }
}

#[test]
fn checklist_and_table_buttons_change_the_note_and_keep_it_typing() {
    let mut rt = rt("milk\n");
    caret(&mut rt, 2);
    rt.click("format-checklist");
    settle(&mut rt);
    assert_eq!(md(&rt), "- [ ] milk\n");
    assert!(
        rt.state.notes.open().editor.doc.focused,
        "the note keeps the keys"
    );
    rt.click("format-checklist");
    settle(&mut rt);
    assert_eq!(md(&rt), "milk\n");
    rt.click("format-table");
    settle(&mut rt);
    assert!(
        md(&rt).starts_with("milk\n|"),
        "a table after the line: {}",
        md(&rt)
    );
    assert!(
        rt.state.notes.open().editor.cell.at.is_some(),
        "the table's first cell takes the caret"
    );
}

#[test]
fn the_aa_menu_hangs_from_its_button_and_formats_the_line() {
    let mut rt = rt("Trip\n");
    caret(&mut rt, 1);
    rt.click(toolbar::FORMAT_KEY);
    settle(&mut rt);
    let menu = rt.popup_menu().expect("the Aa menu is open");
    assert!(menu.find("body").is_some_and(|i| i.is_checked()));
    assert!(menu.find("strike").is_some());
    rt.resolve_popup(Some("title")).expect("picked");
    settle(&mut rt);
    assert_eq!(md(&rt), "# Trip\n");
    assert!(
        rt.state.notes.open().editor.doc.focused,
        "the note keeps the keys"
    );
    // Closing the menu without a pick changes nothing.
    rt.click(toolbar::FORMAT_KEY);
    settle(&mut rt);
    rt.resolve_popup(None).expect("closed");
    settle(&mut rt);
    assert_eq!(md(&rt), "# Trip\n");
}

#[test]
fn the_formatting_capsule_leaves_with_the_text() {
    let mut rt = rt("milk\n");
    assert!(rt.find("format-tools").is_some());
    rt.click("history");
    settle(&mut rt);
    assert!(rt.state.history_view.is_some());
    assert!(
        rt.find("format-tools").is_none(),
        "no formatting over History"
    );
    assert!(
        rt.find("note-tools").is_some(),
        "History's own button stays"
    );
}

/// At the window's smallest size, with the sidebar and the Text/Board toggle showing, the
/// formatting capsule shrinks to Aa so History and the toggle stay on screen. Aa's menu then has
/// the other three.
#[test]
fn a_narrow_window_keeps_history_on_screen() {
    let mut s = State::default();
    let (_, scene) = scenes::ALL
        .iter()
        .find(|(n, _)| *n == "board-text")
        .expect("the board-text scene");
    scene(&mut s);
    let mut rt = app_window(s, (520.0, 360.0), 2.0);
    settle(&mut rt);
    assert!(rt.state.sidebar);
    for key in ["history", "show-board", "show-text", toolbar::FORMAT_KEY] {
        let r = rect(&rt, key);
        assert!(
            r[0] + r[2] <= 520.0 && r[0] >= shell::SIDEBAR_W,
            "{key} at {r:?}"
        );
    }
    assert!(
        rt.find("format-table").is_none(),
        "the capsule shows Aa alone"
    );
    let tools = rect(&rt, "format-tools");
    let view_r = rect(&rt, "view");
    assert!(
        tools[0] + tools[2] <= view_r[0],
        "the capsule and the toggle don't overlap"
    );
    rt.click(toolbar::FORMAT_KEY);
    settle(&mut rt);
    let menu = rt.popup_menu().expect("the Aa menu is open");
    for id in ["checklist", "table", "attach"] {
        assert!(menu.find(id).is_some(), "{id} is in the menu");
    }
    for id in ["checklist", "table"] {
        let item = menu.find(id).expect("in the menu");
        assert!(
            item.key_equivalent_shortcut().is_some(),
            "{id} shows its keys"
        );
    }
    rt.resolve_popup(Some("checklist")).expect("picked");
    settle(&mut rt);
    assert!(md(&rt).contains("- [ ] "), "{}", md(&rt));
}

/// With Reduce Transparency or Increase Contrast on, every capsule is solid: an opaque fill and
/// no blur, so the page can't show through. Otherwise they stay glass.
#[test]
fn reduce_transparency_and_increase_contrast_make_the_capsules_solid() {
    for dark in [false, true] {
        for (reduce, contrast) in [(false, false), (true, false), (false, true), (true, true)] {
            let mut r = rt("Groceries\n\nMilk\n");
            r.update(|s, _| s.dark = Some(dark));
            r.set_system_reduced_transparency(reduce);
            r.set_system_increased_contrast(contrast);
            settle(&mut r);
            for key in ["format-tools", "note-tools"] {
                let e = r
                    .elements()
                    .into_iter()
                    .find(|e| e.key.as_deref() == Some(key))
                    .unwrap_or_else(|| panic!("{key} is on screen"));
                let what = format!("{key}, dark {dark}, reduce {reduce}, contrast {contrast}");
                if reduce || contrast {
                    assert!(e.fill.a > 0.99, "{what}: solid, {:?}", e.fill);
                    assert_eq!(e.backdrop_blur, 0.0, "{what}: no blur");
                } else {
                    assert!(e.fill.a < 0.9, "{what}: glass, {:?}", e.fill);
                    assert!(e.backdrop_blur > 0.0, "{what}: blurs the page");
                }
            }
        }
    }
}
