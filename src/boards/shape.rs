//! A board's shape: its layouts, tabs, containers and where each item sits
//! (step s64, 64a). Read in one go for drawing a board, and turned into the
//! board's stylesheet ([`board_css`]).
//!
//! Decided by Claude 2026-11-21: an item (or container) is in the same tab or
//! container in every layout; only its column, row, width and height change
//! per layout. Homarr lets the section differ per layout, but Bottleship
//! draws one page for every screen size at once (the stylesheet picks the
//! layout), and that needs one tree. The tables keep a section per place, so
//! this can change later; reads use Base's.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::fmt::Write as _;

use rusqlite::{Connection, OptionalExtension, params};
use serde_json::Value;

use super::grid::{self, Rect};

/// What a layout is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    /// Phones: from 0 px, every board has exactly one.
    Mobile,
    /// The one other layouts are made from; every board has exactly one.
    Base,
    /// Any other screen size the admin added.
    Custom,
}

impl Role {
    fn from_key(key: &str) -> Self {
        match key {
            "mobile" => Self::Mobile,
            "base" => Self::Base,
            _ => Self::Custom,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Layout {
    pub id: i64,
    pub name: String,
    pub role: Role,
    /// Used from this screen width (CSS pixels) up to the next layout's.
    pub breakpoint: u16,
    pub columns: u16,
}

/// A container's settings (Homarr's container options; the rest come with
/// step 50).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContainerOptions {
    /// Its name is shown as a heading.
    pub show_label: bool,
    /// It can be closed, and each signed-in person's choice is kept.
    pub collapsible: bool,
    /// A deck (#583): the containers directly inside are its cards, shown
    /// one at a time.
    pub deck: bool,
    /// A deck that changes card by itself.
    pub rotate: bool,
    /// How long a rotating deck shows each card.
    pub seconds: u16,
}

/// A rotating deck's time on each card: the least, the most, the usual.
pub const DECK_SECONDS: (u16, u16, u16) = (3, 3600, 10);

impl ContainerOptions {
    /// From the stored JSON. Anything missing or of the wrong type is the
    /// default, as a hand-edited database must not stop a board drawing.
    pub fn from_json(text: &str) -> Self {
        let value: Value = serde_json::from_str(text).unwrap_or(Value::Null);
        let flag =
            |key: &str, default: bool| value.get(key).and_then(Value::as_bool).unwrap_or(default);
        let deck = flag("deck", false);
        let (least, most, usual) = DECK_SECONDS;
        Self {
            show_label: flag("showLabel", true),
            // A deck is never closed: its cards are how it is used.
            collapsible: flag("collapsible", false) && !deck,
            deck,
            rotate: deck && flag("rotate", false),
            seconds: value
                .get("seconds")
                .and_then(Value::as_u64)
                .and_then(|seconds| u16::try_from(seconds).ok())
                .map_or(usual, |seconds| seconds.clamp(least, most)),
        }
    }

    /// As the editor reads and saves them.
    pub fn to_json(&self) -> Value {
        let mut json =
            serde_json::json!({ "showLabel": self.show_label, "collapsible": self.collapsible });
        if self.deck {
            json["deck"] = true.into();
            json["rotate"] = self.rotate.into();
            json["seconds"] = self.seconds.into();
        }
        json
    }
}

/// A container's or an item's place in one layout.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Place {
    pub layout: i64,
    /// The tab or container it is in.
    pub parent: i64,
    pub rect: Rect,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tab {
    pub id: i64,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Container {
    pub id: i64,
    pub name: String,
    pub options: ContainerOptions,
    pub places: Vec<Place>,
}

/// Everything about a board's arrangement, without its items' contents.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Shape {
    /// Narrowest first. The first is Mobile.
    pub layouts: Vec<Layout>,
    /// In order.
    pub tabs: Vec<Tab>,
    pub containers: Vec<Container>,
    /// Each item's places, by tile id.
    pub items: HashMap<i64, Vec<Place>>,
    /// The board's change counter: edit mode sends it back with a save, so
    /// a save from a page drawn before another change is refused.
    pub changes: i64,
    /// The board's own look (64d).
    pub look: super::look::BoardLook,
}

/// One thing directly inside a tab or container, in Base's reading order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Child {
    Container(i64),
    Item(i64),
}

impl Shape {
    pub fn base(&self) -> Option<&Layout> {
        self.layouts.iter().find(|layout| layout.role == Role::Base)
    }

    /// The place used to decide where something is: Base's, else the first.
    fn main_place(&self, places: &[Place]) -> Option<Place> {
        let base = self.base().map(|layout| layout.id);
        places
            .iter()
            .find(|place| Some(place.layout) == base)
            .or_else(|| places.first())
            .copied()
    }

    /// A deck's cards, in their order.
    pub fn cards(&self, deck: i64) -> Vec<&Container> {
        self.containers
            .iter()
            .filter(|card| {
                self.main_place(&card.places)
                    .is_some_and(|place| place.parent == deck)
            })
            .collect()
    }

    pub fn container(&self, id: i64) -> Option<&Container> {
        self.containers.iter().find(|container| container.id == id)
    }

    /// The tab a tab, container or item is in, following containers up.
    /// `None` for something placed nowhere, or in a loop of containers (which
    /// saving refuses, but a hand-edited database could hold).
    pub fn tab_of(&self, mut section: i64) -> Option<i64> {
        for _ in 0..=self.containers.len() {
            if self.tabs.iter().any(|tab| tab.id == section) {
                return Some(section);
            }
            section = self.main_place(&self.container(section)?.places)?.parent;
        }
        None
    }

    /// The tab an item is shown in. Items with no place (made by an older
    /// page) go in the first tab, after everything placed.
    pub fn tab_of_item(&self, tile: i64) -> Option<i64> {
        match self
            .items
            .get(&tile)
            .and_then(|places| self.main_place(places))
        {
            Some(place) => self.tab_of(place.parent),
            None => self.tabs.first().map(|tab| tab.id),
        }
    }

    /// What is directly inside `section`, in Base's reading order, keeping
    /// only the `visible` items. Unplaced visible items come last in the
    /// first tab. Containers in a loop are left out.
    pub fn children(&self, section: i64, visible: &[i64]) -> Vec<Child> {
        let mut placed: Vec<(Rect, Child)> = Vec::new();
        for container in &self.containers {
            if let Some(place) = self.main_place(&container.places)
                && place.parent == section
                && self.tab_of(container.id).is_some()
            {
                placed.push((place.rect, Child::Container(container.id)));
            }
        }
        let mut unplaced = Vec::new();
        for &tile in visible {
            match self
                .items
                .get(&tile)
                .and_then(|places| self.main_place(places))
            {
                Some(place) if place.parent == section => {
                    placed.push((place.rect, Child::Item(tile)))
                }
                Some(_) => {}
                None => unplaced.push(Child::Item(tile)),
            }
        }
        let rects: Vec<Rect> = placed.iter().map(|(rect, _)| *rect).collect();
        let mut children: Vec<Child> = grid::reading_order(&rects)
            .into_iter()
            .map(|index| placed[index].1)
            .collect();
        if self.tabs.first().map(|tab| tab.id) == Some(section) {
            children.extend(unplaced);
        }
        children
    }
}

/// Reads a board's shape. A board with no layouts (which can't happen after
/// migration 0076, but a page must not fail on it) has an empty shape and
/// is drawn as a plain list.
pub fn read_shape(db: &Connection, dashboard: i64) -> rusqlite::Result<Shape> {
    let layouts = db
        .prepare(
            "SELECT id, name, role, breakpoint, columns FROM board_layouts
             WHERE dashboard_id = ?1 ORDER BY breakpoint",
        )?
        .query_map([dashboard], |row| {
            let role: String = row.get(2)?;
            Ok(Layout {
                id: row.get(0)?,
                name: row.get(1)?,
                role: Role::from_key(&role),
                breakpoint: row.get(3)?,
                columns: row.get(4)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;

    let mut tabs = Vec::new();
    let mut containers = Vec::new();
    let mut statement = db.prepare(
        "SELECT id, kind, name, options FROM board_sections WHERE dashboard_id = ?1
         ORDER BY position, id",
    )?;
    let mut rows = statement.query([dashboard])?;
    while let Some(row) = rows.next()? {
        let id: i64 = row.get(0)?;
        let kind: String = row.get(1)?;
        let name: String = row.get(2)?;
        if kind == "tab" {
            tabs.push(Tab { id, name });
        } else {
            let options: String = row.get(3)?;
            containers.push(Container {
                id,
                name,
                options: ContainerOptions::from_json(&options),
                places: Vec::new(),
            });
        }
    }
    tabs.truncate(super::MAX_TABS);

    let mut statement = db.prepare(
        "SELECT p.section_id, p.layout_id, p.parent_id, p.x, p.y, p.w, p.h
         FROM board_section_places p JOIN board_sections s ON s.id = p.section_id
         WHERE s.dashboard_id = ?1",
    )?;
    let mut rows = statement.query([dashboard])?;
    while let Some(row) = rows.next()? {
        let section: i64 = row.get(0)?;
        let place = Place {
            layout: row.get(1)?,
            parent: row.get(2)?,
            rect: Rect::new(row.get(3)?, row.get(4)?, row.get(5)?, row.get(6)?),
        };
        if let Some(container) = containers
            .iter_mut()
            .find(|container| container.id == section)
        {
            container.places.push(place);
        }
    }

    let mut items: HashMap<i64, Vec<Place>> = HashMap::new();
    let mut statement = db.prepare(
        "SELECT p.tile_id, p.layout_id, p.section_id, p.x, p.y, p.w, p.h
         FROM board_item_places p JOIN tiles t ON t.id = p.tile_id
         WHERE t.dashboard_id = ?1",
    )?;
    let mut rows = statement.query([dashboard])?;
    while let Some(row) = rows.next()? {
        items.entry(row.get(0)?).or_default().push(Place {
            layout: row.get(1)?,
            parent: row.get(2)?,
            rect: Rect::new(row.get(3)?, row.get(4)?, row.get(5)?, row.get(6)?),
        });
    }

    let changes = db
        .query_row(
            "SELECT changes FROM dashboards WHERE id = ?1",
            [dashboard],
            |row| row.get(0),
        )
        .optional()?
        .unwrap_or(0);
    let look = super::look::read(db, dashboard)?.unwrap_or_default();
    Ok(Shape {
        look,
        changes,
        layouts,
        tabs,
        containers,
        items,
    })
}

/// Gives a new item a place in every layout of its board: the first free
/// cell of the first tab, as wide as fits. Used for tiles made by the older
/// admin pages until edit mode (64b) places them itself.
pub fn place_new_item(
    db: &Connection,
    dashboard: i64,
    tile: i64,
    w: u16,
    h: u16,
) -> rusqlite::Result<()> {
    place_new_item_after(db, dashboard, tile, (w, h), (w, h), None)
}

/// The same, but never above or beside `after`'s row: in each layout the
/// item goes at or below the bottom of that item, so a group's tiles stay
/// under their heading even where an earlier group left cells free (#527).
pub fn place_new_item_after(
    db: &Connection,
    dashboard: i64,
    tile: i64,
    size: (u16, u16),
    on_phone: (u16, u16),
    after: Option<i64>,
) -> rusqlite::Result<()> {
    let shape = read_shape(db, dashboard)?;
    let Some(tab) = shape.tabs.first().map(|tab| tab.id) else {
        return Ok(());
    };
    for layout in &shape.layouts {
        let taken: Vec<Rect> = shape
            .items
            .values()
            .flatten()
            .chain(
                shape
                    .containers
                    .iter()
                    .flat_map(|container| container.places.iter()),
            )
            .filter(|place| place.layout == layout.id && place.parent == tab)
            .map(|place| place.rect)
            .collect();
        let (w, h) = if layout.columns <= super::MOBILE_COLUMNS {
            on_phone
        } else {
            size
        };
        let w = w.clamp(1, layout.columns);
        let h = h.clamp(1, grid::MAX_CELLS);
        let mut taken = taken;
        if let Some(after) = after
            && let Some(above) = shape
                .items
                .get(&after)
                .into_iter()
                .flatten()
                .find(|place| place.layout == layout.id && place.parent == tab)
        {
            // Everything above the heading's bottom edge counts as taken.
            let bottom = u16::try_from(above.rect.bottom()).unwrap_or(grid::MAX_ROW);
            if bottom > 0 {
                taken.push(Rect::new(0, 0, layout.columns, bottom));
            }
        }
        let Some(rect) = grid::first_free(&taken, layout.columns, w, h, None) else {
            continue;
        };
        db.execute(
            "INSERT OR REPLACE INTO board_item_places (tile_id, layout_id, section_id, x, y, w, h)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![tile, layout.id, tab, rect.x, rect.y, rect.w, rect.h],
        )?;
    }
    Ok(())
}

/// The id a page gives the grid of a tab or container.
pub fn grid_id(section: i64) -> String {
    format!("g{section}")
}

/// The id a page gives an item.
pub fn item_id(tile: i64) -> String {
    format!("i{tile}")
}

/// The id a page gives a container.
pub fn container_id(section: i64) -> String {
    format!("c{section}")
}

/// The board's stylesheet: for each layout (narrowest first, each wider one
/// in a `min-width` media query, so the browser picks), how many columns each
/// grid has and where each container and visible item sits. Nothing about an
/// item the viewer may not see is in it. Every value is a number, so nothing
/// stored can change what the stylesheet does.
pub fn board_css(shape: &Shape, visible: &HashSet<i64>, headings: &HashSet<i64>) -> String {
    let mut css = String::new();
    for (index, layout) in shape.layouts.iter().enumerate() {
        let mut rules = String::new();
        for tab in &shape.tabs {
            let _ = writeln!(rules, "#{}{{--cols:{}}}", grid_id(tab.id), layout.columns);
        }
        for container in &shape.containers {
            if let Some(place) = container
                .places
                .iter()
                .find(|place| place.layout == layout.id)
            {
                let _ = writeln!(
                    rules,
                    "#{}{{{}}}",
                    container_id(container.id),
                    area(place.rect)
                );
                let _ = writeln!(
                    rules,
                    "#{}{{--cols:{}}}",
                    grid_id(container.id),
                    place.rect.w
                );
            }
        }
        let mut tiles: Vec<(&i64, &Vec<Place>)> = shape
            .items
            .iter()
            .filter(|(tile, _)| visible.contains(tile))
            .collect();
        tiles.sort_by_key(|(tile, _)| **tile);
        for (tile, places) in tiles {
            if let Some(place) = places.iter().find(|place| place.layout == layout.id) {
                let _ = writeln!(rules, "#{}{{{}}}", item_id(*tile), area(place.rect));
            }
        }
        if layout.breakpoint == 0 {
            css.push_str(&rules);
        } else {
            let _ = write!(
                css,
                "@media (min-width:{}px){{\n{rules}}}\n",
                layout.breakpoint
            );
        }
        if layout.columns <= super::MOBILE_COLUMNS {
            let rows: String = shape
                .tabs
                .iter()
                .filter_map(|tab| heading_rows(shape, layout.id, tab.id, visible, headings))
                .collect();
            let next = shape.layouts.get(index + 1).map(|wider| wider.breakpoint);
            match next {
                _ if rows.is_empty() => {}
                // This layout's only: a wider one has rows of its own.
                Some(wider) => {
                    let _ = write!(
                        css,
                        "@media not all and (min-width:{wider}px){{\n{rows}}}\n"
                    );
                }
                None => css.push_str(&rows),
            }
        }
    }
    // The board's own look last, its custom CSS at the very end.
    css.push_str(&super::look::css(&shape.look));
    css
}

/// On a phone a cell is wide, so a heading one cell tall had a band of
/// nothing above it. A row that holds only headings is as tall as a heading
/// (`--heading-row`); the others stay square. Not while editing, where
/// things are dragged from square to square. `None` without such a row.
fn heading_rows(
    shape: &Shape,
    layout: i64,
    tab: i64,
    visible: &HashSet<i64>,
    headings: &HashSet<i64>,
) -> Option<String> {
    let here = |place: &&Place| place.layout == layout && place.parent == tab;
    let mut low: BTreeSet<u32> = BTreeSet::new();
    let mut square: Vec<Rect> = shape
        .containers
        .iter()
        .flat_map(|container| container.places.iter().filter(here))
        .map(|place| place.rect)
        .collect();
    for (tile, places) in shape
        .items
        .iter()
        .filter(|(tile, _)| visible.contains(tile))
    {
        for place in places.iter().filter(here) {
            if headings.contains(tile) && place.rect.h == 1 {
                low.insert(u32::from(place.rect.y));
            } else {
                square.push(place.rect);
            }
        }
    }
    low.retain(|row| {
        !square.iter().any(|rect| {
            let top = u32::from(rect.y);
            (top..top + u32::from(rect.h)).contains(row)
        })
    });
    let mut rows = String::new();
    let mut next = 0;
    for row in &low {
        if *row > next {
            let _ = write!(rows, "repeat({},var(--row)) ", row - next);
        }
        rows.push_str("var(--heading-row) ");
        next = row + 1;
    }
    (!low.is_empty()).then(|| {
        format!(
            ".board:not([data-editing]) #{}{{grid-template-rows:{}}}\n",
            grid_id(tab),
            rows.trim_end()
        )
    })
}

fn area(rect: Rect) -> String {
    format!(
        "grid-area:{}/{}/span {}/span {}",
        u32::from(rect.y) + 1,
        u32::from(rect.x) + 1,
        rect.h,
        rect.w
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn layout(id: i64, role: Role, breakpoint: u16, columns: u16) -> Layout {
        Layout {
            id,
            name: String::new(),
            role,
            breakpoint,
            columns,
        }
    }

    fn sample() -> Shape {
        let mut items = HashMap::new();
        items.insert(
            7,
            vec![
                Place {
                    layout: 1,
                    parent: 100,
                    rect: Rect::new(0, 0, 3, 1),
                },
                Place {
                    layout: 2,
                    parent: 100,
                    rect: Rect::new(2, 0, 2, 1),
                },
            ],
        );
        items.insert(
            8,
            vec![Place {
                layout: 2,
                parent: 200,
                rect: Rect::new(0, 0, 1, 1),
            }],
        );
        items.insert(
            9,
            vec![Place {
                layout: 2,
                parent: 100,
                rect: Rect::new(0, 0, 1, 1),
            }],
        );
        Shape {
            look: crate::boards::look::BoardLook::default(),
            changes: 0,
            layouts: vec![
                layout(1, Role::Mobile, 0, 3),
                layout(2, Role::Base, 768, 10),
            ],
            tabs: vec![
                Tab {
                    id: 100,
                    name: "Home".into(),
                },
                Tab {
                    id: 101,
                    name: "Media".into(),
                },
            ],
            containers: vec![Container {
                id: 200,
                name: "Downloads".into(),
                options: ContainerOptions::from_json("{}"),
                places: vec![Place {
                    layout: 2,
                    parent: 101,
                    rect: Rect::new(0, 0, 4, 3),
                }],
            }],
            items,
        }
    }

    #[test]
    fn the_stylesheet_has_a_media_query_per_wider_layout_and_only_visible_items()
    -> Result<(), Box<dyn std::error::Error>> {
        let shape = sample();
        let css = board_css(&shape, &HashSet::from([7, 8]), &HashSet::new());
        assert!(
            css.starts_with("#g100{--cols:3}\n#g101{--cols:3}\n#i7{grid-area:1/1/span 1/span 3}\n"),
            "{css}"
        );
        assert!(css.contains("@media (min-width:768px){\n"));
        assert!(css.contains("#c200{grid-area:1/1/span 3/span 4}\n#g200{--cols:4}\n"));
        assert!(css.contains("#i7{grid-area:1/3/span 1/span 2}"));
        assert!(css.contains("#i8{"));
        assert!(!css.contains("#i9"), "a hidden item leaves no trace: {css}");
        assert!(
            !css.contains("--heading-row"),
            "no heading, no low row: {css}"
        );
        Ok(())
    }

    #[test]
    fn a_phone_row_with_only_a_heading_is_low() {
        let mut shape = sample();
        let phone = shape.layouts[0].id;
        let at = |y: u16, h: u16| {
            vec![Place {
                layout: phone,
                parent: 100,
                rect: Rect::new(0, y, 3, h),
            }]
        };
        shape.containers.clear();
        shape.items = HashMap::from([(1, at(0, 1)), (2, at(1, 2)), (3, at(3, 1)), (4, at(4, 1))]);
        let all = HashSet::from([1, 2, 3, 4]);
        let css = board_css(&shape, &all, &HashSet::from([1, 3]));
        let low = ".board:not([data-editing]) #g100{grid-template-rows:var(--heading-row) \
                   repeat(2,var(--row)) var(--heading-row)}\n}\n";
        assert!(
            css.contains(&["@media not all and (min-width:768px){\n", low].concat()),
            "{css}"
        );
        // Beside something else it stays a square, and a hidden one says nothing.
        shape.items.insert(5, at(3, 1));
        let css = board_css(&shape, &HashSet::from([2, 3, 4, 5]), &HashSet::from([1, 3]));
        assert!(!css.contains("--heading-row"), "{css}");
    }

    #[test]
    fn children_follow_base_reading_order_and_containers_find_their_tab()
    -> Result<(), Box<dyn std::error::Error>> {
        let shape = sample();
        assert_eq!(
            shape.children(100, &[7, 9]),
            vec![Child::Item(9), Child::Item(7)]
        );
        assert_eq!(shape.children(101, &[7, 8, 9]), vec![Child::Container(200)]);
        assert_eq!(shape.children(200, &[7, 8, 9]), vec![Child::Item(8)]);
        assert_eq!(shape.tab_of_item(8), Some(101));
        // An item with no place shows last in the first tab.
        assert_eq!(
            shape.children(100, &[7, 42]),
            vec![Child::Item(7), Child::Item(42)]
        );
        assert_eq!(shape.tab_of_item(42), Some(100));
        Ok(())
    }

    #[test]
    fn a_loop_of_containers_is_not_drawn() -> Result<(), Box<dyn std::error::Error>> {
        let mut shape = sample();
        shape.containers.push(Container {
            id: 201,
            name: String::new(),
            options: ContainerOptions::from_json("{}"),
            places: vec![Place {
                layout: 2,
                parent: 202,
                rect: Rect::new(0, 0, 1, 1),
            }],
        });
        shape.containers.push(Container {
            id: 202,
            name: String::new(),
            options: ContainerOptions::from_json("{}"),
            places: vec![Place {
                layout: 2,
                parent: 201,
                rect: Rect::new(0, 0, 1, 1),
            }],
        });
        assert_eq!(shape.tab_of(201), None);
        assert_eq!(shape.children(201, &[]), vec![]);
        Ok(())
    }

    #[test]
    fn container_options_default_when_odd() -> Result<(), Box<dyn std::error::Error>> {
        assert_eq!(
            ContainerOptions::from_json("not json"),
            ContainerOptions {
                show_label: true,
                collapsible: false,
                deck: false,
                rotate: false,
                seconds: 10,
            }
        );
        assert!(ContainerOptions::from_json(r#"{"collapsible":true}"#).collapsible);
        assert!(ContainerOptions::from_json(r#"{"showLabel":"yes"}"#).show_label);
        Ok(())
    }
}
