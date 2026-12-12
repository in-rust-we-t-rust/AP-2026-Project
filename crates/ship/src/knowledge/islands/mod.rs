//! Where the Islands are.
//!
//! [`IslandChart`] reads the map once, at the start of the game, and remembers for every Island
//! the land cells it covers and its anchorage: the water cells next to it, where a Ship must
//! stand to play `Moor` (a Ship may only moor at an adjacent Island). The anchorage cells are the
//! goals to give to the pathfinding when the Ship wants to reach an Island.

// The chart is not used by the rest of the Ship yet. Remove once the decision module uses it.
#![allow(dead_code)]

use std::collections::{BTreeMap, BTreeSet};

use geometry::{Cell, Map, Terrain};
use shared::IslandId;

/// The land cells and the anchorage of every Island on the map.
///
/// Guarantees:
/// - every Island of the map is listed exactly once, whatever the number of cells it covers;
/// - the cells of an Island are exactly the map cells whose terrain is that Island;
/// - the anchorage of an Island is exactly the set of water cells (clear or rock) adjacent to at
///   least one of its cells; cells outside the map are never included;
/// - a water cell next to two Islands belongs to both anchorages;
/// - the chart never changes after [`IslandChart::new`] and depends only on the map.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct IslandChart {
    /// The land cells of each Island.
    cells: BTreeMap<IslandId, BTreeSet<Cell>>,
    /// The water cells next to each Island.
    anchorages: BTreeMap<IslandId, BTreeSet<Cell>>,
}

impl IslandChart {
    /// Reads every Island of `map`, with its cells and its anchorage.
    /// # Panics
    /// Panics if `map.radius()` exceeds `i32::MAX / 2`, as the [`Map`] methods do. Never
    /// happens for a map that honours the [`Map`] contract.
    #[must_use]
    pub fn new(map: &impl Map) -> Self {
        let mut cells: BTreeMap<IslandId, BTreeSet<Cell>> = BTreeMap::new();
        let mut anchorages: BTreeMap<IslandId, BTreeSet<Cell>> = BTreeMap::new();
        for cell in (Cell { q: 0, r: 0 }).disc(map.radius()) {
            // Only Island cells matter: water, rocks and cliffs are skipped.
            if let Some(Terrain::Island(id)) = map.terrain(cell) {
                // this cell belongs to island `id`
                cells.entry(id).or_default().insert(cell);
                // its water neighbours are where a Ship can moor; the entry is created even if
                // there are none, so every Island has an anchorage (possibly empty)
                let anchorage = anchorages.entry(id).or_default();
                for next in cell.neighbours() {
                    // `is_water` is false for land and for cells outside the map.
                    if map.is_water(next) {
                        anchorage.insert(next);
                    }
                }
            }
        }
        Self { cells, anchorages }
    }

    /// Every Island on the map, in ascending order.
    pub fn ids(&self) -> impl Iterator<Item = IslandId> + '_ {
        self.cells.keys().copied()
    }

    /// The land cells of Island `id`, or `None` if the map has no such Island.
    #[must_use]
    pub fn cells_of(&self, id: IslandId) -> Option<&BTreeSet<Cell>> {
        self.cells.get(&id)
    }

    /// The anchorage of Island `id`: the water cells from which a Ship can moor there. `None` if
    /// the map has no such Island; an empty set if the Island has no water next to it.
    #[must_use]
    pub fn anchorage_of(&self, id: IslandId) -> Option<&BTreeSet<Cell>> {
        self.anchorages.get(&id)
    }

    /// Every Island's anchorage, by Island, in ascending Island order. Has exactly one entry per
    /// Island of the map (an empty set for an Island with no water next to it).
    #[must_use]
    pub fn anchorages(&self) -> &BTreeMap<IslandId, BTreeSet<Cell>> {
        &self.anchorages
    }

    /// The Islands a Ship standing in `cell` can moor at, in ascending order. Empty if `cell` is
    /// not next to any Island (or is land itself).
    #[must_use]
    pub fn islands_beside(&self, cell: Cell) -> Vec<IslandId> {
        let mut beside = Vec::new();
        for (&id, anchorage) in &self.anchorages {
            if anchorage.contains(&cell) {
                beside.push(id);
            }
        }
        beside
    }
}

#[cfg(test)]
mod tests;
