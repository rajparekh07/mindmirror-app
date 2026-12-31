//! Drawing mindmirror's kit components ([`crate::kit`]) with rune-kit.
//!
//! Lists that open (a Select's options, a Combobox's matches) open in place, under their
//! trigger, inside the agent's surface. Nothing here draws over the rest of the window.

mod agent;
mod charts;
mod data;
mod display;
mod forms;
mod inputs;
mod layout;
mod nav;
mod overlay;
mod pickers;

use rune::{El, Icon};

use super::super::state::{InstanceKey, UiState};
use super::Ctx;
use crate::Component;
use crate::eval::Scope;
use crate::kit::KitKind;

static CHEVRON_DOWN: Icon = Icon {
    name: "mm-kit-chevron-down",
    view: 24.0,
    body: r#"<path d="M6 9l6 6 6-6" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"/>"#,
};
static CHEVRON_UP: Icon = Icon {
    name: "mm-kit-chevron-up",
    view: 24.0,
    body: r#"<path d="M6 15l6-6 6 6" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"/>"#,
};
static MINUS: Icon = Icon {
    name: "mm-kit-minus",
    view: 24.0,
    body: r#"<path d="M5 12h14" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round"/>"#,
};
static PLUS: Icon = Icon {
    name: "mm-kit-plus",
    view: 24.0,
    body: r#"<path d="M12 5v14M5 12h14" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round"/>"#,
};

impl<'a, S: 'static> Ctx<'a, S> {
    /// Draws kit component `k`.
    pub(super) fn kit_node(
        &self,
        comp: &Component,
        k: &KitKind,
        scope: &Scope,
        inst: &str,
        suffix: &str,
        depth: usize,
    ) -> Option<El> {
        match k {
            KitKind::Switch(sw) => self.kit_switch(comp, sw, scope, inst),
            KitKind::Select(sel) => self.kit_select(comp, sel, scope, inst),
            KitKind::Combobox(cb) => self.kit_combobox(comp, cb, scope, inst),
            KitKind::RadioGroup(rg) => self.kit_radio_group(comp, rg, scope, inst),
            KitKind::ToggleGroup(tg) => self.kit_toggle_group(comp, tg, scope, inst),
            KitKind::Toggle(t) => self.kit_toggle(comp, t, scope, inst),
            KitKind::ButtonGroup(g) => self.kit_button_group(g, scope, suffix, depth),
            KitKind::RangeSlider(r) => self.kit_range_slider(comp, r, scope, inst),
            KitKind::NumberField(n) => self.kit_number_field(comp, n, scope, inst),
            KitKind::Rating(r) => self.kit_rating(comp, r, scope, inst),
            KitKind::Typography(t) => self.kit_typography(t, scope),
            KitKind::Badge(b) => self.kit_badge(b, scope),
            KitKind::Chip(c) => self.kit_chip(comp, c, scope, inst),
            KitKind::Avatar(a) => self.kit_avatar(a, scope),
            KitKind::Kbd(k) => self.kit_kbd(k),
            KitKind::Alert(a) => self.kit_alert(a, scope),
            KitKind::Progress(p) => self.kit_progress(p, scope),
            KitKind::Spinner(sp) => self.kit_spinner(sp, scope),
            KitKind::Skeleton(sk) => self.kit_skeleton(sk),
            KitKind::Tooltip(t) => self.kit_tooltip(t, scope, inst, suffix, depth),
            KitKind::Link(l) => self.kit_link(comp, l, scope, inst),
            KitKind::CodeBlock(c) => self.kit_code_block(c, scope, inst),
            KitKind::Accordion(a) => self.kit_accordion(a, scope, inst, suffix, depth),
            KitKind::Collapsible(c) => self.kit_collapsible(c, scope, inst, suffix, depth),
            KitKind::Tabs(t) => self.kit_tabs(t, scope, inst, suffix, depth),
            KitKind::Grid(g) => self.kit_grid(g, scope, suffix, depth),
            KitKind::Box(b) => self.kit_box(b, scope, suffix, depth),
            KitKind::Container(c) => self.kit_container(c, scope, suffix, depth),
            KitKind::AspectRatio(a) => self.kit_aspect_ratio(a, scope, suffix, depth),
            KitKind::ScrollArea(sa) => self.kit_scroll_area(sa, scope, suffix, depth),
            KitKind::Resizable(r) => self.kit_resizable(r, scope, inst, suffix, depth),
            KitKind::AppBar(a) => self.kit_app_bar(a, scope, suffix, depth),
            KitKind::Empty(e) => self.kit_empty(e, scope, suffix, depth),
            KitKind::Breadcrumbs(b) => self.kit_breadcrumbs(comp, b, scope, inst),
            KitKind::Pagination(p) => self.kit_pagination(comp, p, scope, inst),
            KitKind::Stepper(st) => self.kit_stepper(st, scope),
            KitKind::BottomNavigation(b) => self.kit_bottom_navigation(comp, b, scope, inst),
            KitKind::NavigationMenu(n) => self.kit_navigation_menu(comp, n, scope, inst),
            KitKind::Sidebar(sb) => self.kit_sidebar(comp, sb, scope, inst, suffix, depth),
            KitKind::Menu(m) => self.kit_menu(comp, m, scope, inst),
            KitKind::ContextMenu(c) => self.kit_context_menu(comp, c, scope, inst, suffix, depth),
            KitKind::Menubar(mb) => self.kit_menubar(comp, mb, scope, inst),
            KitKind::Command(c) => self.kit_command(comp, c, scope, inst),
            KitKind::SpeedDial(sd) => self.kit_speed_dial(comp, sd, scope, inst),
            KitKind::Fab(f) => self.kit_fab(comp, f, scope, inst),
            KitKind::Dialog(d) => self.kit_dialog(d, scope, inst, suffix, depth),
            KitKind::AlertDialog(a) => self.kit_alert_dialog(comp, a, scope, inst),
            KitKind::Popover(p) => self.kit_popover(p, scope, inst, suffix, depth),
            KitKind::HoverCard(h) => self.kit_hover_card(h, scope, inst, suffix, depth),
            KitKind::Sheet(sh) => self.kit_sheet(sh, scope, inst, suffix, depth),
            KitKind::Toast(t) => self.kit_toast(comp, t, scope, inst),
            KitKind::Backdrop(b) => self.kit_backdrop(b, scope, inst, suffix, depth),
            KitKind::Chart(c) => self.kit_chart(c, scope, inst),
            KitKind::Gauge(g) => self.kit_gauge(g, scope),
            KitKind::Sparkline(s) => self.kit_sparkline(s, scope),
            KitKind::DescriptionList(d) => self.kit_description_list(d, scope),
            KitKind::Timeline(t) => self.kit_timeline(t, scope),
            KitKind::Carousel(c) => self.kit_carousel(c, scope, inst, suffix, depth),
            KitKind::TreeView(t) => self.kit_tree_view(comp, t, scope, inst),
            KitKind::Calendar(c) => self.kit_calendar(comp, c, scope, inst),
            KitKind::ColorPicker(c) => self.kit_color_picker(comp, c, scope, inst),
            KitKind::TransferList(t) => self.kit_transfer_list(comp, t, scope, inst),
            KitKind::Message(m) => self.kit_message(m, scope, suffix, depth),
            KitKind::Marker(m) => self.kit_marker(m, scope),
            KitKind::Trace(t) => self.kit_trace(t, scope, inst),
            KitKind::Attachment(a) => self.kit_attachment(comp, a, scope, inst),
            KitKind::Questionnaire(q) => self.kit_questionnaire(comp, q, scope, inst),
            KitKind::Item(it) => self.kit_item(comp, it, scope, inst, suffix, depth),
            KitKind::Field(f) => self.kit_field(f, scope, suffix, depth),
            KitKind::InputGroup(g) => self.kit_input_group(g, scope, suffix, depth),
        }
    }
}

fn toggle_open(ui: &mut UiState, key: &InstanceKey) {
    if !ui.open.remove(key) {
        ui.open.insert(key.clone());
    }
}
