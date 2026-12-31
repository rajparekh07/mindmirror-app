use super::*;
use crate::notes::Notes;
use crate::test_support::{self, app_window};
use rune::{Key, KeyEvent, KeyPlatform, Mods, Runtime};

fn rt(s: State) -> Runtime<State> {
    let mut rt = app_window(s, (1000.0, 680.0), 2.0);
    rt.on_key = Some(on_key);
    rt.set_key_platform(KeyPlatform::Mac);
    settle(&mut rt);
    rt
}

fn settle(rt: &mut Runtime<State>) {
    test_support::settle(rt, 60);
}

fn with_list() -> State {
    let mut s = State::default();
    with_notes(&mut s);
    s
}

/// Keys held on a Mac: ⌘ reports as `cmd` with `logo`.
fn mods(cmd: bool, ctrl: bool) -> Mods {
    Mods {
        cmd,
        logo: cmd,
        ctrl,
        ..Mods::default()
    }
}

fn press(rt: &mut Runtime<State>, c: char, m: Mods) {
    rt.key(KeyEvent {
        key: Key::Command(c),
        mods: m,
    });
    settle(rt);
}

#[test]
fn the_empty_window_shows_the_list_and_the_page() {
    let rt = rt(State::default());
    for key in [
        "window", "sidebar", "search", "list", "main", "page", "note",
    ] {
        assert!(rt.find(key).is_some(), "{key} is on screen");
    }
    assert!(rt.find("note-0").is_some(), "the one empty note has a row");
}

/// The bar's buttons sit on the middle line of the titlebar, where macOS centres the traffic
/// lights, with the sidebar shown and hidden.
#[test]
fn the_bar_buttons_sit_on_the_traffic_lights_line() {
    let middle = titlebar().height() / 2.0;
    let mut rt = rt(with_list());
    let check = |rt: &Runtime<State>, keys: &[&str]| {
        for key in keys {
            let r = rt
                .elements()
                .into_iter()
                .find(|e| e.key.as_deref() == Some(*key))
                .unwrap_or_else(|| panic!("{key} is on screen"))
                .rect;
            let centre = r[1] + r[3] / 2.0;
            assert!(
                (centre - middle).abs() <= 0.5,
                "{key} is centred at {centre}, the traffic lights at {middle}"
            );
        }
    };
    check(&rt, &["toggle-sidebar", "new-note"]);
    rt.update(|s, _| s.toggle_sidebar());
    settle(&mut rt);
    assert!(!rt.state.sidebar);
    check(&rt, &["toggle-sidebar", "new-note"]);
}

/// On a Mac the traffic lights sit where the titlebar puts them, on the bar's line. The
/// sidebar button starts clear of the green one, with Notes' gap, and shares their middle
/// line, with the sidebar shown and hidden.
#[test]
fn the_bar_buttons_start_clear_of_the_traffic_lights() {
    // Where macOS draws the lights for this titlebar, as the window does.
    let mac = titlebar().mac_chrome(rune::Chrome::DEFAULT);
    let lights = mac
        .traffic_light_rects()
        .expect("the window has traffic lights");
    let zoom = lights[2];
    let (end, middle) = (zoom[0] + zoom[2], zoom[1] + zoom[3] / 2.0);
    assert_eq!(end, mac.titlebar_inset());
    assert!((middle - titlebar().height() / 2.0).abs() <= 0.5);

    let mut rt = rt(with_list());
    rt.set_chrome_insets(rune::ChromeInsets::new(end, 0.0, titlebar().height()));
    settle(&mut rt);
    let rect = |rt: &Runtime<State>, key: &str| {
        rt.elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some(key))
            .unwrap_or_else(|| panic!("{key} is on screen"))
            .rect
    };
    for shown in [true, false] {
        if rt.state.sidebar != shown {
            rt.update(|s, _| s.toggle_sidebar());
            settle(&mut rt);
        }
        let button = rect(&rt, "toggle-sidebar");
        assert!(
            button[0] >= end + shell::AFTER_CONTROLS - 0.5,
            "sidebar {shown}: the button starts at {}, the green light ends at {end}",
            button[0]
        );
        let centre = button[1] + button[3] / 2.0;
        assert!(
            (centre - middle).abs() <= 0.5,
            "sidebar {shown}: the button's middle is {centre}, the lights' {middle}"
        );
    }
}

#[test]
fn the_sidebar_sits_left_of_the_page_at_notes_width() {
    let rt = rt(with_list());
    let side = rt.presented("sidebar").expect("sidebar drawn").0;
    let main = rt.presented("main").expect("page column drawn").0;
    assert_eq!(side[0], 0.0);
    assert_eq!(side[2], shell::SIDEBAR_W);
    assert!(
        main[0] >= side[0] + side[2],
        "the page starts after the list"
    );
    // The page is centred in its column and no wider than a comfortable line.
    let page = rt.presented("page").expect("page drawn").0;
    assert!(page[2] <= 680.0);
    let left = page[0] - main[0];
    let right = main[0] + main[2] - (page[0] + page[2]);
    assert!((left - right).abs() < 1.0, "centred: {left} vs {right}");
}

#[test]
fn hiding_the_sidebar_gives_the_page_the_whole_window() {
    let mut rt = rt(with_list());
    rt.click("toggle-sidebar");
    settle(&mut rt);
    assert!(!rt.state.sidebar);
    assert!(rt.find("sidebar").is_none(), "the list is gone");
    let main = rt.presented("main").expect("page column drawn").0;
    assert_eq!(main[0], 0.0);
    assert_eq!(main[2], 1000.0);
    // Its buttons moved to the page's bar; the toggle there brings the list back.
    assert!(rt.find("new-note").is_some());
    rt.click("toggle-sidebar");
    settle(&mut rt);
    assert!(rt.state.sidebar);
    assert!(rt.find("sidebar").is_some());
}

#[test]
fn ctrl_cmd_s_shows_and_hides_the_sidebar() {
    let mut rt = rt(with_list());
    press(&mut rt, 's', mods(true, true));
    assert!(!rt.state.sidebar);
    press(&mut rt, 's', mods(true, true));
    assert!(rt.state.sidebar);
    // Plain Cmd+S isn't ours.
    press(&mut rt, 's', mods(true, false));
    assert!(rt.state.sidebar);
}

#[test]
fn off_macos_ctrl_s_stays_save_and_ctrl_alt_s_toggles() {
    let mut rt = rt(with_list());
    rt.set_key_platform(KeyPlatform::Linux);
    // Ctrl is the primary key there: Ctrl+S reports as { cmd, ctrl }.
    press(&mut rt, 's', mods(false, true).union(Mods::CMD));
    assert!(rt.state.sidebar, "Ctrl+S isn't the sidebar's");
    press(
        &mut rt,
        's',
        mods(false, true).union(Mods::CMD).union(Mods::ALT),
    );
    assert!(!rt.state.sidebar);
    press(&mut rt, 'n', mods(false, true).union(Mods::CMD));
    assert_eq!(rt.state.notes.open().title(), "New Note");
}

#[test]
fn arrow_keys_in_the_list_open_the_next_and_previous_note() {
    let mut rt = rt(with_list());
    let first = rt.state.notes.open_id();
    rt.focus_by_role_in("list", "option", "Weekend in Lisbon");
    settle(&mut rt);
    rt.key(KeyEvent {
        key: Key::Down,
        mods: Mods::default(),
    });
    settle(&mut rt);
    assert_eq!(rt.state.notes.open().title(), "Groceries");
    rt.key(KeyEvent {
        key: Key::Up,
        mods: Mods::default(),
    });
    settle(&mut rt);
    assert_eq!(rt.state.notes.open_id(), first);
}

#[test]
fn rows_show_each_notes_title_and_preview_with_the_open_one_selected() {
    let rt = rt(with_list());
    let rows = rt.find_all_by_role_in("list", "option", "Groceries");
    assert_eq!(rows.len(), 1, "the Groceries row is listed by its title");
    let open = rt
        .find_all_by_role_in("list", "option", "Weekend in Lisbon")
        .len();
    assert_eq!(open, 1);
    assert_eq!(rt.state.notes.open().title(), "Weekend in Lisbon");
    assert_eq!(rt.state.notes.iter().count(), 5);
}

#[test]
fn clicking_a_row_opens_that_note() {
    let mut rt = rt(with_list());
    let groceries = rt
        .state
        .notes
        .iter()
        .find(|n| n.title() == "Groceries")
        .map(|n| n.id)
        .expect("groceries note");
    rt.click(&format!("list/{}", groceries.key()));
    settle(&mut rt);
    assert_eq!(rt.state.notes.open_id(), groceries);
    assert!(
        rt.state
            .notes
            .open()
            .editor
            .to_markdown()
            .contains("oat milk"),
        "the page shows the Groceries note"
    );
}

#[test]
fn new_note_adds_an_empty_note_on_top_and_opens_it() {
    let mut rt = rt(with_list());
    rt.click("new-note");
    settle(&mut rt);
    assert_eq!(rt.state.notes.iter().count(), 6);
    assert_eq!(rt.state.notes.open().title(), "New Note");
    assert!(rt.state.notes.open().editor.doc.focused, "ready to type");
    // Typing goes into the new note, and its row takes the first line as its title.
    rt.key(KeyEvent {
        key: Key::Text("Plans".into()),
        mods: Mods::default(),
    });
    settle(&mut rt);
    assert_eq!(rt.state.notes.open().title(), "Plans");
    assert_eq!(
        rt.state.notes.iter().nth(1).map(|n| n.title()).as_deref(),
        Some("Weekend in Lisbon"),
        "the other notes keep their text"
    );
}

#[test]
fn cmd_n_makes_a_new_note_while_typing_in_one() {
    let mut rt = rt(with_list());
    // Put the caret in the note, as a click on the page does.
    rt.click("note");
    settle(&mut rt);
    assert!(
        rt.state.notes.open().editor.doc.focused,
        "typing in the note"
    );
    press(&mut rt, 'n', mods(true, false));
    assert_eq!(rt.state.notes.iter().count(), 6);
    assert_eq!(rt.state.notes.open().title(), "New Note");
    assert!(
        !rt.state.notes.open().editor.to_markdown().contains('n'),
        "the key typed nothing into a note"
    );
}

#[test]
fn a_long_title_stays_on_one_line_inside_the_list() {
    let rt = rt(with_list());
    let long = rt
        .state
        .notes
        .iter()
        .find(|n| n.title().starts_with("Untitled"))
        .map(|n| n.id.key())
        .expect("long note");
    let row = rt
        .presented(&format!("list/{long}"))
        .expect("long row drawn")
        .0;
    let title = rt
        .presented(&format!("list/{long}/title"))
        .expect("title drawn")
        .0;
    assert!(
        title[0] + title[2] <= row[0] + row[2] + 0.5,
        "inside its row"
    );
    assert!(title[3] <= 18.0, "one line: {}", title[3]);
}

#[test]
fn a_long_note_scrolls_and_keeps_the_caret_in_view() {
    let long: String = (1..=120).map(|i| format!("Line {i}\n")).collect();
    let s = State {
        notes: Notes::from_markdown(&[&long]),
        ..State::default()
    };
    let mut rt = rt(s);
    let view = rt.presented("page-scroll").expect("page scroll drawn").0;
    let page = rt.presented("page").expect("page drawn").0;
    assert!(page[3] > view[3], "the note is taller than the window");
    rt.click("note");
    settle(&mut rt);
    rt.key(KeyEvent {
        key: Key::Down,
        mods: mods(true, false),
    });
    settle(&mut rt);
    rt.key(KeyEvent {
        key: Key::Text("end".into()),
        mods: Mods::default(),
    });
    settle(&mut rt);
    assert!(
        rt.state
            .notes
            .open()
            .editor
            .to_markdown()
            .ends_with("end\n")
    );
    let caret = rt.input_caret("note").expect("caret drawn");
    assert!(
        caret[1] >= view[1] && caret[1] + caret[3] <= view[1] + view[3] + 0.5,
        "caret {caret:?} inside the page's view {view:?}"
    );
}

/// Attach File… and choosing the notes folder open the system's own dialog. Rune has it only with
/// its `native-file-dialog` feature, which is off by default: without it both show an error, and
/// this doesn't compile.
#[test]
fn rune_is_built_with_the_systems_file_dialogs() {
    let _system: fn() -> rune::FileDialogs = rune::FileDialogs::native;
}

/// A window running the app's own frames, as it does when it opens on one note with `text`.
fn opened(text: &str) -> Runtime<State> {
    let mut s = State {
        focus_note: true,
        ..State::default()
    };
    s.notes.open_mut().editor = Editor::from_markdown(text);
    let mut rt = rt(s);
    test_support::polled_frames(&mut rt);
    rt
}

fn click(rt: &mut Runtime<State>, x: f32, y: f32) {
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    test_support::polled_frames(rt);
}

fn note_text(rt: &Runtime<State>) -> String {
    rt.state.notes.open().editor.doc.text.clone()
}

#[test]
fn typing_right_after_the_app_opens_goes_into_the_note() {
    let mut rt = opened("");
    test_support::typ(&mut rt, "milk", 1);
    assert_eq!(note_text(&rt), "milk");
}

#[test]
fn a_click_on_the_empty_page_puts_the_caret_at_the_notes_end() {
    for (text, then) in [("", "eggs"), ("Shopping\nmilk", "Shopping\nmilkeggs")] {
        let rt = opened(text);
        let [x, y, w, h] = rt.presented("note").expect("the note").0;
        for (px, py) in [
            (x + w / 2.0, y + h + 5.0),
            (x + w / 2.0, 660.0),
            // Left of the text too.
            (x - 20.0, 600.0),
        ] {
            let mut rt = opened(text);
            rt.click("search");
            test_support::polled_frames(&mut rt);
            click(&mut rt, px, py);
            test_support::typ(&mut rt, "eggs", 1);
            assert_eq!(note_text(&rt), then, "clicked at {px}, {py}");
            assert_eq!(rt.state.query.text, "");
        }
    }
}

#[test]
fn a_click_under_a_table_leaves_its_cell() {
    let mut rt = opened("| a | b |\n| --- | --- |\n| c | d |\n\nafter");
    assert!(editor_of(&mut rt.state).open_cell(0, 0, 0));
    test_support::polled_frames(&mut rt);
    click(&mut rt, 700.0, 660.0);
    test_support::typ(&mut rt, "!", 1);
    assert!(rt.state.notes.open().editor.cell.at.is_none());
    assert!(note_text(&rt).ends_with("after!"), "{}", note_text(&rt));
}

/// The search field and the list keep the keys typed after a click on them.
#[test]
fn keys_meant_for_the_search_field_dont_go_into_the_note() {
    let mut rt = opened("Shopping");
    rt.click("search");
    test_support::polled_frames(&mut rt);
    test_support::typ(&mut rt, "shop", 1);
    assert_eq!(rt.state.query.text, "shop");
    assert_eq!(note_text(&rt), "Shopping");
}

/// With Settings open when the window starts, nothing goes into the note behind them.
#[test]
fn a_note_behind_settings_doesnt_take_the_keys() {
    let mut s = State {
        focus_note: true,
        ..State::default()
    };
    s.prefs.open = true;
    let mut rt = rt(s);
    test_support::polled_frames(&mut rt);
    test_support::typ(&mut rt, "x", 1);
    assert_eq!(note_text(&rt), "");
}
