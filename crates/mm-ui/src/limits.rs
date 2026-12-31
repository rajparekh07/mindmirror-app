//! mindmirror's size limits on agent-made UI, so that no agent can make a note slow or endless.

/// Size caps. [`Limits::default`] holds the ones the app uses; tests use smaller ones.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// Components stored on one surface, counting every component the agent has sent to it.
    pub max_components_per_surface: usize,
    /// Levels of nesting, counting the root component as level 1.
    pub max_depth: usize,
    /// Bytes in one payload: one tool call's arguments, or one fenced `a2ui` block.
    /// This is at least as strict as a per-message cap, since a payload holds one or more
    /// messages.
    pub max_payload_bytes: usize,
    /// Surfaces open in one note at once, across all agents.
    pub max_surfaces_per_note: usize,
    /// Bytes in one surface's data model, measured as compact JSON. `updateDataModel` can grow
    /// a surface's data a little at a time across many messages, so the payload cap alone
    /// doesn't bound it. Kept under `max_payload_bytes` so a kept card's saved
    /// `createSurface` (components plus data) still has room to load again.
    pub max_data_model_bytes: usize,
}

impl Limits {
    pub const V1: Limits = Limits {
        max_components_per_surface: 200,
        max_depth: 12,
        max_payload_bytes: 256 * 1024,
        max_surfaces_per_note: 4,
        max_data_model_bytes: 128 * 1024,
    };
}

impl Default for Limits {
    fn default() -> Self {
        Limits::V1
    }
}
