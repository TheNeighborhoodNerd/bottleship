# Shared UI pieces

Every section (Hosts, Containers, Network, Status, Settings) draws its tabs,
choices, state chips, bars and empty parts with these, so the sections look
and behave as one product. Code: `src/web/pieces/`. CSS: the "Shared
pieces" block at the end of `static/bottleship.css`. A theme restyles the
classes below, never a section on its own.

Rules every piece keeps: plain links and forms (works without a script);
the current or chosen item said to screen readers and shown by shape or
weight, never by colour alone; theme tokens only (`--text`, `--muted`,
`--accent`, `--hairline`, `--layer-*`, `--done`, `--important`,
`--problem`); desktop first, checked at 1440 and 1920 px; no other
product's name in any word.

## Tabs inside a section: `pieces::tabs::strip`

```rust
use crate::web::pieces::tabs::{self, Out, Strip, Tab};
tabs::strip(&Strip {
    label: words::TABS_NAV,               // "Parts of this host"
    tabs: vec![Tab { href, label: words::TAB_DRIVES, count: Some(1), current: true }, /* … */],
    out: vec![Out { href: "/containers?host=…".into(), label: "Containers", count: Some(42), title: "…" }],
    out_label: words::TABS_ELSEWHERE,     // "Elsewhere for this host"
    live: Some("tabs"),                   // data-live name, if the page refreshes counts
})
```

- Each tab is its own address (`?tab=…`), so it can be bookmarked.
- Counts show only above zero, in a small pill after the label.
- `out` links leave the section filtered to the page's subject (one home
  per thing); they sit apart at the end of the strip with a ↗ mark and
  "(opens another section)" for screen readers.
- Class `section-tabs`. Replaces `machine-tabs`, `engine-nav` and the
  section uses of `ui::tabs` as each section moves over.

## Segmented choice: `pieces::tabs::choice`

Range (1 hour … 30 days), Average · Highest, Table · Cards, All 5 · Up 3 ·
Down 2. Each choice is a link; the chosen one carries `aria-current="true"`
and is filled. Class `choice`. Replaces `range-nav`.

## State chip and dot: `pieces::chips::state`, `pieces::chips::dot`

`State::{Good, Warning, Problem, Stopped, Unknown, Paused}`, each with its
own shape (● ▲ ■ ○ ◌ ‖). `state(State::Problem, "Down")` is shape + word;
`dot(State::Good, "Up")` is the shape alone before a name, with the word
for screen readers and as the title. Colours: `--done`, `--important`,
`--problem`, `--muted`. Words stay the section's own ("Up", "Failing",
"No data").

## Bar with colour steps: `pieces::chips::bar`

`bar(share, "71 %", chips::level_of(share, warning, critical))`: the number
with its level in words ("71 % (warning)"), then a small square-ended bar
in the good colour, then warning and problem colours past each limit.

## Empty parts and Ghostship: `pieces::chips::empty`, `needs_ghostship`

`empty(what, how)`: what would be here, and how to get it there.
`needs_ghostship(Needs::Allow("drives") | Needs::Update | Needs::Pair)`: the
one wording for "that host's Ghostship must do something first".

## Coming next

- `pieces::list`: the list bar (choices with counts, search, Columns,
  Table · Cards, actions on the right), sortable headers, pager, bulk bar,
  and `detail_head` (back link, state + title, facts line, actions).
- `pieces::chart`: a chart card with several series, y labels, time ticks,
  a legend, hover values, the shared marker and drag-to-zoom; range and
  Average · Highest through `choice`.

## Long lists: `pieces::list`

State lives in the address, with the users table's names: `q`, `sort` + `dir=up|down`, `page`, `per`, `cols`.

```rust
use crate::web::pieces::list::{self, Bar, Column, Page, Search, View};
let view = View::read("/containers?part=all", |key| context.query.get(key).map(str::to_string));
// filter by view.search, sort by view.sort, then:
let page = Page::of(rows.len(), &view);
let shown = view.shown(&OWN_COLUMNS);           // the person's pick, or yours
html! {
    (list::bar(&view, &Bar { choices: Some((label, choices)), search: Some(Search { label, keep: vec![("part", "all".into())] }),
                             columns, own_columns: &OWN_COLUMNS, actions: html! { a.button href=… { "Add" } } }))
    table { thead { tr { (list::sort_head(&view, "name", "Name")) … } } tbody { @for row in page.rows(&rows) { … } } }
    (list::pager(&view, &page))
}
```

- Sort heads go up, then down, then back to the list's own order, always from page one; `aria-sort` says the order.
- The Columns menu is links (no script); a column marked `fixed` is listed but can't be hidden.
- Rows a page: 10, 25 (default), 50, 100, as on the users table. The choice shows once there are more than 10.
- Not in it yet: picking rows for a bulk action, and remembering a person's columns between visits (today the pick lives in the address).
