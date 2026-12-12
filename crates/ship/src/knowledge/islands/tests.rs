//! Tests for the island chart.
//!
//! The maps are small and built by hand, so every expected set can be checked on the hex grid.
use geometry::DefaultMap;

use super::*;

const ORIGIN: Cell = Cell { q: 0, r: 0 };

fn map(radius: u32, terrain: impl Fn(Cell) -> Terrain) -> DefaultMap {
    DefaultMap::try_new(radius, ORIGIN.disc(radius).map(|c| (c, terrain(c)))).expect("valid map")
}

fn cells(list: &[(i32, i32)]) -> BTreeSet<Cell> {
    list.iter().map(|&(q, r)| Cell { q, r }).collect()
}

/// Radius 4. Island 1 covers (0,0) and (1,0); Island 2 covers (-2,0). Next to Island 1 there is a
/// rock at (0,-1) and a cliff at (1,-1). The water cell (-1,0) touches both Islands.
fn two_islands() -> DefaultMap {
    map(4, |c| match (c.q, c.r) {
        (0 | 1, 0) => Terrain::Island(IslandId(1)),
        (-2, 0) => Terrain::Island(IslandId(2)),
        (0, -1) => Terrain::Rock,
        (1, -1) => Terrain::Cliff,
        _ => Terrain::Clear,
    })
}

#[test]
fn every_island_is_listed_once_with_all_its_cells() {
    let chart = IslandChart::new(&two_islands());
    assert_eq!(chart.ids().collect::<Vec<_>>(), [IslandId(1), IslandId(2)]);
    assert_eq!(chart.cells_of(IslandId(1)), Some(&cells(&[(0, 0), (1, 0)])));
    assert_eq!(chart.cells_of(IslandId(2)), Some(&cells(&[(-2, 0)])));
}

#[test]
fn the_anchorage_is_the_water_next_to_the_island() {
    let chart = IslandChart::new(&two_islands());
    // Neighbours of (0,0) and (1,0), minus the Island itself and the cliff; the rock stays.
    let expected = cells(&[(0, -1), (-1, 0), (-1, 1), (0, 1), (2, 0), (2, -1), (1, 1)]);
    assert_eq!(chart.anchorage_of(IslandId(1)), Some(&expected));
    let expected = cells(&[(-1, 0), (-1, -1), (-2, -1), (-3, 0), (-3, 1), (-2, 1)]);
    assert_eq!(chart.anchorage_of(IslandId(2)), Some(&expected));
}

#[test]
fn anchorages_has_one_entry_per_island_matching_anchorage_of() {
    let chart = IslandChart::new(&two_islands());
    let all = chart.anchorages();
    assert_eq!(all.keys().copied().collect::<Vec<_>>(), chart.ids().collect::<Vec<_>>());
    for (&id, anchorage) in all {
        assert_eq!(chart.anchorage_of(id), Some(anchorage), "island {id:?}");
    }
}

#[test]
fn the_anchorage_stops_at_the_edge_of_the_map() {
    // An Island on the east corner of a radius-2 map: only three of its neighbours are inside.
    let chart = IslandChart::new(&map(2, |c| {
        if c == (Cell { q: 2, r: 0 }) {
            Terrain::Island(IslandId(0))
        } else {
            Terrain::Clear
        }
    }));
    assert_eq!(
        chart.anchorage_of(IslandId(0)),
        Some(&cells(&[(2, -1), (1, 0), (1, 1)]))
    );
}

#[test]
fn an_island_surrounded_by_land_has_an_empty_anchorage() {
    let chart = IslandChart::new(&map(2, |c| {
        if c == ORIGIN {
            Terrain::Island(IslandId(4))
        } else {
            Terrain::Cliff
        }
    }));
    assert_eq!(chart.anchorage_of(IslandId(4)), Some(&BTreeSet::new()));
}

#[test]
fn islands_beside_a_cell() {
    let chart = IslandChart::new(&two_islands());
    let beside = |q, r| chart.islands_beside(Cell { q, r });
    assert_eq!(beside(-1, 0), [IslandId(1), IslandId(2)], "touches both");
    assert_eq!(beside(0, -1), [IslandId(1)], "a rock in the anchorage");
    assert_eq!(beside(-3, 0), [IslandId(2)]);
    assert!(beside(0, 0).is_empty(), "the Island itself");
    assert!(beside(3, -3).is_empty(), "open sea");
    assert!(beside(50, 50).is_empty(), "outside the map");
}

#[test]
fn unknown_islands_and_empty_maps_are_safe() {
    let chart = IslandChart::new(&two_islands());
    assert_eq!(chart.cells_of(IslandId(9)), None);
    assert_eq!(chart.anchorage_of(IslandId(9)), None);

    for radius in [0, 3] {
        let chart = IslandChart::new(&map(radius, |_| Terrain::Clear));
        assert_eq!(chart.ids().count(), 0, "radius {radius}");
        assert_eq!(chart, IslandChart::default());
    }
}
