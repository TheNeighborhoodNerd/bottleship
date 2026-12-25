//! The tabs of Activity (2026-12-18): the log of who did what, the
//! visitor counts and the visitor map. One menu item holds them; each
//! tab keeps its own address, so saved links and the overview's Activity
//! link still land where they did. Alerts joined them as a fourth (#619).

use maud::Markup;

use crate::web::pages::common::{ADMIN_ACTIVITY, ADMIN_ACTIVITY_ALERTS, ADMIN_MAP, ADMIN_VISITS};
use crate::web::pieces::tabs::{self, Strip, Tab};
use crate::web::text::Text;
use crate::web::ui::Ui;

/// The tab being shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    Log,
    Visitors,
    Map,
    Alerts,
}

/// The strip, under the page's heading.
pub fn strip(ui: &Ui, current: Part) -> Markup {
    let words = [
        (Part::Log, ADMIN_ACTIVITY, ui.t(Text::AdminActivityLink)),
        (Part::Visitors, ADMIN_VISITS, ui.t(Text::AdminVisitsLink)),
        (Part::Map, ADMIN_MAP, ui.t(Text::MapTitle)),
        (Part::Alerts, ADMIN_ACTIVITY_ALERTS, ui.t(Text::BellLabel)),
    ];
    let label = ui.t(Text::ActivityTabsLabel);
    tabs::strip(&Strip {
        label: &label,
        tabs: words
            .iter()
            .map(|(part, href, label)| Tab {
                href: (*href).to_string(),
                label,
                count: None,
                current: *part == current,
            })
            .collect(),
        out: Vec::new(),
        out_label: "",
        live: None,
    })
}
