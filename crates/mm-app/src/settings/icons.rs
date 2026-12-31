//! Line icons for the settings pages. Each status has a shape of its own, so its colour never
//! says anything the shape and the words don't.

use rune::Icon;

macro_rules! line_icon {
    ($(#[$doc:meta])* $id:ident, $name:literal, $body:literal) => {
        $(#[$doc])*
        pub static $id: Icon = Icon {
            name: $name,
            view: 16.0,
            body: $body,
        };
    };
}

line_icon!(
    /// A ticked circle: ready, or it answered.
    READY,
    "mm-agent-ready",
    r#"<circle cx="8" cy="8" r="6.2" stroke="currentColor" stroke-width="1.3" fill="none"/><path d="M5.3 8.2L7.2 10.1L10.8 6" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round" fill="none"/>"#
);
line_icon!(
    /// A circle with an exclamation mark: something for the user to do.
    ATTENTION,
    "mm-agent-attention",
    r#"<circle cx="8" cy="8" r="6.2" stroke="currentColor" stroke-width="1.3" fill="none"/><path d="M8 4.9V8.7" stroke="currentColor" stroke-width="1.5" stroke-linecap="round"/><circle cx="8" cy="11" r=".9" fill="currentColor"/>"#
);
line_icon!(
    /// A crossed circle: it doesn't start.
    FAILED,
    "mm-agent-failed",
    r#"<circle cx="8" cy="8" r="6.2" stroke="currentColor" stroke-width="1.3" fill="none"/><path d="M5.9 5.9L10.1 10.1M10.1 5.9L5.9 10.1" stroke="currentColor" stroke-width="1.4" stroke-linecap="round"/>"#
);
line_icon!(
    /// An empty dashed circle: not known yet, or being found out.
    UNKNOWN,
    "mm-agent-unknown",
    r#"<circle cx="8" cy="8" r="6.2" stroke="currentColor" stroke-width="1.3" stroke-dasharray="2.4 2.1" fill="none"/>"#
);
line_icon!(
    FORWARD,
    "mm-forward",
    r#"<path d="M6 3.5L10.5 8L6 12.5" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round" fill="none"/>"#
);
line_icon!(
    BACK,
    "mm-settings-back",
    r#"<path d="M10 3.5L5.5 8L10 12.5" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round" fill="none"/>"#
);
line_icon!(
    PLUS,
    "mm-agent-plus",
    r#"<path d="M8 3V13M3 8H13" stroke="currentColor" stroke-width="1.4" stroke-linecap="round"/>"#
);
line_icon!(
    CROSS,
    "mm-settings-cross",
    r#"<path d="M4.5 4.5L11.5 11.5M11.5 4.5L4.5 11.5" stroke="currentColor" stroke-width="1.4" stroke-linecap="round"/>"#
);
line_icon!(
    TICK,
    "mm-settings-tick",
    r#"<path d="M3.5 8.5L6.5 11.5L12.5 4.8" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" fill="none"/>"#
);
