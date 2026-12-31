//! The basic catalog's icon names, drawn as thin line icons in the spirit of SF Symbols.
//!
//! mindmirror's own drawings (no third-party icon set), on a 24-point grid with a 1.6-point
//! stroke in the element's colour. An agent can also send its own SVG path; that goes through
//! Rune's restricted-SVG check before it's drawn ([`svg_path_icon`]).

use rune::{Icon, IconSource};

macro_rules! icons {
    ($($name:literal => $body:literal,)*) => {
        /// Every catalog icon name with its drawing.
        static ALL: &[Icon] = &[
            $(Icon { name: concat!("mm-", $name), view: 24.0, body: concat!(
                r#"<g fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round">"#,
                $body,
                "</g>"
            ) },)*
        ];
        const NAMES: &[&str] = &[$($name,)*];
    };
}

icons! {
    "accountCircle" => r#"<circle cx="12" cy="12" r="9"/><circle cx="12" cy="10" r="3"/><path d="M6.5 18.2c1.3-2 3.2-3 5.5-3s4.2 1 5.5 3"/>"#,
    "add" => r#"<path d="M12 5v14M5 12h14"/>"#,
    "arrowBack" => r#"<path d="M19 12H5M11 6l-6 6 6 6"/>"#,
    "arrowForward" => r#"<path d="M5 12h14M13 6l6 6-6 6"/>"#,
    "attachFile" => r#"<path d="M16.5 7.5 9 15a2.1 2.1 0 0 0 3 3l7.5-7.5a4.2 4.2 0 0 0-6-6L6 12a6.4 6.4 0 0 0 9 9l5-5"/>"#,
    "calendarToday" => r#"<rect x="4" y="5.5" width="16" height="14.5" rx="2.5"/><path d="M4 10h16M8.5 3.5v4M15.5 3.5v4"/><circle cx="12" cy="15" r="1.2"/>"#,
    "call" => r#"<path d="M6.5 4h3l1.5 4-2 1.5a10 10 0 0 0 5.5 5.5l1.5-2 4 1.5v3a2 2 0 0 1-2 2A15.5 15.5 0 0 1 4.5 6a2 2 0 0 1 2-2z"/>"#,
    "camera" => r#"<path d="M4 8.5A2 2 0 0 1 6 6.5h2l1.5-2h5l1.5 2h2a2 2 0 0 1 2 2V17a2 2 0 0 1-2 2H6a2 2 0 0 1-2-2z"/><circle cx="12" cy="12.5" r="3.5"/>"#,
    "check" => r#"<path d="M5 12.5l4.5 4.5L19 7.5"/>"#,
    "close" => r#"<path d="M6 6l12 12M18 6 6 18"/>"#,
    "delete" => r#"<path d="M4.5 6.5h15M9.5 6.5V4.5h5v2M6.5 6.5l1 13h9l1-13M10 10.5v5.5M14 10.5v5.5"/>"#,
    "download" => r#"<path d="M12 4v11M7.5 10.5 12 15l4.5-4.5M5 19.5h14"/>"#,
    "edit" => r#"<path d="M15.5 5.5l3 3L9 18l-4 1 1-4z"/><path d="M13.5 7.5l3 3"/>"#,
    "event" => r#"<rect x="4" y="5.5" width="16" height="14.5" rx="2.5"/><path d="M4 10h16M8.5 3.5v4M15.5 3.5v4M9 15l2 2 4-4"/>"#,
    "error" => r#"<circle cx="12" cy="12" r="9"/><path d="M12 7.5v5.5"/><circle cx="12" cy="16.3" r=".4"/>"#,
    "fastForward" => r#"<path d="M4 7v10l7-5zM12 7v10l7-5z"/>"#,
    "favorite" => r#"<path d="M12 19.5s-7.5-4.6-7.5-10A4.3 4.3 0 0 1 12 7a4.3 4.3 0 0 1 7.5 2.5c0 5.4-7.5 10-7.5 10z"/>"#,
    "favoriteOff" => r#"<path d="M12 19.5s-7.5-4.6-7.5-10A4.3 4.3 0 0 1 12 7a4.3 4.3 0 0 1 7.5 2.5c0 5.4-7.5 10-7.5 10z"/><path d="M4 4l16 16"/>"#,
    "folder" => r#"<path d="M3.5 7a2 2 0 0 1 2-2h4l2 2h7a2 2 0 0 1 2 2v8.5a2 2 0 0 1-2 2h-13a2 2 0 0 1-2-2z"/>"#,
    "help" => r#"<circle cx="12" cy="12" r="9"/><path d="M9.5 9.5a2.5 2.5 0 1 1 3.5 2.3c-.7.3-1 .9-1 1.7v.5"/><circle cx="12" cy="17" r=".4"/>"#,
    "home" => r#"<path d="M4 11 12 4.5l8 6.5M6 9.5V19.5h4.5v-5h3v5H18V9.5"/>"#,
    "info" => r#"<circle cx="12" cy="12" r="9"/><path d="M12 11v5.5"/><circle cx="12" cy="7.8" r=".4"/>"#,
    "locationOn" => r#"<path d="M12 20.5s-6.5-5.6-6.5-10.5a6.5 6.5 0 0 1 13 0c0 4.9-6.5 10.5-6.5 10.5z"/><circle cx="12" cy="10" r="2.5"/>"#,
    "lock" => r#"<rect x="5" y="10.5" width="14" height="9.5" rx="2"/><path d="M8 10.5V8a4 4 0 0 1 8 0v2.5"/>"#,
    "lockOpen" => r#"<rect x="5" y="10.5" width="14" height="9.5" rx="2"/><path d="M8 10.5V8a4 4 0 0 1 7.7-1.5"/>"#,
    "mail" => r#"<rect x="3.5" y="5.5" width="17" height="13" rx="2"/><path d="M4 7l8 6 8-6"/>"#,
    "menu" => r#"<path d="M4.5 7h15M4.5 12h15M4.5 17h15"/>"#,
    "moreVert" => r#"<circle cx="12" cy="6" r=".9"/><circle cx="12" cy="12" r=".9"/><circle cx="12" cy="18" r=".9"/>"#,
    "moreHoriz" => r#"<circle cx="6" cy="12" r=".9"/><circle cx="12" cy="12" r=".9"/><circle cx="18" cy="12" r=".9"/>"#,
    "notificationsOff" => r#"<path d="M6.5 16.5V11a5.5 5.5 0 0 1 9.4-3.9M17.5 11v5.5l1.5 1.5H8M10 20a2 2 0 0 0 4 0M4 4l16 16"/>"#,
    "notifications" => r#"<path d="M6.5 16.5V11a5.5 5.5 0 0 1 11 0v5.5L19 18H5zM10 20a2 2 0 0 0 4 0"/>"#,
    "pause" => r#"<path d="M9 6v12M15 6v12"/>"#,
    "payment" => r#"<rect x="3.5" y="6" width="17" height="12" rx="2"/><path d="M3.5 10h17M7 14.5h3"/>"#,
    "person" => r#"<circle cx="12" cy="8.5" r="3.5"/><path d="M5 19.5c1.2-3.2 3.8-5 7-5s5.8 1.8 7 5"/>"#,
    "phone" => r#"<rect x="7" y="3.5" width="10" height="17" rx="2"/><path d="M11 17.5h2"/>"#,
    "photo" => r#"<rect x="3.5" y="5" width="17" height="14" rx="2"/><circle cx="9" cy="10" r="1.6"/><path d="M4 17l5-4.5 3.5 3 3-2.5 4.5 4"/>"#,
    "play" => r#"<path d="M7.5 5.5v13l10.5-6.5z"/>"#,
    "print" => r#"<path d="M7 9V4.5h10V9M7 16.5H5a1.5 1.5 0 0 1-1.5-1.5v-4.5A1.5 1.5 0 0 1 5 9h14a1.5 1.5 0 0 1 1.5 1.5V15a1.5 1.5 0 0 1-1.5 1.5h-2"/><rect x="7" y="13.5" width="10" height="6"/>"#,
    "refresh" => r#"<path d="M19 12a7 7 0 1 1-2.1-5M19 4.5V8.5h-4"/>"#,
    "rewind" => r#"<path d="M20 7v10l-7-5zM12 7v10l-7-5z"/>"#,
    "search" => r#"<circle cx="10.5" cy="10.5" r="6"/><path d="M15 15l4.5 4.5"/>"#,
    "send" => r#"<path d="M4.5 12 19.5 5l-4 14.5-3.5-6.5zM12 13l7.5-8"/>"#,
    "settings" => r#"<circle cx="12" cy="12" r="3"/><path d="M12 3.5v2.3M12 18.2v2.3M3.5 12h2.3M18.2 12h2.3M6 6l1.6 1.6M16.4 16.4 18 18M6 18l1.6-1.6M16.4 7.6 18 6"/>"#,
    "share" => r#"<path d="M12 14.5V3.5M8 7.5l4-4 4 4M8 10.5H6.5a1.5 1.5 0 0 0-1.5 1.5v7a1.5 1.5 0 0 0 1.5 1.5h11a1.5 1.5 0 0 0 1.5-1.5v-7a1.5 1.5 0 0 0-1.5-1.5H16"/>"#,
    "shoppingCart" => r#"<path d="M3.5 4.5h2l2 10.5h10l2-7.5H7"/><circle cx="9" cy="19" r="1.3"/><circle cx="16.5" cy="19" r="1.3"/>"#,
    "skipNext" => r#"<path d="M6 6v12l8.5-6zM18 6v12"/>"#,
    "skipPrevious" => r#"<path d="M18 6v12L9.5 12zM6 6v12"/>"#,
    "star" => r#"<path d="M12 4l2.4 5 5.3.7-3.9 3.7 1 5.3L12 16.2 7.2 18.7l1-5.3-3.9-3.7 5.3-.7z"/>"#,
    "starHalf" => r#"<path d="M12 4l2.4 5 5.3.7-3.9 3.7 1 5.3L12 16.2 7.2 18.7l1-5.3-3.9-3.7 5.3-.7z"/><path d="M12 4v12.2" stroke-width="3.2"/>"#,
    "starOff" => r#"<path d="M12 4l2.4 5 5.3.7-3.9 3.7 1 5.3L12 16.2 7.2 18.7l1-5.3-3.9-3.7 5.3-.7zM4 4l16 16"/>"#,
    "stop" => r#"<rect x="6" y="6" width="12" height="12" rx="1.5"/>"#,
    "upload" => r#"<path d="M12 15V4M7.5 8.5 12 4l4.5 4.5M5 19.5h14"/>"#,
    "visibility" => r#"<path d="M2.5 12S6 5.5 12 5.5 21.5 12 21.5 12 18 18.5 12 18.5 2.5 12 2.5 12z"/><circle cx="12" cy="12" r="3"/>"#,
    "visibilityOff" => r#"<path d="M2.5 12S6 5.5 12 5.5 21.5 12 21.5 12 18 18.5 12 18.5 2.5 12 2.5 12z"/><circle cx="12" cy="12" r="3"/><path d="M4 4l16 16"/>"#,
    "volumeDown" => r#"<path d="M4.5 9.5h3l4-3.5v12l-4-3.5h-3zM15 9.5a3.5 3.5 0 0 1 0 5"/>"#,
    "volumeMute" => r#"<path d="M7.5 9.5h3l4-3.5v12l-4-3.5h-3z"/>"#,
    "volumeOff" => r#"<path d="M4.5 9.5h3l4-3.5v12l-4-3.5h-3zM15.5 9.5l5 5M20.5 9.5l-5 5"/>"#,
    "volumeUp" => r#"<path d="M4.5 9.5h3l4-3.5v12l-4-3.5h-3zM15 9.5a3.5 3.5 0 0 1 0 5M17.5 7a7 7 0 0 1 0 10"/>"#,
    "warning" => r#"<path d="M12 4 2.8 19.5h18.4z"/><path d="M12 10v4.5"/><circle cx="12" cy="17" r=".4"/>"#,
}

/// The drawing for a catalog icon name.
pub fn named(name: &str) -> Option<&'static Icon> {
    NAMES.iter().position(|n| *n == name).map(|i| &ALL[i])
}

/// Longest SVG path an agent may send.
pub const MAX_SVG_PATH: usize = 4096;

/// An agent's own SVG path, filled in the element's colour on a 24-point grid. Only path
/// commands, numbers and separators are allowed, and the whole drawing still goes through Rune's
/// restricted-SVG check. `None` for anything else.
pub fn svg_path_icon(d: &str) -> Option<IconSource> {
    let d = d.trim();
    if d.is_empty()
        || d.len() > MAX_SVG_PATH
        || !d
            .chars()
            .all(|c| "MmLlHhVvCcSsQqTtAaZz0123456789.,-+eE \t\n".contains(c))
    {
        return None;
    }
    let svg = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path d="{d}" fill="currentColor"/></svg>"#
    );
    Icon::from_restricted_svg("mm-agent-icon", &svg)
        .ok()
        .map(IconSource::Dynamic)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_catalog_icon_has_a_drawing() {
        for name in crate::catalog::ICON_NAMES {
            assert!(named(name).is_some(), "no drawing for {name}");
        }
        assert_eq!(NAMES.len(), crate::catalog::ICON_NAMES.len());
    }

    #[test]
    fn agent_paths_are_checked() {
        assert!(svg_path_icon("M2 2h20v20H2z").is_some());
        assert!(svg_path_icon(r#"M0 0"/><script>alert(1)</script><path d=""#).is_none());
        assert!(svg_path_icon("").is_none());
        assert!(svg_path_icon(&"M0 0 ".repeat(2000)).is_none());
        assert!(svg_path_icon("url(#x)").is_none());
    }
}
