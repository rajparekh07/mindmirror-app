//! What the formatting toolbar's Aa menu and buttons do to the note, as Apple Notes' Format menu:
//! a line style (Title, Heading, Subheading, Body, Monospaced), inline styles (bold, italic,
//! underline, strikethrough), lists and the block quote. Every change is one undo step, and all of
//! them write to Markdown (see [`super::markdown`]).
//!
//! Notes' dashed list isn't here: Rune's editor has one bullet kind (`•`, `◦`, `▪` by depth) and
//! Markdown one unordered list, so a dashed list would read back as bullets.

use rune::{Block, Mark, PopupItem, PopupMenu, Shortcut};

use super::Editor;

/// A paragraph's style in the Aa menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineStyle {
    Title,
    Heading,
    Subheading,
    Body,
    Monospaced,
}

impl LineStyle {
    pub const ALL: [LineStyle; 5] = [
        LineStyle::Title,
        LineStyle::Heading,
        LineStyle::Subheading,
        LineStyle::Body,
        LineStyle::Monospaced,
    ];

    pub fn block(self) -> Block {
        match self {
            LineStyle::Title => Block::Heading(1),
            LineStyle::Heading => Block::Heading(2),
            LineStyle::Subheading => Block::Heading(3),
            LineStyle::Body => Block::Paragraph,
            LineStyle::Monospaced => Block::Code,
        }
    }

    /// The style a line with `block` shows as, if it's one of the five. Deeper headings (only
    /// from Markdown written elsewhere) and lists show none.
    pub fn of(block: Block) -> Option<LineStyle> {
        LineStyle::ALL.into_iter().find(|s| s.block() == block)
    }

    pub fn title(self) -> &'static str {
        match self {
            LineStyle::Title => "Title",
            LineStyle::Heading => "Heading",
            LineStyle::Subheading => "Subheading",
            LineStyle::Body => "Body",
            LineStyle::Monospaced => "Monospaced",
        }
    }

    /// Notes' key for it (⇧⌘T, ⇧⌘H, ⇧⌘J, ⇧⌘B, ⇧⌘M).
    fn keys(self) -> &'static str {
        match self {
            LineStyle::Title => "mod+shift+t",
            LineStyle::Heading => "mod+shift+h",
            LineStyle::Subheading => "mod+shift+j",
            LineStyle::Body => "mod+shift+b",
            LineStyle::Monospaced => "mod+shift+m",
        }
    }
}

/// An inline style in the Aa menu.
pub const INLINE: [(Mark, &str, &str, &str); 4] = [
    (Mark::Bold, "bold", "Bold", "mod+b"),
    (Mark::Italic, "italic", "Italic", "mod+i"),
    (Mark::Underline, "underline", "Underline", "mod+u"),
    (Mark::Strike, "strike", "Strikethrough", "mod+shift+x"),
];

/// A list or quote in the Aa menu.
pub const LINES: [(Block, &str, &str, &str); 3] = [
    (Block::Bullet(0), "bulleted", "Bulleted List", "mod+shift+7"),
    (
        Block::Numbered(0),
        "numbered",
        "Numbered List",
        "mod+shift+9",
    ),
    (Block::Quote, "quote", "Block Quote", "mod+'"),
];

fn item(id: &str, title: &str, keys: &str, checked: bool) -> PopupItem {
    let item = PopupItem::new(id, title).checked(checked);
    match keys.parse::<Shortcut>() {
        Ok(s) => item.key_equivalent(s),
        Err(_) => item,
    }
}

impl Editor {
    /// The caret's line style, if it has one of the five.
    pub fn line_style(&self) -> Option<LineStyle> {
        LineStyle::of(self.doc.current_block())
    }

    /// A list or the quote on the caret's line turns it off; anything else sets it, as one undo
    /// step on every selected line. Notes' list keys work this way.
    pub fn toggle_block(&mut self, block: Block) {
        let cur = self.doc.current_block();
        let off = (block.is_list() || block == Block::Quote) && cur.same_kind(block);
        self.set_block(if off { Block::Paragraph } else { block });
    }

    /// Bold, italic, underline or strikethrough on the selection (or on what's typed next), as
    /// one undo step. Code lines take none.
    pub fn toggle_inline(&mut self, mark: Mark) {
        self.doc.break_history_group();
        self.doc.toggle_mark(mark);
        self.doc.break_history_group();
    }

    /// The Aa menu as the caret's line and selection are now: the line style, inline styles and
    /// lists that are on show checked.
    pub fn format_menu(&self) -> PopupMenu {
        let style = self.line_style();
        let mut menu = PopupMenu::new();
        for s in LineStyle::ALL {
            menu = menu.item(item(menu_id(s), s.title(), s.keys(), style == Some(s)));
        }
        menu = menu.separator();
        let code = self.doc.current_block() == Block::Code;
        for (mark, id, title, keys) in INLINE {
            menu = menu.item(item(id, title, keys, self.doc.has_mark(&mark)).enabled(!code));
        }
        menu = menu.separator();
        let cur = self.doc.current_block();
        for (block, id, title, keys) in LINES {
            menu = menu.item(item(id, title, keys, cur.same_kind(block)));
        }
        menu
    }

    /// Does what the Aa menu item `id` names. False for an id it doesn't know.
    pub fn pick_format(&mut self, id: &str) -> bool {
        if let Some(s) = LineStyle::ALL.into_iter().find(|s| menu_id(*s) == id) {
            self.set_block(s.block());
            return true;
        }
        if let Some((mark, ..)) = INLINE.into_iter().find(|i| i.1 == id) {
            self.toggle_inline(mark);
            return true;
        }
        if let Some((block, ..)) = LINES.into_iter().find(|l| l.1 == id) {
            self.toggle_block(block);
            return true;
        }
        false
    }
}

fn menu_id(s: LineStyle) -> &'static str {
    match s {
        LineStyle::Title => "title",
        LineStyle::Heading => "heading",
        LineStyle::Subheading => "subheading",
        LineStyle::Body => "body",
        LineStyle::Monospaced => "monospaced",
    }
}
