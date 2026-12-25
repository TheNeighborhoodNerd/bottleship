//! Editing a board without JavaScript (step 48, 64b). Each small form on the
//! board's edit page makes one change; this turns the board as stored plus
//! that change into a whole save, so it goes through the very same check and
//! write as edit mode's save ([`super::save::check`], [`super::store::apply`])
//! and the two ways of editing can't disagree.

use super::grid::{self, Rect};
use super::save::{Existing, Ref, SaveBoard, SaveContainer, SaveItem, SavePlace, SaveTab};
use super::shape::{Place, Shape};
use super::widgets;

/// A new container's height in rows.
pub const NEW_CONTAINER_ROWS: u16 = 2;

/// One change from a form.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Edit {
    /// An item moves to `parent` (a tab or container) and takes these places,
    /// by layout id. Layouts left out keep the item's cell there, in the new
    /// parent (the check refuses it if that doesn't fit).
    Place {
        item: i64,
        parent: i64,
        places: Vec<(i64, Rect)>,
    },
    Remove {
        item: i64,
    },
    AddTab {
        name: String,
    },
    /// A container in `parent`, as wide as it allows, at its first free row.
    AddContainer {
        name: String,
        parent: i64,
    },
    /// An item of a kind that is all options, with its defaults, at the
    /// first free cell of the first tab.
    AddItem {
        kind: String,
        title: String,
    },
}

/// Why a form's change wasn't even tried.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EditRefused {
    /// Only kinds whose content is all options can be added here (as in
    /// edit mode); the rest are added on the admin page.
    NotAddable,
    /// The board has no tab to put things in.
    NoTab,
}

/// Why a form's change was refused: before the check, or by it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refused {
    Edit(EditRefused),
    Save(Vec<super::save::SaveRefused>),
}

/// What the change log says about an edit (for admins, in English like the
/// rest of the log).
pub fn summary(edit: &Edit) -> &'static str {
    match edit {
        Edit::Place { .. } => "moved an item on the board",
        Edit::Remove { .. } => "removed an item from the board",
        Edit::AddTab { .. } => "added a tab to the board",
        Edit::AddContainer { .. } => "added a container to the board",
        Edit::AddItem { .. } => "added an item to the board",
    }
}

fn place_to_save(place: &Place) -> SavePlace {
    SavePlace {
        layout: place.layout,
        parent: Ref::Old(place.parent),
        x: place.rect.x,
        y: place.rect.y,
        w: place.rect.w,
        h: place.rect.h,
    }
}

fn rect_to_save(layout: i64, parent: Ref, rect: Rect) -> SavePlace {
    SavePlace {
        layout,
        parent,
        x: rect.x,
        y: rect.y,
        w: rect.w,
        h: rect.h,
    }
}

/// How many columns `section` has in `layout`: a tab has the layout's, a
/// container its own width there.
fn columns_of(shape: &Shape, section: i64, layout: i64) -> Option<u16> {
    if shape.tabs.iter().any(|tab| tab.id == section) {
        return shape
            .layouts
            .iter()
            .find(|known| known.id == layout)
            .map(|known| known.columns);
    }
    shape
        .container(section)?
        .places
        .iter()
        .find(|place| place.layout == layout)
        .map(|place| place.rect.w)
}

/// Everything already in `section` in `layout`.
fn taken(shape: &Shape, section: i64, layout: i64) -> Vec<Rect> {
    shape
        .items
        .values()
        .flatten()
        .chain(shape.containers.iter().flat_map(|c| c.places.iter()))
        .filter(|place| place.layout == layout && place.parent == section)
        .map(|place| place.rect)
        .collect()
}

/// A place in every layout for something `w` by `h` (Base's cells) in
/// `section`: its first free cell, narrowed to fit where needed. Layouts
/// where it can't fit at all are left out (the check then says so).
fn first_free_everywhere(
    shape: &Shape,
    section: i64,
    parent: &Ref,
    w: u16,
    h: u16,
) -> Vec<SavePlace> {
    shape
        .layouts
        .iter()
        .filter_map(|layout| {
            let columns = columns_of(shape, section, layout.id)?;
            // A kind's usual size is for ten columns; a finer layout takes
            // more cells to look the same (board-edit.js does the same).
            let scaled = |n: u16| {
                if layout.columns > 10 {
                    u16::try_from((u32::from(n) * u32::from(layout.columns) + 5) / 10)
                        .unwrap_or(n)
                        .max(1)
                } else {
                    n
                }
            };
            let rect = grid::first_free(
                &taken(shape, section, layout.id),
                columns,
                scaled(w).clamp(1, columns.max(1)),
                scaled(h).clamp(1, grid::MAX_CELLS),
                None,
            )?;
            Some(rect_to_save(layout.id, parent.clone(), rect))
        })
        .collect()
}

/// The board as stored, with `edit` made, as a whole save. `changes` is the
/// counter the form was drawn with, so a form older than another change is
/// refused like a stale save.
pub fn save_for(
    shape: &Shape,
    existing: &Existing,
    changes: i64,
    edit: &Edit,
) -> Result<SaveBoard, EditRefused> {
    let first_tab = shape
        .tabs
        .first()
        .map(|tab| tab.id)
        .ok_or(EditRefused::NoTab)?;
    let mut tabs: Vec<SaveTab> = shape
        .tabs
        .iter()
        .map(|tab| SaveTab {
            id: Ref::Old(tab.id),
            name: tab.name.clone(),
        })
        .collect();
    let mut containers: Vec<SaveContainer> = shape
        .containers
        .iter()
        .map(|container| SaveContainer {
            id: Ref::Old(container.id),
            name: container.name.clone(),
            options: container.options.to_json(),
            places: container.places.iter().map(place_to_save).collect(),
        })
        .collect();

    // Every item the board has, in id order; one with no place (made by an
    // older page) gets the first free cell of the first tab.
    let mut ids: Vec<i64> = existing.items.keys().copied().collect();
    ids.sort_unstable();
    let mut items: Vec<SaveItem> = Vec::with_capacity(ids.len() + 1);
    for id in ids {
        if *edit == (Edit::Remove { item: id }) {
            continue;
        }
        let mut places: Vec<SavePlace> = match shape.items.get(&id) {
            Some(places) if !places.is_empty() => places.iter().map(place_to_save).collect(),
            _ => first_free_everywhere(shape, first_tab, &Ref::Old(first_tab), 1, 1),
        };
        if let Edit::Place {
            item,
            parent,
            places: given,
        } = edit
            && *item == id
        {
            for place in &mut places {
                place.parent = Ref::Old(*parent);
            }
            for (layout, rect) in given {
                let moved = rect_to_save(*layout, Ref::Old(*parent), *rect);
                match places.iter_mut().find(|place| place.layout == *layout) {
                    Some(place) => *place = moved,
                    None => places.push(moved),
                }
            }
        }
        items.push(SaveItem {
            id: Ref::Old(id),
            kind: None,
            title: None,
            options: None,
            copy_of: None,
            app: None,
            address: None,
            places,
        });
    }

    match edit {
        Edit::Place { .. } | Edit::Remove { .. } => {}
        Edit::AddTab { name } => tabs.push(SaveTab {
            id: Ref::New("n1".to_string()),
            name: name.clone(),
        }),
        Edit::AddContainer { name, parent } => {
            let widest = shape
                .layouts
                .iter()
                .filter_map(|layout| columns_of(shape, *parent, layout.id))
                .max()
                .unwrap_or(1);
            containers.push(SaveContainer {
                id: Ref::New("n1".to_string()),
                name: name.clone(),
                options: serde_json::json!({}),
                places: first_free_everywhere(
                    shape,
                    *parent,
                    &Ref::Old(*parent),
                    widest,
                    NEW_CONTAINER_ROWS,
                ),
            });
        }
        Edit::AddItem { kind, title } => {
            let definition = widgets::definition(kind)
                .filter(|definition| definition.addable_on_the_board())
                .ok_or(EditRefused::NotAddable)?;
            items.push(SaveItem {
                id: Ref::New("n1".to_string()),
                kind: Some(kind.clone()),
                title: Some(title.clone()),
                options: Some(serde_json::json!({})),
                copy_of: None,
                app: None,
                address: None,
                places: first_free_everywhere(
                    shape,
                    first_tab,
                    &Ref::Old(first_tab),
                    definition.width,
                    definition.height,
                ),
            });
        }
    }
    Ok(SaveBoard {
        board: existing.board,
        changes,
        tabs,
        containers,
        items,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::boards::save::{ExistingLayout, SaveRefused, check};
    use crate::boards::shape::{Container, ContainerOptions, Layout, Role, Tab};
    use std::collections::{HashMap, HashSet};

    fn place(layout: i64, parent: i64, x: u16, y: u16, w: u16, h: u16) -> Place {
        Place {
            layout,
            parent,
            rect: Rect::new(x, y, w, h),
        }
    }

    /// Mobile (6, 3 columns) and Base (7, 10 columns); tab 12 holds a note
    /// (40) and a container (20, 4 wide in Base) holding a clock (41).
    fn board() -> (Shape, Existing) {
        let shape = Shape {
            layouts: vec![
                Layout {
                    id: 6,
                    name: "Mobile".to_string(),
                    role: Role::Mobile,
                    breakpoint: 0,
                    columns: 3,
                },
                Layout {
                    id: 7,
                    name: "Base".to_string(),
                    role: Role::Base,
                    breakpoint: 768,
                    columns: 10,
                },
            ],
            tabs: vec![Tab {
                id: 12,
                name: "Home".to_string(),
            }],
            containers: vec![Container {
                id: 20,
                name: "Clocks".to_string(),
                options: ContainerOptions {
                    show_label: true,
                    collapsible: false,
                    deck: false,
                    rotate: false,
                    seconds: 10,
                },
                places: vec![place(6, 12, 0, 1, 3, 2), place(7, 12, 2, 0, 4, 2)],
            }],
            items: HashMap::from([
                (40, vec![place(6, 12, 0, 0, 1, 1), place(7, 12, 0, 0, 2, 1)]),
                (41, vec![place(6, 20, 0, 0, 2, 1), place(7, 20, 0, 0, 2, 1)]),
            ]),
            changes: 41,
            look: Default::default(),
        };
        let existing = Existing {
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
            containers: HashSet::from([20]),
            items: HashMap::from([(40, "note".to_string()), (41, "clock".to_string())]),
        };
        (shape, existing)
    }

    fn checked(edit: &Edit) -> Result<crate::boards::save::Checked, String> {
        let (shape, existing) = board();
        let save = save_for(&shape, &existing, 41, edit).map_err(|e| format!("{e:?}"))?;
        check(&save, &existing).map_err(|refused| format!("{refused:?}"))
    }

    #[test]
    fn moving_an_item_keeps_everything_else() -> Result<(), String> {
        let done = checked(&Edit::Place {
            item: 40,
            parent: 20,
            places: vec![(7, Rect::new(2, 0, 2, 1)), (6, Rect::new(2, 0, 1, 1))],
        })?;
        let moved = done
            .items
            .iter()
            .find(|item| item.id == Ref::Old(40))
            .ok_or("moved item")?;
        assert_eq!(
            moved.parent,
            Ref::Old(20),
            "in the container in every layout"
        );
        assert!(moved.places.contains(&(7, Rect::new(2, 0, 2, 1))));
        assert!(moved.places.contains(&(6, Rect::new(2, 0, 1, 1))));
        assert_eq!(done.items.len(), 2);
        assert_eq!(done.containers.len(), 1);
        assert!(done.removed_items.is_empty() && done.removed_sections.is_empty());
        Ok(())
    }

    #[test]
    fn a_move_onto_another_item_is_refused_by_the_same_check() {
        let refused = checked(&Edit::Place {
            item: 40,
            parent: 20,
            places: vec![(7, Rect::new(0, 0, 2, 1))],
        });
        assert!(refused.is_err_and(|words| words.contains("Grid")));
    }

    #[test]
    fn removing_an_item_leaves_it_out() -> Result<(), String> {
        let done = checked(&Edit::Remove { item: 41 })?;
        assert_eq!(done.removed_items, vec![41]);
        assert_eq!(done.items.len(), 1);
        Ok(())
    }

    #[test]
    fn a_new_tab_container_and_clock_find_free_cells() -> Result<(), String> {
        let tab = checked(&Edit::AddTab {
            name: "Media".to_string(),
        })?;
        assert_eq!(tab.tabs.len(), 2);

        let container = checked(&Edit::AddContainer {
            name: "More".to_string(),
            parent: 12,
        })?;
        let added = container.containers.last().ok_or("new container")?;
        assert!(
            added.places.contains(&(7, Rect::new(0, 2, 10, 2))),
            "{:?}",
            added.places
        );
        assert!(
            added.places.contains(&(6, Rect::new(0, 3, 3, 2))),
            "{:?}",
            added.places
        );

        let clock = checked(&Edit::AddItem {
            kind: "clock".to_string(),
            title: "Kitchen".to_string(),
        })?;
        let added = clock.items.last().ok_or("new clock")?;
        assert_eq!(added.parent, Ref::Old(12));
        let (kind, title, options) = added.content.clone().ok_or("content")?;
        assert_eq!((kind.as_str(), title.as_str()), ("clock", "Kitchen"));
        assert!(
            options.contains_key("customTimeFormat"),
            "defaults filled in"
        );
        Ok(())
    }

    #[test]
    fn only_options_only_kinds_can_be_added_and_old_forms_are_stale() {
        let (shape, existing) = board();
        let app = Edit::AddItem {
            kind: "app".to_string(),
            title: String::new(),
        };
        assert!(matches!(
            save_for(&shape, &existing, 41, &app),
            Err(EditRefused::NotAddable)
        ));
        let stale = save_for(&shape, &existing, 40, &Edit::Remove { item: 41 });
        assert!(stale.is_ok_and(|save| {
            check(&save, &existing)
                .is_err_and(|refused| refused == vec![SaveRefused::ChangedElsewhere])
        }));
    }
}
