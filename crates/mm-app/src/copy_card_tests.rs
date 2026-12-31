//! The menu on an agent's card, and the card copied as a picture.

use rune::clipboard::MemoryClipboard;
use rune::{ImageLimits, PopupEntry, Runtime};

use super::*;
use crate::test_support::{app_window, polled_frames};

/// Scene `name` in a window `h` points tall, and its clipboard.
fn scene(name: &str, h: f32) -> (Runtime<State>, MemoryClipboard) {
    let mut s = State::default();
    let (_, set) = crate::scenes::ALL.iter().find(|(n, _)| *n == name).unwrap();
    set(&mut s);
    // A Canvas's drawing is ready for the frame that asks for it, as in headless renders.
    let images = mm_ui::render::FileImages::new(std::sync::Arc::new(|| ()));
    images.wait_for_svgs(true);
    s.card_images = Some(std::rc::Rc::new(images));
    let mut rt = app_window(s, (1100.0, h), 1.0);
    let clip = rune::clipboard::memory();
    rt.use_clipboard(&clip);
    polled_frames(&mut rt);
    (rt, clip)
}

/// The first card on the page: its element's key and its box.
fn card(rt: &Runtime<State>) -> (String, [f32; 4]) {
    let cards = rt.elements().into_iter();
    let found = cards.filter_map(|e| Some((e.key?, e.rect)));
    let mut found = found.filter(|(key, _)| key.starts_with("ui/"));
    found.next().expect("a card is on the page")
}

fn right_click(rt: &mut Runtime<State>, r: [f32; 4]) {
    let (x, y) = (r[0] + 6.0, r[1] + 6.0);
    rt.pointer_move(x, y);
    rt.secondary_down(x, y);
    rt.secondary_up(x, y);
    polled_frames(rt);
}

fn copied(clip: &MemoryClipboard) -> (u32, u32, Vec<u8>) {
    let content = clip.content().expect("something is copied");
    let png = content.image().expect("a picture").png().to_vec();
    rune::raster_rgba_contain(&png, u32::MAX, u32::MAX, ImageLimits::new()).unwrap()
}

#[test]
fn a_cards_menu_asks_first_then_copies_it_as_a_picture() {
    let (mut rt, clip) = scene("cards-inserted", 900.0);
    let (_, r) = card(&rt);
    right_click(&mut rt, r);
    let menu = rt.popup_menu().expect("the card's menu");
    let titles: Vec<&str> = menu
        .entries()
        .iter()
        .filter_map(|e| match e {
            PopupEntry::Item(i) => Some(i.title()),
            _ => None,
        })
        .collect();
    assert!(titles[0].starts_with("Ask "), "{titles:?}");
    assert_eq!(titles[1..], ["Copy Image"]);
    rt.resolve_popup(Some(COPY)).unwrap();
    polled_frames(&mut rt);
    let (w, h, rgba) = copied(&clip);
    let size = |points: f32| ((points + 2.0 * ROOM) * SCALE) as i64;
    assert!((i64::from(w) - size(r[2])).abs() <= 2, "{w} for {r:?}");
    assert!((i64::from(h) - size(r[3])).abs() <= 2, "{h} for {r:?}");
    assert_eq!(rgba[..4], [255; 4], "the light page's white around it");
    assert!(
        rgba.as_chunks::<4>().0.iter().any(|p| p[0] < 100),
        "the card is in it"
    );
    assert!(rt.state.agent_window.is_none());
    assert!(rt.state.attachments.notice.is_none());
}

#[test]
fn a_card_cut_off_by_the_window_is_copied_whole() {
    let (tall, _) = scene("cards-inserted", 900.0);
    let whole = card(&tall).1;
    let (mut rt, clip) = scene("cards-inserted", (whole[1] + 40.0).max(360.0));
    let (key, _) = card(&rt);
    rt.update(move |_, tx| copy(key.trim_start_matches("ui/"), false, tx));
    polled_frames(&mut rt);
    let h = copied(&clip).1 as f32 / SCALE - 2.0 * ROOM;
    assert!((h - whole[3]).abs() <= 1.0, "{h} for {whole:?}");
}

#[test]
fn a_chart_an_agent_drew_is_in_the_picture() {
    let (mut rt, clip) = scene("canvas", 900.0);
    let (_, r) = card(&rt);
    right_click(&mut rt, r);
    rt.resolve_popup(Some(COPY)).unwrap();
    polled_frames(&mut rt);
    let (_, _, rgba) = copied(&clip);
    // Its bars and lines are in colour; the page and the text aren't.
    let colour = |p: &&[u8; 4]| p[..3].iter().max().unwrap() - p[..3].iter().min().unwrap() > 60;
    let coloured = rgba.as_chunks::<4>().0.iter().filter(colour).count();
    assert!(coloured > 2000, "{coloured} points of the chart");
}

#[test]
fn a_card_that_is_gone_says_so_and_leaves_the_clipboard() {
    let (mut rt, clip) = scene("cards-inserted", 900.0);
    clip.set_text("mine");
    rt.update(|_, tx| copy("gone", false, tx));
    polled_frames(&mut rt);
    assert_eq!(clip.text().unwrap().as_str(), "mine");
    assert!(rt.state.attachments.notice.is_some());
}

#[test]
fn a_dark_card_goes_on_the_dark_page() {
    let page = Chrome::new(true).page;
    // One see-through point and one solid one.
    let (w, h, out) = on_page(2, 1, &[9, 9, 9, 0, 200, 100, 50, 255], page).unwrap();
    let room = (ROOM * SCALE) as usize;
    assert_eq!((w as usize, h as usize), (2 + 2 * room, 1 + 2 * room));
    let at = |x: usize, y: usize| {
        let i = (y * w as usize + x) * 4;
        [out[i], out[i + 1], out[i + 2], out[i + 3]]
    };
    assert_eq!(at(room, room), at(0, 0), "see-through shows the page");
    assert!(at(0, 0)[0] < 60 && at(0, 0)[3] == 255, "{:?}", at(0, 0));
    assert_eq!(at(room + 1, room), [200, 100, 50, 255]);
    assert!(on_page(2, 2, &[0; 4], page).is_none());
}
