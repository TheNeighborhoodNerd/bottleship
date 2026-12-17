//! The containers list's extras (C5 Task 15): quick links on every card,
//! how many to a page, which facts each card shows, all kept in the
//! address so a link or a reload keeps the view. (How often it refreshes
//! is chosen in the browser, by the live controls' script.)

use maud::{Markup, html};

use crate::machines::{Machine, words};
use crate::web::form::FormAnswers;
use crate::web::pages::container_page::{Tab, container_address};
use crate::web::ui::hidden_field;

pub const PER_PAGE: [usize; 4] = [10, 25, 50, 100];
pub const DEFAULT_PER: usize = 50;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fact {
    Status,
    Use,
    Image,
    Ports,
}

impl Fact {
    pub const ALL: [Fact; 4] = [Fact::Status, Fact::Use, Fact::Image, Fact::Ports];
    const SHOWN_FIRST: [Fact; 2] = [Fact::Status, Fact::Use];

    pub fn key(self) -> &'static str {
        match self {
            Fact::Status => "status",
            Fact::Use => "use",
            Fact::Image => "image",
            Fact::Ports => "ports",
        }
    }

    fn word(self) -> &'static str {
        match self {
            Fact::Status => words::FACT_STATUS,
            Fact::Use => words::FACT_USE,
            Fact::Image => words::FACT_IMAGE,
            Fact::Ports => words::FACT_PORTS,
        }
    }
}

/// The view the address asks for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct View {
    pub per: usize,
    pub page: usize,
    pub facts: Vec<Fact>,
}

impl Default for View {
    fn default() -> Self {
        Self {
            per: DEFAULT_PER,
            page: 1,
            facts: Fact::SHOWN_FIRST.to_vec(),
        }
    }
}

impl View {
    /// `per` (one of [`PER_PAGE`]), `page` (from 1), and the facts ticked
    /// (`fact=…`, once the form says it chose with `facts=set`).
    pub fn from_query(query: &FormAnswers) -> Self {
        let per = query
            .get("per")
            .and_then(|per| per.parse().ok())
            .filter(|per| PER_PAGE.contains(per))
            .unwrap_or(DEFAULT_PER);
        let page = query
            .get("page")
            .and_then(|page| page.parse().ok())
            .filter(|page: &usize| (1..=10_000).contains(page))
            .unwrap_or(1);
        let facts = if query.get("facts") == Some("set") {
            Fact::ALL
                .into_iter()
                .filter(|fact| {
                    query
                        .pairs()
                        .any(|(name, value)| name == "fact" && value == fact.key())
                })
                .collect()
        } else {
            Fact::SHOWN_FIRST.to_vec()
        };
        Self { per, page, facts }
    }

    pub fn shows(&self, fact: Fact) -> bool {
        self.facts.contains(&fact)
    }

    /// What every link on the list adds to keep this view (not the page).
    pub fn query(&self) -> String {
        let mut kept = String::new();
        if self.per != DEFAULT_PER {
            kept.push_str("&per=");
            kept.push_str(&self.per.to_string());
        }
        if self.facts != Fact::SHOWN_FIRST {
            kept.push_str("&facts=set");
            for fact in &self.facts {
                kept.push_str("&fact=");
                kept.push_str(fact.key());
            }
        }
        kept
    }

    /// This page's part of `items`, the page it is (kept in range), and how
    /// many pages there are.
    pub fn slice<'a, T>(&self, items: &'a [T]) -> (&'a [T], usize, usize) {
        let pages = items.len().div_ceil(self.per).max(1);
        let page = self.page.min(pages);
        let start = (page - 1) * self.per;
        let end = (start + self.per).min(items.len());
        (&items[start..end], page, pages)
    }
}

/// A card's quick links, each only where the machine allows it:
/// `(words, address)`.
pub fn quick_links(
    machine: &Machine,
    container: &ghostship_proto::Container,
) -> Vec<(&'static str, String)> {
    if !words::container_name_ok(&container.name) {
        return Vec::new();
    }
    let allows = |word: &str| machine.allowed.iter().any(|given| given == word);
    let tab = |tab: Tab| container_address(&machine.id, &container.name, Some(tab.key()));
    let mut links = vec![(words::QUICK_DETAILS, tab(Tab::Details))];
    if allows("stats") {
        links.push((words::QUICK_STATS, tab(Tab::Stats)));
    }
    if allows("logs") {
        links.push((words::QUICK_LOGS, tab(Tab::Logs)));
    }
    if crate::web::pages::container_console::offered(machine, container).is_ok() {
        links.push((
            words::QUICK_CONSOLE,
            crate::web::pages::container_console::console_address(&machine.id, &container.name),
        ));
    }
    links
}

pub fn quick_links_markup(machine: &Machine, container: &ghostship_proto::Container) -> Markup {
    let links = quick_links(machine, container);
    html! {
        @if !links.is_empty() {
            p.quick-links {
                @for (word, address) in &links {
                    a href=(address) aria-label=(words::quick_label(word, &container.name)) { (word) }
                }
            }
        }
    }
}

/// The small form above the cards: how many to a page, which facts.
/// `base`: the tab's address; `show`: the filter kept.
pub fn view_form(machine: &str, show: &str, view: &View) -> Markup {
    html! {
        form.container-view method="get" action=(crate::web::pages::common::MACHINES_ONE) {
            (hidden_field("id", machine))
            (hidden_field("tab", "containers"))
            (hidden_field("show", show))
            (hidden_field("facts", "set"))
            label for="view-per" { (words::VIEW_PER_PAGE) }
            select #view-per name="per" {
                @for per in PER_PAGE { option value=(per) selected[per == view.per] { (per) } }
            }
            fieldset.container-facts {
                legend { (words::VIEW_FACTS) }
                @for fact in Fact::ALL {
                    span.checkbox-row {
                        input id=(["fact-", fact.key()].concat()) type="checkbox" name="fact" value=(fact.key()) checked[view.shows(fact)];
                        label for=(["fact-", fact.key()].concat()) { (fact.word()) }
                    }
                }
            }
            button.button.button-secondary type="submit" { (words::VIEW_APPLY) }
        }
    }
}

/// Previous and next, when there is more than one page. `base` already
/// keeps the filter and the view.
pub fn pager(base: &str, page: usize, pages: usize) -> Markup {
    let to = |page: usize| [base, "&page=", &page.to_string()].concat();
    html! {
        @if pages > 1 {
            nav.pager aria-label=(words::PAGES) {
                @if page > 1 { a href=(to(page - 1)) rel="prev" { (words::PAGE_PREVIOUS) } }
                span { (words::page_of(page, pages)) }
                @if page < pages { a href=(to(page + 1)) rel="next" { (words::PAGE_NEXT) } }
            }
        }
    }
}

#[cfg(test)]
#[path = "../container_list_view_tests.rs"]
mod tests;
