//! Long lists: the bar above them (choices with counts, a search, a Columns
//! menu, actions), sortable column heads, and the pager under them. Every
//! list keeps its state in the address, with the same names the users
//! table uses: `q` (search), `sort` and `dir=up|down`, `page`, `per`
//! (rows a page), and `cols` (shown columns, comma separated). Plain links
//! and one GET form: it works without a script.

use maud::{Markup, html};

use super::tabs::{self, Choice};
use super::words;

pub use crate::web::user_table::{ALL, DEFAULT_SIZE, PAGE_SIZES, usual_size};

use crate::web::user_table::{size_from, size_word};

/// A list's place: what the address says, read once.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct View {
    /// The page's address with its own other choices ("/containers?part=all").
    pub base: String,
    pub search: String,
    /// The sorted column's key, and whether it runs up (A to Z, low to high).
    pub sort: Option<(String, bool)>,
    pub page: usize,
    pub size: usize,
    /// The list's own rows a page, which the address leaves out.
    pub usual: usize,
    /// Shown columns' keys, when the person picked; None is the list's own.
    pub cols: Option<Vec<String>>,
}

impl View {
    /// For a list that can't draw every row at once: "All" is `most` there,
    /// whether the address says it or the person's own choice does.
    pub fn without_all(mut self, most: usize) -> Self {
        for rows in [&mut self.size, &mut self.usual] {
            if *rows == ALL {
                *rows = most;
            }
        }
        self
    }

    /// From the address's values (`get` is the page's query reader).
    pub fn read(base: &str, get: impl Fn(&str) -> Option<String>) -> Self {
        Self::read_usually(base, DEFAULT_SIZE, get)
    }

    /// The same, for a list whose own rows a page is not the usual one. A
    /// person's own choice comes before either.
    pub fn read_usually(base: &str, usual: usize, get: impl Fn(&str) -> Option<String>) -> Self {
        let usual = usual_size(usual);
        let sort = get("sort")
            .filter(|key| !key.is_empty())
            .map(|key| (key, get("dir").as_deref() != Some("down")));
        let size = get("per")
            .and_then(|text| size_from(&text))
            .unwrap_or(usual);
        Self {
            base: base.to_string(),
            search: get("q").unwrap_or_default().trim().to_string(),
            sort,
            page: get("page")
                .and_then(|text| text.parse().ok())
                .unwrap_or(1)
                .max(1),
            size,
            usual,
            cols: get("cols").map(|text| {
                text.split(',')
                    .filter(|key| !key.is_empty())
                    .map(str::to_string)
                    .collect()
            }),
        }
    }

    /// The address with these changes; empty parts are left out.
    fn with(
        &self,
        sort: Option<&(String, bool)>,
        page: usize,
        size: usize,
        cols: Option<&[String]>,
    ) -> String {
        let encode = crate::web::form::percent_encode;
        let mut parts: Vec<String> = Vec::new();
        if !self.search.is_empty() {
            parts.push(["q=", &encode(&self.search)].concat());
        }
        if let Some((key, up)) = sort {
            parts.push(["sort=", &encode(key)].concat());
            parts.push(["dir=", if *up { "up" } else { "down" }].concat());
        }
        if page > 1 {
            parts.push(format!("page={page}"));
        }
        if size != self.usual {
            parts.push(["per=", &size_word(size)].concat());
        }
        if let Some(cols) = cols {
            parts.push(["cols=", &encode(&cols.join(","))].concat());
        }
        if parts.is_empty() {
            return self.base.clone();
        }
        let join = if self.base.contains('?') { "&" } else { "?" };
        [self.base.as_str(), join, &parts.join("&")].concat()
    }

    /// The same list on another page.
    pub fn page_link(&self, page: usize) -> String {
        self.with(self.sort.as_ref(), page, self.size, self.cols.as_deref())
    }

    /// A column head's link: sorted up first, then down, then back to the
    /// list's own order; always from the first page.
    pub fn sort_link(&self, key: &str) -> String {
        let next = match &self.sort {
            Some((now, true)) if now == key => Some((key.to_string(), false)),
            Some((now, false)) if now == key => None,
            _ => Some((key.to_string(), true)),
        };
        self.with(next.as_ref(), 1, self.size, self.cols.as_deref())
    }

    /// Whether `key` is sorted now, and which way.
    pub fn sorted(&self, key: &str) -> Option<bool> {
        self.sort
            .as_ref()
            .filter(|(now, _)| now == key)
            .map(|(_, up)| *up)
    }

    /// Shown columns: the person's pick, or the list's own.
    pub fn shown<'a>(&'a self, own: &'a [&'a str]) -> Vec<&'a str> {
        match &self.cols {
            Some(cols) => cols.iter().map(String::as_str).collect(),
            None => own.to_vec(),
        }
    }

    /// The link that shows or hides one column.
    pub fn toggle_link(&self, own: &[&str], key: &str) -> String {
        let mut cols: Vec<String> = self.shown(own).into_iter().map(str::to_string).collect();
        if let Some(at) = cols.iter().position(|col| col == key) {
            cols.remove(at);
        } else {
            cols.push(key.to_string());
        }
        self.with(self.sort.as_ref(), self.page, self.size, Some(&cols))
    }
}

/// Where a list of `total` rows is: the page clamped to the pages there are.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Page {
    pub page: usize,
    pub pages: usize,
    pub total: usize,
    pub size: usize,
}

impl Page {
    pub fn of(total: usize, view: &View) -> Self {
        let size = view.size.max(1);
        let pages = total.div_ceil(size).max(1);
        Self {
            page: view.page.min(pages),
            pages,
            total,
            size,
        }
    }

    /// This page's rows of the whole, sorted list.
    pub fn rows<'a, T>(&self, all: &'a [T]) -> &'a [T] {
        let start = (self.page - 1).saturating_mul(self.size).min(all.len());
        &all[start..start.saturating_add(self.size).min(all.len())]
    }
}

/// A sortable column head: a link that turns the order round, with the
/// order said to screen readers by `aria-sort`.
pub fn sort_head(view: &View, key: &str, label: &str) -> Markup {
    let sorted = view.sorted(key);
    let aria = match sorted {
        Some(true) => "ascending",
        Some(false) => "descending",
        None => "none",
    };
    html! {
        th scope="col" aria-sort=(aria) {
            a.sort-link href=(view.sort_link(key)) {
                (label)
                (sort_mark(sorted))
            }
        }
    }
}

/// The one look for a sorted column's direction (↑ or ↓), for every
/// sortable table, the shared list's or a page's own.
pub fn sort_mark(sorted: Option<bool>) -> Markup {
    html! {
        @if let Some(up) = sorted {
            " " span.sort-mark aria-hidden="true" { (if up { words::SORT_UP } else { words::SORT_DOWN }) }
        }
    }
}

/// The search box: a GET form back to the list, keeping the page's own
/// choices (`keep`) and starting again from the first page.
#[derive(Debug, Clone)]
pub struct Search<'a> {
    pub label: &'a str,
    /// Hidden fields the page needs kept ("part", "host").
    pub keep: Vec<(&'a str, String)>,
}

/// One column in the Columns menu.
#[derive(Debug, Clone)]
pub struct Column<'a> {
    pub key: &'a str,
    pub label: &'a str,
    /// Always shown (the name): listed, but not a link.
    pub fixed: bool,
}

/// The bar above a list. Each part is left out when empty.
pub struct Bar<'a> {
    /// The filter choices with their counts ("All 12", "Down 1").
    pub choices: Option<(&'a str, Vec<Choice<'a>>)>,
    pub search: Option<Search<'a>>,
    /// Every column that can be shown, and the list's own pick.
    pub columns: Vec<Column<'a>>,
    pub own_columns: &'a [&'a str],
    /// Buttons at the end of the bar ("Add a host").
    pub actions: Markup,
}

pub fn bar(view: &View, bar: &Bar<'_>) -> Markup {
    html! {
        div.list-bar {
            @if let Some((label, choices)) = &bar.choices {
                (tabs::choice(label, choices))
            }
            @if let Some(search) = &bar.search {
                (search_form(view, search))
            }
            @if !bar.columns.is_empty() {
                (columns_menu(view, &bar.columns, bar.own_columns))
            }
            div.list-actions { (bar.actions) }
        }
    }
}

/// The search box on its own, for a list that draws its own head.
pub fn search_form(view: &View, search: &Search<'_>) -> Markup {
    let action = view.base.split('?').next().unwrap_or_default();
    html! {
        form.list-search role="search" method="get" action=(action) {
            @for (name, value) in &search.keep {
                input type="hidden" name=(name) value=(value);
            }
            @if let Some((key, up)) = &view.sort {
                input type="hidden" name="sort" value=(key);
                input type="hidden" name="dir" value=(if *up { "up" } else { "down" });
            }
            @if view.size != view.usual { input type="hidden" name="per" value=(size_word(view.size)); }
            @if let Some(cols) = &view.cols { input type="hidden" name="cols" value=(cols.join(",")); }
            label.visually-hidden for="list-search" { (search.label) }
            input.text-input #list-search type="search" name="q" value=(view.search) placeholder=(search.label);
            button.button.button-secondary type="submit" { (words::SEARCH) }
        }
    }
}

/// The Columns menu on its own.
pub fn columns_menu(view: &View, columns: &[Column<'_>], own: &[&str]) -> Markup {
    let shown = view.shown(own);
    html! {
        // The same name as the containers' State menu: opening one closes the other.
        details.list-columns name="ct-head-menu" {
            summary.button.button-secondary { (words::COLUMNS) }
            ul {
                @for column in columns {
                    @let on = column.fixed || shown.contains(&column.key);
                    li {
                        @if column.fixed {
                            span.list-column.list-column-on { (column.label) }
                        } @else {
                            a.list-column.list-column-on[on] href=(view.toggle_link(own, column.key)) aria-pressed=(on) { (column.label) }
                        }
                    }
                }
            }
        }
    }
}

/// Under a list: how many are shown, the pages, and rows a page.
pub fn pager(view: &View, page: &Page) -> Markup {
    // Saturating: "All" is as many rows a page as there could be.
    let first = (page.page - 1).saturating_mul(page.size) + 1;
    let last = page.page.saturating_mul(page.size).min(page.total);
    pager_of(view, page, first, last)
}

/// The pager of a list whose pages aren't all `size` long: `first` and `last`
/// are the rows this page shows, counted from 1.
pub fn pager_of(view: &View, page: &Page, first: usize, last: usize) -> Markup {
    pager_offering(view, page, first, last, true)
}

/// The same under a list that keeps "All" out (see `View::without_all`).
pub fn pager_without_all(view: &View, page: &Page, first: usize, last: usize) -> Markup {
    pager_offering(view, page, first, last, false)
}

fn pager_offering(view: &View, page: &Page, first: usize, last: usize, all: bool) -> Markup {
    let sizes: Vec<Choice<'_>> = PAGE_SIZES
        .iter()
        .chain(all.then_some(&ALL))
        .map(|size| Choice {
            href: view.with(view.sort.as_ref(), 1, *size, view.cols.as_deref()),
            label: words::size_label(*size),
            count: None,
            chosen: *size == page.size,
        })
        .collect();
    html! {
        div.list-pager {
            p.list-count {
                @if page.pages > 1 { (words::showing(first, last, page.total)) } @else { (words::in_all(page.total)) }
            }
            @if page.pages > 1 {
                nav.list-pages aria-label=(words::PAGES) {
                    @if page.page > 1 {
                        a rel="prev" href=(view.page_link(page.page - 1)) { (words::PREVIOUS) }
                    }
                    @for number in numbers(page.page, page.pages) {
                        @if let Some(number) = number {
                            @if number == page.page {
                                a href=(view.page_link(number)) aria-current="page" { (number) }
                            } @else {
                                a href=(view.page_link(number)) { (number) }
                            }
                        } @else {
                            span.list-gap aria-hidden="true" { "…" }
                        }
                    }
                    @if page.page < page.pages {
                        a rel="next" href=(view.page_link(page.page + 1)) { (words::NEXT) }
                    }
                }
            }
            @if page.total > PAGE_SIZES[0] {
                (tabs::choice(words::PER_PAGE, &sizes))
            }
        }
    }
}

/// Page numbers to show: the first, the last, and two each side of this
/// one; None is a gap.
pub fn numbers(page: usize, pages: usize) -> Vec<Option<usize>> {
    let mut out: Vec<Option<usize>> = Vec::new();
    for number in 1..=pages {
        if number == 1 || number == pages || number.abs_diff(page) <= 2 {
            out.push(Some(number));
        } else if out.last().is_some_and(Option::is_some) {
            out.push(None);
        }
    }
    out
}
