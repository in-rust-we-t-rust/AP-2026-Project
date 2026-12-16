//! Tests for the cells blocked by other Ships.
//!
//! Each view is built by hand from a list of Ship positions, so every expected set is explicit.
use std::collections::{BTreeMap, BTreeSet};

use views::{KeyedSource, ShipStatus};

use super::*;

const ME: ShipId = ShipId(0);

/// The positions of the Ships, in ascending id order as the `KeyedSource` contract requires.
#[derive(Debug)]
struct Positions(BTreeMap<ShipId, Option<Cell>>);

impl KeyedSource for Positions {
    type Key = ShipId;
    type Value = Option<Cell>;

    fn iter(&self) -> Box<dyn Iterator<Item = (ShipId, &Option<Cell>)> + '_> {
        Box::new(self.0.iter().map(|(ship, cell)| (*ship, cell)))
    }

    fn get(&self, key: ShipId) -> &Option<Cell> {
        const NOT_SEEN: &Option<Cell> = &None;
        self.0.get(&key).unwrap_or(NOT_SEEN)
    }
}

fn cell(q: i32, r: i32) -> Cell {
    Cell { q, r }
}

/// A view in which `ME` is afloat at (0,0) and each Ship of `others` is at the given position.
fn view(others: &[(u8, Option<Cell>)]) -> ShipView {
    let mut positions = BTreeMap::new();
    positions.insert(ME, Some(cell(0, 0)));
    for &(id, position) in others {
        positions.insert(ShipId(id), position);
    }
    ShipView {
        ship_position: Box::new(Positions(positions)),
        ship_status: ShipStatus::Afloat {
            position: cell(0, 0),
            hull: 10,
            moored: false,
            ally: None,
            owned_clues: BTreeSet::new(),
        },
    }
}

#[test]
fn alone_nothing_is_blocked() {
    assert_eq!(occupied_cells(&view(&[]), ME), BTreeSet::new());
}

#[test]
fn every_visible_ship_blocks_its_cell() {
    let view = view(&[(1, Some(cell(1, 0))), (2, Some(cell(-2, 3)))]);
    assert_eq!(occupied_cells(&view, ME), BTreeSet::from([cell(1, 0), cell(-2, 3)]));
}

#[test]
fn own_cell_is_never_blocked() {
    let view = view(&[(1, Some(cell(1, 0)))]);
    assert!(!occupied_cells(&view, ME).contains(&cell(0, 0)));
}

#[test]
fn ships_out_of_sight_block_nothing() {
    let view = view(&[(1, None), (2, Some(cell(0, 1))), (3, None)]);
    assert_eq!(occupied_cells(&view, ME), BTreeSet::from([cell(0, 1)]));
}

#[test]
fn the_result_depends_on_who_is_asking() {
    // Seen from Ship 1, the cell of `ME` is blocked and its own is not.
    let view = view(&[(1, Some(cell(1, 0)))]);
    assert_eq!(occupied_cells(&view, ShipId(1)), BTreeSet::from([cell(0, 0)]));
}
