//! The cells a Ship may not sail into because another Ship stands there.
//! A move is legal only if its target is not occupied by another Ship. The pathfinding already closes land, cells outside the sea and moves into the wind

// Not used by the rest of the Ship yet. Remove once the decision module uses it.
#![allow(dead_code)]

#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, BTreeSet};

use geometry::Cell;
use shared::ShipId;
use views::ShipView;

/// Every other Ship visible in `view`, with the cell it stands on.
/// Guarantees:
/// - a Ship is included if and only if it is not `me` and has `Some(cell)` in
///   `view.ship_position`, and it is mapped to that cell; allies and moored Ships count;
/// - `me` is never included;
/// - Ships the view does not show (`None`, e.g. out of sight or sunk) are left out;
/// - the result depends only on `view` and `me`.
///
/// Never panics.
pub fn other_ships(view: &ShipView, me: ShipId) -> BTreeMap<ShipId, Cell> {
    let mut ships = BTreeMap::new();
    for (ship, position) in view.ship_position.iter() {
        if ship == me {
            continue;
        }
        if let Some(cell) = position {
            ships.insert(ship, *cell);
        }
    }
    ships
}

/// The cells of every other Ship visible in `view`, the cells `me` may not sail into this round:
/// the cells of [`other_ships`], for the `blocked` argument of `route_to_nearest`.
/// Guarantees:
/// - a cell is included if and only if some Ship other than `me` has `Some(cell)` in
///   `view.ship_position`; allies and moored Ships count, because they occupy their cell too;
/// - the cell of `me` is never included because of `me`;
/// - Ships the view does not show (`None`, e.g. out of sight or sunk) block nothing;
/// - the result depends only on `view` and `me`.
///
/// A Ship that cannot be seen may still occupy a cell, so a move to a cell outside this set can
/// still be refused (it then counts as `Hold`). Never panics.
pub fn occupied_cells(view: &ShipView, me: ShipId) -> BTreeSet<Cell> {
    let mut blocked = BTreeSet::new();
    for cell in other_ships(view, me).into_values() {
        blocked.insert(cell);
    }
    blocked
}
