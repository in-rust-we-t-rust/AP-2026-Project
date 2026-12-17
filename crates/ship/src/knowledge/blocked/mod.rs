//! The cells a Ship may not sail into because another Ship stands there.
//!
//! A move is legal only if its target is not occupied by another Ship (main §5: two Ships may
//! never share a cell). The pathfinding already closes land, cells outside the sea and moves into
//! the wind; [`occupied_cells`] gives it the last missing piece, the `blocked` set of
//! `route_to_nearest`. It is recomputed from the view every round, because Ships move.

// Not used by the rest of the Ship yet. Remove once the decision module uses it.
#![allow(dead_code)]

#[cfg(test)]
mod tests;

use std::collections::BTreeSet;

use geometry::Cell;
use shared::ShipId;
use views::ShipView;

/// The cells of every other Ship visible in `view`, the cells `me` may not sail into this round.
///
/// Guarantees:
/// - a cell is included if and only if some Ship other than `me` has `Some(cell)` in
///   `view.ship_position`; allies and moored Ships count, because they occupy their cell too;
/// - the cell of `me` is never included because of `me`;
/// - Ships the view does not show (`None`, e.g. out of sight or sunk) block nothing;
/// - the result depends only on `view` and `me`.
///
/// A Ship that cannot be seen may still occupy a cell, so a move to a cell outside this set can
/// still be refused (it then counts as `Hold`). Never panics.
pub fn occupied_cells(view: &ShipView, me: ShipId) -> BTreeSet<(ShipId, Cell)> {
    let mut blocked = BTreeSet::new();
    for (ship, position) in view.ship_position.iter() {
        if ship == me {
            continue;
        }
        if let Some(cell) = position {
            blocked.insert((ship, *cell));
        }
    }
    blocked
}
