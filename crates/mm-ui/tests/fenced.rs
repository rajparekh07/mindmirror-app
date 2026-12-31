//! Finding ```a2ui blocks in an agent's Markdown.

use crate::common::*;
use mm_ui::{Limits, find_a2ui_blocks, parse_text};
use serde_json::json;

#[test]
fn finds_a_block_and_its_range() {
    let msg = create("s", json!([text("root")])).to_string();
    let text = format!("Here you go:\n\n```a2ui\n{msg}\n```\n\nDone.");
    let blocks = find_a2ui_blocks(&text);
    assert_eq!(blocks.len(), 1);
    let b = &blocks[0];
    assert!(b.closed);
    assert_eq!(b.body.trim(), msg);
    assert!(text[b.range.clone()].starts_with("```a2ui"));
    assert!(text[b.range.clone()].trim_end().ends_with("```"));
    assert_eq!(&text[b.range.end..], "\nDone.");
    assert_eq!(
        parse_text(b.body, &Limits::default())
            .unwrap()
            .messages
            .len(),
        1
    );
}

#[test]
fn skips_other_languages_and_finds_several() {
    let text =
        "```json\n{\"x\": 1}\n```\n```a2ui\n{}\n```\ntext\n~~~~ A2UI extra words\n[]\n~~~~\n";
    let blocks = find_a2ui_blocks(text);
    assert_eq!(blocks.len(), 2);
    assert_eq!(blocks[0].body, "{}\n");
    assert_eq!(blocks[1].body, "[]\n");
}

#[test]
fn a2ui_inside_another_fence_is_not_a_block() {
    let text = "````markdown\n```a2ui\n{}\n```\n````\n";
    assert!(find_a2ui_blocks(text).is_empty());
}

#[test]
fn closing_fence_must_match() {
    // A shorter or different fence doesn't close it.
    let text = "````a2ui\n{}\n```\n~~~~\nmore\n````\nafter";
    let blocks = find_a2ui_blocks(text);
    assert_eq!(blocks.len(), 1);
    assert_eq!(blocks[0].body, "{}\n```\n~~~~\nmore\n");
    assert!(blocks[0].closed);
}

#[test]
fn unclosed_block_while_streaming() {
    let text = "Building it now:\n```a2ui\n{\"version\": \"1.0\", \"createSur";
    let blocks = find_a2ui_blocks(text);
    assert_eq!(blocks.len(), 1);
    assert!(!blocks[0].closed);
    assert_eq!(blocks[0].range.end, text.len());
    // The body is not valid yet; callers wait for `closed`.
    assert!(parse_text(blocks[0].body, &Limits::default()).is_err());
}

#[test]
fn fence_rules() {
    // Indented four spaces: code, not a fence.
    assert!(find_a2ui_blocks("    ```a2ui\n    {}\n    ```\n").is_empty());
    // Up to three spaces is a fence.
    assert_eq!(find_a2ui_blocks("   ```a2ui\n{}\n   ```\n").len(), 1);
    // Two backticks is not a fence.
    assert!(find_a2ui_blocks("``a2ui\n{}\n``\n").is_empty());
    // Backtick info strings can't hold backticks.
    assert!(find_a2ui_blocks("```a2ui`x\n{}\n```\n").is_empty());
    // A closing fence takes no info string.
    let b = find_a2ui_blocks("```a2ui\n{}\n```a2ui\n```\n");
    assert_eq!(b[0].body, "{}\n```a2ui\n");
    // CRLF line endings.
    let b = find_a2ui_blocks("```a2ui\r\n{}\r\n```\r\n");
    assert_eq!(b.len(), 1);
    assert!(b[0].closed);
    // Empty text.
    assert!(find_a2ui_blocks("").is_empty());
}

#[test]
fn unicode_text_around_blocks() {
    let text = "Résumé ✓\n```a2ui\n{\"a\": \"日本\"}\n```\nfin ✓";
    let b = &find_a2ui_blocks(text)[0];
    assert_eq!(b.body, "{\"a\": \"日本\"}\n");
    assert_eq!(&text[b.range.end..], "fin ✓");
}
