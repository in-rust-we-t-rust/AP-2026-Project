//! Edge-case tests for the pathfinding module.
//!
//! The wind is the real `wind::wind_at`, so no test assumes which way it blows
//! in a given round: each one reads the wind from the table and states what
//! must hold whatever it is.
use geometry::DefaultMap;
use shared::IslandId;

use super::*;

const ORIGIN: Cell = Cell { q: 0, r: 0 };
/// A horizon far beyond anything a test needs, so the wind never cuts a route.
const FAR: Round = 400;

fn wind() -> WindTable {
    WindTable::new(7, 200)
}

fn map(radius: u32, terrain: impl Fn(Cell) -> Terrain) -> DefaultMap {
    DefaultMap::try_new(radius, ORIGIN.disc(radius).map(|c| (c, terrain(c)))).expect("valid map")
}

fn open_sea(radius: u32) -> DefaultMap {
    map(radius, |_| Terrain::Clear)
}

/// Cliffs everywhere except a corridor going East from the origin:
/// `(0,0)` clear, `(1,0)` a rock, `(2,0)` clear.
fn rock_corridor() -> DefaultMap {
    map(3, |c| match (c.q, c.r) {
        (0 | 2, 0) => Terrain::Clear,
        (1, 0) => Terrain::Rock,
        _ => Terrain::Cliff,
    })
}

fn none() -> BTreeSet<Cell> {
    BTreeSet::new()
}

/// The course that is shut by `wind`.
fn shut_by(wind: Direction) -> Direction {
    DIRECTIONS[(wind as usize + 3) % 6]
}

/// Replays `route` move by move and checks every rule the Admiralty enforces.
fn assert_valid_route(
    route: &Route,
    map: &impl Map,
    wind: &WindTable,
    rock_damage: u32,
    start: State,
) {
    let (mut cell, mut hull, mut earliest) = (start.cell(), start.hull(), start.round());
    for planned in &route.moves {
        assert!(planned.depart >= earliest, "departs before it can act");
        earliest = planned.depart + 1;
        let direction = DIRECTIONS
            .into_iter()
            .find(|&d| cell.neighbour(d) == planned.to)
            .expect("each move goes to a neighbour");
        assert_ne!(
            direction.relative_angle(wind.at(planned.depart)),
            3,
            "shut course"
        );
        match entry(map, &none(), planned.to) {
            Entry::Closed => panic!("enters a closed cell"),
            Entry::Clear => {}
            Entry::Rock => {
                assert!(hull > rock_damage, "sinks on a rock");
                hull -= rock_damage;
            }
        }
        cell = planned.to;
    }
    assert_eq!(
        (cell, hull, earliest),
        (route.goal, route.hull_left, route.arrival)
    );
}

// ---------------------------------------------------------------- entry

#[test]
fn entry_treats_every_terrain_and_blocked_cells() {
    let map = map(2, |c| match (c.q, c.r) {
        (1, 0) => Terrain::Rock,
        (0, 1) => Terrain::Island(IslandId(0)),
        (-1, 0) => Terrain::Cliff,
        _ => Terrain::Clear,
    });
    assert_eq!(entry(&map, &none(), ORIGIN), Entry::Clear);
    assert_eq!(entry(&map, &none(), Cell { q: 1, r: 0 }), Entry::Rock);
    assert_eq!(entry(&map, &none(), Cell { q: 0, r: 1 }), Entry::Closed);
    assert_eq!(entry(&map, &none(), Cell { q: -1, r: 0 }), Entry::Closed);
    assert_eq!(entry(&map, &none(), Cell { q: 9, r: 9 }), Entry::Closed);
    // `blocked` wins over clear water and over a rock.
    let blocked = BTreeSet::from([ORIGIN, Cell { q: 1, r: 0 }]);
    assert_eq!(entry(&map, &blocked, ORIGIN), Entry::Closed);
    assert_eq!(entry(&map, &blocked, Cell { q: 1, r: 0 }), Entry::Closed);
}

// ------------------------------------------------------ first_open_round

#[test]
fn a_shut_course_waits_for_exactly_the_rounds_it_is_shut() {
    let wind = wind();
    for from in 0..40 {
        let shut = shut_by(wind.at(from));
        let got = first_open_round(shut, from, from + FAR, &wind).expect("it reopens");
        assert!(got > from);
        assert_ne!(shut.relative_angle(wind.at(got)), 3);
        for round in from..got {
            assert_eq!(shut.relative_angle(wind.at(round)), 3, "round {round}");
        }
    }
}

#[test]
fn horizon_is_exclusive_for_the_departure() {
    let wind = wind();
    let open = wind.at(5);
    // A move leaving in round 5 arrives in round 6, so it needs horizon >= 6.
    assert_eq!(first_open_round(open, 5, 0, &wind), None);
    assert_eq!(first_open_round(open, 5, 5, &wind), None);
    assert_eq!(first_open_round(open, 5, 6, &wind), Some(5));
    assert_eq!(first_open_round(open, 9, 6, &wind), None); // starts after the horizon
}

#[test]
fn a_long_shut_run_is_still_found() {
    let wind = WindTable::new(989, 200);
    for round in 22..31 {
        assert_eq!(
            Direction::East.relative_angle(wind.at(round)),
            3,
            "round {round}"
        );
    }
    assert_eq!(
        first_open_round(Direction::East, 22, 22 + FAR, &wind),
        Some(31)
    );
}

// ------------------------------------------------------------- heuristic

#[test]
fn heuristic_is_the_distance_to_the_nearest_goal() {
    assert_eq!(heuristic(ORIGIN, &[]), None);
    assert_eq!(heuristic(ORIGIN, &[ORIGIN]), Some(0));
    let goals = [
        Cell { q: 5, r: 0 },
        Cell { q: 2, r: 0 },
        Cell { q: -4, r: 0 },
    ];
    assert_eq!(heuristic(ORIGIN, &goals), Some(2));
}

// ------------------------------------------------------------ successors

#[test]
fn successors_of_an_open_sea_cover_the_six_courses_in_order() {
    let wind = wind();
    let from = State::new(ORIGIN, 3, 3);
    let got = successors(&open_sea(2), &wind, &none(), 2, from, 3 + FAR);
    assert_eq!(got.len(), 6);
    for ((direction, state), expected) in got.iter().zip(DIRECTIONS) {
        assert_eq!(*direction, expected);
        assert_eq!(state.cell(), ORIGIN.neighbour(expected));
        let depart = first_open_round(expected, 3, 3 + FAR, &wind).unwrap();
        assert_eq!((state.round(), state.hull()), (depart + 1, 3));
    }
}

#[test]
fn successors_charge_a_rock_only_when_the_hull_survives() {
    let map = map(2, |c| {
        if (c.q, c.r) == (1, 0) {
            Terrain::Rock
        } else {
            Terrain::Clear
        }
    });
    let hull_after = |hull: u32, damage: u32| {
        successors(
            &map,
            &wind(),
            &none(),
            damage,
            State::new(ORIGIN, 0, hull),
            FAR,
        )
            .into_iter()
            .find(|(_, s)| s.cell() == Cell { q: 1, r: 0 })
            .map(|(_, s)| s.hull())
    };
    assert_eq!(hull_after(3, 2), Some(1)); // the default hull and damage
    assert_eq!(hull_after(2, 2), None); // the hull would reach 0
    assert_eq!(hull_after(1, 0), Some(1)); // free rocks
}

// ------------------------------------------------------ route_to_nearest

#[test]
fn standing_on_a_goal_gives_an_empty_route_even_past_the_horizon() {
    let start = State::new(ORIGIN, 10, 3);
    let route = route_to_nearest(&open_sea(3), &wind(), &none(), 2, start, &[ORIGIN], 0).unwrap();
    assert_eq!(
        (route.goal, route.arrival, route.hull_left),
        (ORIGIN, 10, 3)
    );
    assert!(route.moves.is_empty());
}

#[test]
fn a_horizon_below_the_distance_is_none_whatever_the_wind() {
    let map = open_sea(4);
    let goal = [Cell { q: 3, r: 0 }];
    let start = State::new(ORIGIN, 5, 3);
    // Three cells away: at least 3 rounds, so arrival >= 8.
    assert_eq!(
        route_to_nearest(&map, &wind(), &none(), 2, start, &goal, 7),
        None
    );
    assert!(route_to_nearest(&map, &wind(), &none(), 2, start, &goal, 5 + FAR).is_some());
}

#[test]
fn unreachable_goals_give_none() {
    let wind = wind();
    let start = State::new(ORIGIN, 0, 3);
    let goal = Cell { q: 2, r: 0 };
    let sea = open_sea(3);
    let go = |map: &DefaultMap, blocked: &BTreeSet<Cell>, goal: Cell| {
        route_to_nearest(map, &wind, blocked, 2, start, &[goal], FAR)
    };
    assert_eq!(go(&sea, &none(), Cell { q: 50, r: 0 }), None); // outside the map
    let ring = goal.neighbours();
    let walled = map(3, |c| {
        if ring.contains(&c) {
            Terrain::Cliff
        } else {
            Terrain::Clear
        }
    });
    assert_eq!(go(&walled, &none(), goal), None); // ringed by cliffs
    let ships: BTreeSet<Cell> = ring.into_iter().collect();
    assert_eq!(go(&sea, &ships, goal), None); // ringed by blocked cells
    let island = map(3, |c| {
        if c == goal {
            Terrain::Island(IslandId(1))
        } else {
            Terrain::Clear
        }
    });
    assert_eq!(go(&island, &none(), goal), None); // the Island itself is land
}

#[test]
fn a_single_rock_needs_more_hull_than_the_damage() {
    let map = rock_corridor();
    let wind = wind();
    let goal = [Cell { q: 2, r: 0 }];
    let run = |hull: u32, damage: u32| {
        route_to_nearest(
            &map,
            &wind,
            &none(),
            damage,
            State::new(ORIGIN, 0, hull),
            &goal,
            FAR,
        )
    };
    let route = run(3, 2).expect("hull 3 survives one rock");
    assert_eq!(route.hull_left, 1);
    assert_valid_route(&route, &map, &wind, 2, State::new(ORIGIN, 0, 3));
    assert_eq!(run(2, 2), None); // would reach 0
    assert_eq!(run(1, 0).expect("free rocks").hull_left, 1);
}

#[test]
fn routes_are_valid_for_many_seeds_and_late_start_rounds() {
    let map = map(5, |c| match (c.q, c.r) {
        (1, 0 | 1) | (0, -1) => Terrain::Rock,
        (2, -1) => Terrain::Cliff,
        _ => Terrain::Clear,
    });
    let goals = [Cell { q: 4, r: -2 }];
    for seed in 0..30 {
        // A small cap and start rounds beyond it exercise the fallback path.
        let wind = WindTable::new(seed, 10);
        for round in [0, 11, 1_000] {
            let start = State::new(Cell { q: -4, r: 2 }, round, 3);
            let route = route_to_nearest(&map, &wind, &none(), 2, start, &goals, round + FAR)
                .unwrap_or_else(|| panic!("seed {seed} round {round}"));
            assert_valid_route(&route, &map, &wind, 2, start);
        }
    }
}

#[test]
fn the_nearest_of_several_goals_matches_the_best_single_goal() {
    let map = open_sea(5);
    let wind = wind();
    let start = State::new(ORIGIN, 6, 3);
    let goals = [
        Cell { q: 4, r: -1 },
        Cell { q: -3, r: 2 },
        Cell { q: 0, r: 4 },
    ];
    let table = arrival_rounds(&map, &wind, &none(), 2, start, 6 + FAR);
    let best = goals.iter().map(|g| table[g]).min().unwrap();
    let route = route_to_nearest(&map, &wind, &none(), 2, start, &goals, 6 + FAR).unwrap();
    assert_eq!(
        (route.arrival, route.hull_left),
        (best.round, best.hull_left)
    );
}

// -------------------------------------------------------- arrival_rounds

#[test]
fn with_no_time_left_the_table_holds_only_the_start() {
    let start = State::new(ORIGIN, 9, 2);
    let table = arrival_rounds(&open_sea(2), &wind(), &none(), 2, start, 9);
    assert_eq!(table.len(), 1);
    assert_eq!(
        table[&ORIGIN],
        Arrival {
            round: 9,
            hull_left: 2
        }
    );
}

#[test]
fn the_table_agrees_with_route_to_nearest_cell_by_cell() {
    let map = map(3, |c| match (c.q, c.r) {
        (1, 0) | (-1, 1) => Terrain::Rock,
        (0, 2) => Terrain::Cliff,
        _ => Terrain::Clear,
    });
    for seed in [3, 11] {
        let wind = WindTable::new(seed, 10);
        for round in [0, 500] {
            let start = State::new(ORIGIN, round, 3);
            let table = arrival_rounds(&map, &wind, &none(), 2, start, round + FAR);
            assert!(table.len() > 1);
            for (cell, arrival) in &table {
                let route = route_to_nearest(&map, &wind, &none(), 2, start, &[*cell], round + FAR)
                    .expect("in the table, so reachable");
                assert_eq!(
                    (route.arrival, route.hull_left),
                    (arrival.round, arrival.hull_left)
                );
            }
        }
    }
}