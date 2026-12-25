//! Checking an edit-mode save (step s64, 64b) before anything is written.
//!
//! Edit mode sends the whole board at once (see the plan, "64b in detail"):
//! its tabs, containers and items, each with a place in every layout. This
//! module checks all of it against the board as it is ([`Existing`]) and
//! either refuses the whole save, saying what is wrong, or returns a
//! [`Checked`] board that the database code writes in one transaction.
//! It reads nothing and writes nothing, so it is tested on its own.

use std::collections::{HashMap, HashSet};

use serde::Deserialize;
use serde_json::{Map, Value};

use super::MAX_TABS;
use super::grid::{self, Rect};
use super::shape::ContainerOptions;
use super::widgets::{self, OptionRefused};

/// Most containers and items one board may have.
pub const MAX_CONTAINERS: usize = 200;
pub const MAX_ITEMS: usize = 500;
/// Deepest a container can be inside other containers (a tab's own are 1).
pub const MAX_DEPTH: usize = 4;
/// The longest board save edit mode may send, in bytes.
pub const MAX_SAVE_BYTES: usize = 256 * 1024;
/// Longest tab, container or item name, in characters.
pub const MAX_NAME_CHARS: usize = 64;

/// Something that exists (its number) or that the page made in this save
/// (`"n<k>"`).
#[derive(Debug, Clone, PartialEq, Eq, Hash, Deserialize)]
#[serde(untagged)]
pub enum Ref {
    Old(i64),
    New(String),
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SavePlace {
    pub layout: i64,
    pub parent: Ref,
    pub x: u16,
    pub y: u16,
    pub w: u16,
    pub h: u16,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SaveTab {
    pub id: Ref,
    pub name: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SaveContainer {
    pub id: Ref,
    pub name: String,
    #[serde(default)]
    pub options: Value,
    pub places: Vec<SavePlace>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SaveItem {
    pub id: Ref,
    /// Only for a new item, or to change an item's options: then all three.
    #[serde(default)]
    pub kind: Option<String>,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub options: Option<Value>,
    /// The item a new one is a copy of: who may see it is copied too.
    #[serde(default)]
    pub copy_of: Option<i64>,
    /// For a new app card: which of the board apps it opens.
    #[serde(default)]
    pub app: Option<i64>,
    /// For a link card: where it leads.
    #[serde(default)]
    pub address: Option<String>,
    pub places: Vec<SavePlace>,
}

/// What edit mode sends.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SaveBoard {
    pub board: i64,
    /// The board's change counter when the page was drawn.
    pub changes: i64,
    pub tabs: Vec<SaveTab>,
    pub containers: Vec<SaveContainer>,
    pub items: Vec<SaveItem>,
}

/// One of the board's layouts, as stored.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExistingLayout {
    pub id: i64,
    pub columns: u16,
    pub is_base: bool,
    /// Still made from Base: a missing place is made, not refused.
    pub from_base: bool,
}

/// The board as stored, as far as a save needs to know it.
#[derive(Debug, Clone, Default)]
pub struct Existing {
    pub board: i64,
    pub changes: i64,
    pub layouts: Vec<ExistingLayout>,
    pub tabs: HashSet<i64>,
    pub containers: HashSet<i64>,
    /// Each item's kind, by tile id.
    pub items: HashMap<i64, String>,
}

/// Why a save was refused. Names are what the admin sees on the board.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SaveRefused {
    /// The board was changed since the page was drawn.
    ChangedElsewhere,
    WrongBoard,
    TooMany {
        what: &'static str,
        max: usize,
    },
    NoTab,
    NameTooLong {
        name: String,
    },
    /// The same tab, container or item twice, or a new id that isn't `n<k>`.
    BadId {
        id: String,
    },
    /// An item or container this board doesn't have.
    Unknown {
        id: String,
    },
    UnknownKind {
        kind: String,
    },
    /// A new item without its kind, title and options.
    Incomplete {
        id: String,
    },
    Options {
        id: String,
        problems: Vec<OptionRefused>,
    },
    /// Choosing connected apps asks for two-factor.
    Connections {
        id: String,
    },
    /// A link card's address isn't one, or another kind was sent one.
    Address {
        id: String,
    },
    /// An app card's app isn't one of the board apps, or none was chosen.
    App {
        id: String,
    },
    UnknownLayout {
        id: String,
    },
    /// No place in a layout that the admin arranged by hand.
    MissingPlace {
        id: String,
    },
    /// Not in the same tab or container in every layout.
    SplitParent {
        id: String,
    },
    UnknownParent {
        id: String,
    },
    /// Containers inside each other in a circle, or too deep.
    Loop {
        id: String,
    },
    TooDeep {
        id: String,
    },
    /// Doesn't fit, or overlaps something, in one layout.
    Grid {
        id: String,
        layout: i64,
        problem: grid::Refused,
    },
}

/// A checked item, ready to write.
#[derive(Debug, Clone, PartialEq)]
pub struct CheckedItem {
    pub id: Ref,
    /// Kind, title and cleaned options, when they are to be written.
    pub content: Option<(String, String, Map<String, Value>)>,
    /// A new item's original, on this board and of the same kind.
    pub copy_of: Option<i64>,
    /// A new app card's app.
    pub app: Option<i64>,
    /// A link card's address, when it is to be written.
    pub address: Option<String>,
    pub parent: Ref,
    /// One place per layout of the board.
    pub places: Vec<(i64, Rect)>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct CheckedContainer {
    pub id: Ref,
    pub name: String,
    pub options: Map<String, Value>,
    pub parent: Ref,
    pub places: Vec<(i64, Rect)>,
}

/// A save that passed every check.
#[derive(Debug, Clone, PartialEq)]
pub struct Checked {
    pub tabs: Vec<(Ref, String)>,
    pub containers: Vec<CheckedContainer>,
    pub items: Vec<CheckedItem>,
    /// Items the board has that the save left out: to be removed.
    pub removed_items: Vec<i64>,
    pub removed_sections: Vec<i64>,
}

pub(crate) fn show(id: &Ref) -> String {
    match id {
        Ref::Old(number) => number.to_string(),
        Ref::New(name) => name.clone(),
    }
}

fn new_id_ok(id: &Ref) -> bool {
    match id {
        Ref::Old(_) => true,
        Ref::New(name) => {
            name.len() <= 12
                && name.strip_prefix('n').is_some_and(|rest| {
                    !rest.is_empty() && rest.bytes().all(|byte| byte.is_ascii_digit())
                })
        }
    }
}

/// Container options kept: the ones step 48 draws (see `shape.rs`).
fn clean_container_options(given: &Value) -> Map<String, Value> {
    match ContainerOptions::from_json(&given.to_string()).to_json() {
        Value::Object(clean) => clean,
        _ => Map::new(),
    }
}

/// Puts every card of a deck (#583) where the deck is: the deck's width,
/// and its height less the row the card names take. Whatever place the page
/// sent for a card is not used.
fn fill_decks(containers: &mut [CheckedContainer]) -> HashSet<Ref> {
    let decks: HashMap<Ref, Vec<(i64, Rect)>> = containers
        .iter()
        .filter(|c| c.options.get("deck") == Some(&Value::Bool(true)))
        .map(|c| (c.id.clone(), c.places.clone()))
        .collect();
    for card in containers {
        if let Some(places) = decks.get(&card.parent) {
            card.places = places
                .iter()
                .map(|(layout, deck)| {
                    let rows = deck.h.saturating_sub(1).max(1);
                    (*layout, Rect::new(0, 0, deck.w, rows))
                })
                .collect();
            // A card is not itself a deck.
            for key in ["deck", "rotate", "seconds"] {
                card.options.remove(key);
            }
        }
    }
    // Ones that were cards no longer count.
    decks.into_keys().collect()
}

/// Checks a save against the board as stored. Every problem found is
/// returned, not only the first, so the page can mark them all.
pub fn check(save: &SaveBoard, existing: &Existing) -> Result<Checked, Vec<SaveRefused>> {
    if save.board != existing.board {
        return Err(vec![SaveRefused::WrongBoard]);
    }
    if save.changes != existing.changes {
        return Err(vec![SaveRefused::ChangedElsewhere]);
    }
    let mut refused = Vec::new();
    if save.tabs.is_empty() {
        refused.push(SaveRefused::NoTab);
    }
    for (what, count, max) in [
        ("tabs", save.tabs.len(), MAX_TABS),
        ("containers", save.containers.len(), MAX_CONTAINERS),
        ("items", save.items.len(), MAX_ITEMS),
    ] {
        if count > max {
            refused.push(SaveRefused::TooMany { what, max });
        }
    }
    if !refused.is_empty() {
        return Err(refused);
    }

    // Ids: each once, new ones well formed, old ones this board's own.
    // Tabs and containers share one table and items have their own, so an
    // old tab and an old item may have the same number; new ids ("n3") are
    // one list for the whole save.
    let mut seen: HashSet<Ref> = HashSet::new();
    let mut seen_items: HashSet<Ref> = HashSet::new();
    let mut tabs: HashSet<Ref> = HashSet::new();
    let mut containers: HashSet<Ref> = HashSet::new();
    let names = save
        .tabs
        .iter()
        .map(|tab| (&tab.id, tab.name.as_str(), true))
        .chain(
            save.containers
                .iter()
                .map(|c| (&c.id, c.name.as_str(), false)),
        );
    for (id, name, is_tab) in names {
        if !new_id_ok(id) || !seen.insert(id.clone()) {
            refused.push(SaveRefused::BadId { id: show(id) });
        }
        if let Ref::Old(number) = id {
            let known = if is_tab {
                &existing.tabs
            } else {
                &existing.containers
            };
            if !known.contains(number) {
                refused.push(SaveRefused::Unknown { id: show(id) });
            }
        }
        if name.chars().count() > MAX_NAME_CHARS {
            refused.push(SaveRefused::NameTooLong {
                name: name.chars().take(20).collect(),
            });
        }
        if is_tab {
            tabs.insert(id.clone())
        } else {
            containers.insert(id.clone())
        };
    }
    for item in &save.items {
        let first_time = match item.id {
            Ref::Old(_) => seen_items.insert(item.id.clone()),
            Ref::New(_) => seen.insert(item.id.clone()),
        };
        if !new_id_ok(&item.id) || !first_time {
            refused.push(SaveRefused::BadId { id: show(&item.id) });
        }
        if let Ref::Old(number) = item.id
            && !existing.items.contains_key(&number)
        {
            refused.push(SaveRefused::Unknown { id: show(&item.id) });
        }
    }
    if !refused.is_empty() {
        return Err(refused);
    }

    // Places: one per layout (made from Base where allowed), one parent.
    let layouts: HashMap<i64, ExistingLayout> = existing
        .layouts
        .iter()
        .map(|layout| (layout.id, *layout))
        .collect();
    let mut checked_containers = Vec::new();
    for container in &save.containers {
        if let Some((parent, places)) = places_of(
            &container.id,
            &container.places,
            &layouts,
            &existing.layouts,
            &mut refused,
        ) {
            checked_containers.push(CheckedContainer {
                id: container.id.clone(),
                name: container.name.trim().to_string(),
                options: clean_container_options(&container.options),
                parent,
                places,
            });
        }
    }
    let mut checked_items = Vec::new();
    for item in &save.items {
        // A copy of something else would be seen by whoever sees the board.
        if let Some(original) = item.copy_of
            && (!matches!(item.id, Ref::New(_))
                || existing.items.get(&original) != item.kind.as_ref())
        {
            refused.push(SaveRefused::Unknown { id: show(&item.id) });
        }
        let content = match (&item.kind, &item.title, &item.options, &item.id) {
            (Some(kind), Some(title), Some(options), _) => match widgets::definition(kind) {
                None => {
                    refused.push(SaveRefused::UnknownKind {
                        kind: kind.chars().take(40).collect(),
                    });
                    None
                }
                Some(definition) => {
                    if matches!(item.id, Ref::New(_)) && !definition.addable_in_edit_mode() {
                        // Step 9's other kinds keep things outside their
                        // options, so they are added on the admin page.
                        refused.push(SaveRefused::UnknownKind { kind: kind.clone() });
                    }
                    if let Ref::Old(number) = item.id
                        && existing
                            .items
                            .get(&number)
                            .is_some_and(|stored| stored != kind)
                    {
                        // Changing what an item is would leave its old data
                        // (keys, history) behind: remove it and add a new one.
                        refused.push(SaveRefused::UnknownKind { kind: kind.clone() });
                    }
                    if title.chars().count() > MAX_NAME_CHARS {
                        refused.push(SaveRefused::NameTooLong {
                            name: title.chars().take(20).collect(),
                        });
                    }
                    match widgets::clean_options(definition, options) {
                        Ok(clean) => Some((kind.clone(), title.trim().to_string(), clean)),
                        Err(problems) => {
                            refused.push(SaveRefused::Options {
                                id: show(&item.id),
                                problems,
                            });
                            None
                        }
                    }
                }
            },
            (None, None, None, Ref::Old(_)) => None,
            _ => {
                refused.push(SaveRefused::Incomplete { id: show(&item.id) });
                None
            }
        };
        let is_new = matches!(item.id, Ref::New(_));
        let kind = item.kind.as_deref().unwrap_or("");
        let address = match &item.address {
            None => None,
            Some(address) => {
                let checked = crate::dashboards::check_address(address).ok();
                if kind != "link" || checked.is_none() {
                    refused.push(SaveRefused::Address { id: show(&item.id) });
                }
                checked
            }
        };
        if is_new && kind == "link" && address.is_none() && item.copy_of.is_none() {
            refused.push(SaveRefused::Address { id: show(&item.id) });
        }
        let app_fits = match item.app {
            Some(_) => is_new && kind == "app" && item.copy_of.is_none(),
            None => !is_new || kind != "app" || item.copy_of.is_some(),
        };
        if !app_fits {
            refused.push(SaveRefused::App { id: show(&item.id) });
        }
        if let Some((parent, places)) = places_of(
            &item.id,
            &item.places,
            &layouts,
            &existing.layouts,
            &mut refused,
        ) {
            checked_items.push(CheckedItem {
                id: item.id.clone(),
                content,
                copy_of: item.copy_of,
                app: item.app,
                address,
                parent,
                places,
            });
        }
    }
    if !refused.is_empty() {
        return Err(refused);
    }

    // The tree: parents exist; containers end in a tab, not too deep.
    let parent_of: HashMap<&Ref, &Ref> = checked_containers
        .iter()
        .map(|container| (&container.id, &container.parent))
        .collect();
    for (id, parent) in checked_containers
        .iter()
        .map(|c| (&c.id, &c.parent))
        .chain(checked_items.iter().map(|i| (&i.id, &i.parent)))
    {
        if !tabs.contains(parent) && !containers.contains(parent) {
            refused.push(SaveRefused::UnknownParent { id: show(id) });
        }
    }
    for container in &checked_containers {
        let mut at = &container.parent;
        let mut depth = 1;
        loop {
            if tabs.contains(at) {
                break;
            }
            if at == &container.id || depth > MAX_DEPTH + 1 {
                refused.push(SaveRefused::Loop {
                    id: show(&container.id),
                });
                break;
            }
            match parent_of.get(at) {
                Some(next) => {
                    at = next;
                    depth += 1;
                }
                None => break,
            }
        }
        if depth > MAX_DEPTH && tabs.contains(at) {
            refused.push(SaveRefused::TooDeep {
                id: show(&container.id),
            });
        }
    }
    if !refused.is_empty() {
        return Err(refused);
    }

    let decks = fill_decks(&mut checked_containers);
    // An item sits on one of a deck's cards, never in the deck itself.
    for item in &checked_items {
        if decks.contains(&item.parent) {
            refused.push(SaveRefused::UnknownParent { id: show(&item.id) });
        }
    }

    // The grid: per layout and per parent, everything fits and nothing
    // overlaps. A tab has the layout's columns and grows; a container has
    // its own width and height in that layout.
    for layout in &existing.layouts {
        let mut by_parent: HashMap<&Ref, Vec<(&Ref, Rect)>> = HashMap::new();
        for (id, parent, places) in checked_containers
            .iter()
            // Cards share their deck's cells: one is shown at a time.
            .filter(|c| !decks.contains(&c.parent))
            .map(|c| (&c.id, &c.parent, &c.places))
            .chain(checked_items.iter().map(|i| (&i.id, &i.parent, &i.places)))
        {
            if let Some((_, rect)) = places.iter().find(|(at, _)| *at == layout.id) {
                by_parent.entry(parent).or_default().push((id, *rect));
            }
        }
        for (parent, children) in by_parent {
            let (columns, rows) = if tabs.contains(parent) {
                (layout.columns, None)
            } else {
                match checked_containers
                    .iter()
                    .find(|c| &c.id == parent)
                    .and_then(|c| {
                        c.places
                            .iter()
                            .find(|(at, _)| *at == layout.id)
                            .map(|(_, rect)| *rect)
                    }) {
                    Some(rect) => (rect.w, Some(rect.h)),
                    None => continue,
                }
            };
            let rects: Vec<Rect> = children.iter().map(|(_, rect)| *rect).collect();
            if let Err(problem) = grid::check(&rects, columns, rows) {
                let index = match problem {
                    grid::Refused::BadSize { index }
                    | grid::Refused::OutOfBounds { index }
                    | grid::Refused::Overlaps { index, .. } => index,
                    grid::Refused::BadColumns => 0,
                };
                let id = children
                    .get(index)
                    .map_or_else(|| show(parent), |(id, _)| show(id));
                refused.push(SaveRefused::Grid {
                    id,
                    layout: layout.id,
                    problem,
                });
            }
        }
    }
    if !refused.is_empty() {
        return Err(refused);
    }

    let kept_items: HashSet<i64> = save
        .items
        .iter()
        .filter_map(|item| match item.id {
            Ref::Old(number) => Some(number),
            Ref::New(_) => None,
        })
        .collect();
    let kept_sections: HashSet<i64> = tabs
        .iter()
        .chain(containers.iter())
        .filter_map(|id| match id {
            Ref::Old(number) => Some(*number),
            Ref::New(_) => None,
        })
        .collect();
    let mut removed_items: Vec<i64> = existing
        .items
        .keys()
        .copied()
        .filter(|id| !kept_items.contains(id))
        .collect();
    removed_items.sort_unstable();
    let mut removed_sections: Vec<i64> = existing
        .tabs
        .iter()
        .chain(existing.containers.iter())
        .copied()
        .filter(|id| !kept_sections.contains(id))
        .collect();
    removed_sections.sort_unstable();

    Ok(Checked {
        tabs: save
            .tabs
            .iter()
            .map(|tab| (tab.id.clone(), tab.name.trim().to_string()))
            .collect(),
        containers: checked_containers,
        items: checked_items,
        removed_items,
        removed_sections,
    })
}

/// One parent and one place per layout for `id`. A layout without a place is
/// made from Base's place when it is still made from Base, and refused when
/// the admin arranged it by hand. Problems go into `refused`.
fn places_of(
    id: &Ref,
    given: &[SavePlace],
    layouts: &HashMap<i64, ExistingLayout>,
    order: &[ExistingLayout],
    refused: &mut Vec<SaveRefused>,
) -> Option<(Ref, Vec<(i64, Rect)>)> {
    let mut parent: Option<&Ref> = None;
    let mut places: HashMap<i64, Rect> = HashMap::new();
    for place in given {
        if !layouts.contains_key(&place.layout) || places.contains_key(&place.layout) {
            refused.push(SaveRefused::UnknownLayout { id: show(id) });
            return None;
        }
        match parent {
            Some(first) if first != &place.parent => {
                refused.push(SaveRefused::SplitParent { id: show(id) });
                return None;
            }
            _ => parent = Some(&place.parent),
        }
        places.insert(place.layout, Rect::new(place.x, place.y, place.w, place.h));
    }
    let Some(parent) = parent else {
        refused.push(SaveRefused::MissingPlace { id: show(id) });
        return None;
    };
    let base = order
        .iter()
        .find(|layout| layout.is_base)
        .and_then(|layout| places.get(&layout.id).copied());
    let mut all = Vec::with_capacity(order.len());
    for layout in order {
        match (places.get(&layout.id), base) {
            (Some(rect), _) => all.push((layout.id, *rect)),
            // Made from Base: Base's place, narrowed to fit, from the left.
            // If that overlaps something, the grid check refuses the save.
            (None, Some(rect)) if layout.from_base => {
                all.push((
                    layout.id,
                    Rect::new(0, rect.y, rect.w.min(layout.columns), rect.h),
                ));
            }
            (None, _) => {
                refused.push(SaveRefused::MissingPlace { id: show(id) });
                return None;
            }
        }
    }
    Some((parent.clone(), all))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn existing() -> Existing {
        Existing {
            board: 3,
            changes: 41,
            layouts: vec![
                ExistingLayout {
                    id: 6,
                    columns: 3,
                    is_base: false,
                    from_base: false,
                },
                ExistingLayout {
                    id: 7,
                    columns: 10,
                    is_base: true,
                    from_base: false,
                },
            ],
            tabs: HashSet::from([12]),
            containers: HashSet::new(),
            items: HashMap::from([(40, "clock".to_string()), (41, "note".to_string())]),
        }
    }

    fn save(value: Value) -> Result<SaveBoard, serde_json::Error> {
        serde_json::from_value(value)
    }

    fn place(layout: i64, parent: Value, x: u16, y: u16, w: u16, h: u16) -> Value {
        json!({"layout": layout, "parent": parent, "x": x, "y": y, "w": w, "h": h})
    }

    #[test]
    fn a_good_save_passes_and_says_what_to_remove() -> Result<(), Box<dyn std::error::Error>> {
        let checked = check(
            &save(json!({
                "board": 3, "changes": 41,
                "tabs": [{"id": 12, "name": " Home "}, {"id": "n1", "name": "Media"}],
                "containers": [{"id": "n2", "name": "Downloads", "options": {"collapsible": true, "x": 1},
                                "places": [place(6, json!("n1"), 0, 0, 3, 2), place(7, json!("n1"), 0, 0, 4, 3)]}],
                "items": [
                    {"id": 40, "places": [place(6, json!(12), 0, 0, 2, 1), place(7, json!(12), 2, 0, 2, 1)]},
                    {"id": "n3", "kind": "clock", "title": "Kitchen", "options": {"showDate": false},
                     "places": [place(6, json!("n2"), 0, 0, 2, 1), place(7, json!("n2"), 0, 0, 2, 1)]}
                ]
            }))?,
            &existing(),
        )
        .map_err(|refused| format!("{refused:?}"))?;
        assert_eq!(checked.removed_items, vec![41]);
        assert!(checked.removed_sections.is_empty());
        assert_eq!(checked.tabs[0], (Ref::Old(12), "Home".to_string()));
        assert_eq!(
            checked.containers[0].options,
            json!({"showLabel": true, "collapsible": true})
                .as_object()
                .cloned()
                .ok_or("map")?
        );
        let clock = &checked.items[1];
        let (kind, title, options) = clock.content.clone().ok_or("content")?;
        assert_eq!((kind.as_str(), title.as_str()), ("clock", "Kitchen"));
        assert_eq!(options["showDate"], json!(false));
        assert_eq!(options["customTimeFormat"], json!("HH:mm"));
        Ok(())
    }

    /// Tabs and items are numbered in different tables: tab 12 and item 12
    /// are two things, not one id given twice.
    #[test]
    fn a_tab_and_an_item_may_share_a_number() -> Result<(), Box<dyn std::error::Error>> {
        let mut board = existing();
        board.items.insert(12, "note".to_string());
        let checked = check(
            &save(json!({
                "board": 3, "changes": 41,
                "tabs": [{"id": 12, "name": "Home"}],
                "containers": [],
                "items": [
                    {"id": 12, "places": [place(6, json!(12), 0, 0, 1, 1), place(7, json!(12), 0, 0, 1, 1)]}
                ]
            }))?,
            &board,
        )
        .map_err(|refused| format!("{refused:?}"))?;
        assert_eq!(checked.items[0].id, Ref::Old(12));
        // An item given twice is still refused.
        let twice = check(
            &save(json!({
                "board": 3, "changes": 41,
                "tabs": [{"id": 12, "name": "Home"}],
                "containers": [],
                "items": [
                    {"id": 40, "places": [place(6, json!(12), 0, 0, 1, 1), place(7, json!(12), 0, 0, 1, 1)]},
                    {"id": 40, "places": [place(6, json!(12), 1, 0, 1, 1), place(7, json!(12), 1, 0, 1, 1)]}
                ]
            }))?,
            &existing(),
        );
        assert!(
            matches!(twice, Err(refused) if refused.contains(&SaveRefused::BadId { id: "40".to_string() }))
        );
        Ok(())
    }

    #[test]
    fn a_save_from_an_old_page_is_refused_whole() -> Result<(), Box<dyn std::error::Error>> {
        let mut stale =
            save(json!({"board": 3, "changes": 40, "tabs": [], "containers": [], "items": []}))?;
        assert_eq!(
            check(&stale, &existing()),
            Err(vec![SaveRefused::ChangedElsewhere])
        );
        stale.board = 4;
        assert_eq!(
            check(&stale, &existing()),
            Err(vec![SaveRefused::WrongBoard])
        );
        Ok(())
    }

    #[test]
    fn unknown_fields_ids_and_kinds_are_refused() -> Result<(), Box<dyn std::error::Error>> {
        assert!(serde_json::from_value::<SaveBoard>(json!({"board": 3, "changes": 41, "tabs": [], "containers": [], "items": [], "sneaky": 1})).is_err());
        let refused = check(
            &save(json!({
                "board": 3, "changes": 41, "tabs": [{"id": 12, "name": "Home"}], "containers": [],
                "items": [
                    {"id": 99, "places": [place(7, json!(12), 0, 0, 1, 1)]},
                    {"id": "../x", "kind": "clock", "title": "", "options": {}, "places": [place(7, json!(12), 1, 0, 1, 1)]},
                ]
            }))?,
            &existing(),
        )
        .err().ok_or("refused")?;
        assert!(refused.contains(&SaveRefused::Unknown { id: "99".into() }));
        assert!(refused.contains(&SaveRefused::BadId { id: "../x".into() }));

        let refused = check(
            &save(json!({
                "board": 3, "changes": 41, "tabs": [{"id": 12, "name": "Home"}], "containers": [],
                "items": [{"id": "n1", "kind": "rootkit", "title": "", "options": {},
                           "places": [place(6, json!(12), 0, 0, 1, 1), place(7, json!(12), 0, 0, 1, 1)]}]
            }))?,
            &existing(),
        )
        .err().ok_or("refused")?;
        assert_eq!(
            refused,
            vec![SaveRefused::UnknownKind {
                kind: "rootkit".into()
            }]
        );
        Ok(())
    }

    #[test]
    fn a_new_item_of_a_kind_the_board_cannot_add_is_refused()
    -> Result<(), Box<dyn std::error::Error>> {
        let refused = check(
            &save(json!({
                "board": 3, "changes": 41, "tabs": [{"id": 12, "name": "Home"}], "containers": [],
                "items": [{"id": "n1", "kind": "machine", "title": "", "options": {},
                           "places": [place(6, json!(12), 0, 0, 1, 1), place(7, json!(12), 0, 0, 1, 1)]}]
            }))?,
            &existing(),
        )
        .err()
        .ok_or("refused")?;
        assert!(refused.contains(&SaveRefused::UnknownKind {
            kind: "machine".into()
        }));
        Ok(())
    }

    #[test]
    fn overlaps_out_of_bounds_and_missing_places_are_refused()
    -> Result<(), Box<dyn std::error::Error>> {
        let refused = check(
            &save(json!({
                "board": 3, "changes": 41, "tabs": [{"id": 12, "name": "Home"}], "containers": [],
                "items": [
                    {"id": 40, "places": [place(6, json!(12), 0, 0, 2, 1), place(7, json!(12), 0, 0, 2, 2)]},
                    {"id": 41, "places": [place(6, json!(12), 2, 0, 2, 1), place(7, json!(12), 1, 1, 1, 1)]},
                ]
            }))?,
            &existing(),
        )
        .err().ok_or("refused")?;
        assert!(
            refused.iter().any(|r| matches!(
                r,
                SaveRefused::Grid {
                    layout: 6,
                    problem: grid::Refused::OutOfBounds { .. },
                    ..
                }
            )),
            "{refused:?}"
        );
        assert!(
            refused.iter().any(|r| matches!(
                r,
                SaveRefused::Grid {
                    layout: 7,
                    problem: grid::Refused::Overlaps { .. },
                    ..
                }
            )),
            "{refused:?}"
        );

        // Mobile was arranged by hand, so a place can't be left out.
        let refused = check(
            &save(json!({
                "board": 3, "changes": 41, "tabs": [{"id": 12, "name": "Home"}], "containers": [],
                "items": [{"id": 40, "places": [place(7, json!(12), 0, 0, 1, 1)]}]
            }))?,
            &existing(),
        )
        .err()
        .ok_or("refused")?;
        assert_eq!(refused, vec![SaveRefused::MissingPlace { id: "40".into() }]);
        Ok(())
    }

    #[test]
    fn a_layout_still_made_from_base_gets_the_missing_place()
    -> Result<(), Box<dyn std::error::Error>> {
        let mut board = existing();
        board.layouts[0].from_base = true;
        let checked = check(
            &save(json!({
                "board": 3, "changes": 41, "tabs": [{"id": 12, "name": "Home"}], "containers": [],
                "items": [{"id": 40, "places": [place(7, json!(12), 4, 2, 5, 1)]}, {"id": 41, "places": [place(7, json!(12), 0, 0, 1, 1)]}]
            }))?,
            &board,
        )
        .map_err(|refused| format!("{refused:?}"))?;
        assert_eq!(
            checked.items[0].places,
            vec![(6, Rect::new(0, 2, 3, 1)), (7, Rect::new(4, 2, 5, 1))]
        );
        Ok(())
    }

    #[test]
    fn containers_in_a_circle_split_parents_and_strangers_are_refused()
    -> Result<(), Box<dyn std::error::Error>> {
        let refused = check(
            &save(json!({
                "board": 3, "changes": 41, "tabs": [{"id": 12, "name": "Home"}],
                "containers": [
                    {"id": "n1", "name": "A", "places": [place(6, json!("n2"), 0, 0, 1, 1), place(7, json!("n2"), 0, 0, 1, 1)]},
                    {"id": "n2", "name": "B", "places": [place(6, json!("n1"), 0, 0, 1, 1), place(7, json!("n1"), 0, 0, 1, 1)]},
                ],
                "items": [
                    {"id": 40, "places": [place(6, json!(12), 0, 0, 1, 1), place(7, json!("n9"), 0, 0, 1, 1)]},
                    {"id": 41, "places": [place(6, json!(77), 0, 0, 1, 1), place(7, json!(77), 0, 0, 1, 1)]},
                ]
            }))?,
            &existing(),
        )
        .err().ok_or("refused")?;
        assert!(
            refused.contains(&SaveRefused::SplitParent { id: "40".into() }),
            "{refused:?}"
        );
        Ok(())
    }

    #[test]
    fn a_container_loop_is_refused() -> Result<(), Box<dyn std::error::Error>> {
        let refused = check(
            &save(json!({
                "board": 3, "changes": 41, "tabs": [{"id": 12, "name": "Home"}],
                "containers": [
                    {"id": "n1", "name": "A", "places": [place(6, json!("n2"), 0, 0, 1, 1), place(7, json!("n2"), 0, 0, 1, 1)]},
                    {"id": "n2", "name": "B", "places": [place(6, json!("n1"), 0, 0, 1, 1), place(7, json!("n1"), 0, 0, 1, 1)]},
                ],
                "items": [
                    {"id": 40, "places": [place(6, json!(12), 0, 0, 1, 1), place(7, json!(12), 0, 0, 1, 1)]},
                    {"id": 41, "places": [place(6, json!(77), 0, 0, 1, 1), place(7, json!(77), 0, 0, 1, 1)]},
                ]
            }))?,
            &existing(),
        )
        .err().ok_or("refused")?;
        assert!(
            refused.contains(&SaveRefused::Loop { id: "n1".into() }),
            "{refused:?}"
        );
        assert!(
            refused.contains(&SaveRefused::UnknownParent { id: "41".into() }),
            "{refused:?}"
        );
        Ok(())
    }
}
