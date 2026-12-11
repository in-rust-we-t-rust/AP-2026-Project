//! The main functions of this file are:
//! `[route_to_nearest]` which, given current state and target cells, computes the shortest route from start to goals
//!
//! `[arrival_rounds]` given current state computes how many rounds are necessary to get to each cell
//! this one is used by brain to find optimal order of traversal map (i.e. which islands to visit)

use crate::logic::pathfinding::windtable::WindTable;
use geometry::{Cell, Direction, Map, Terrain};
use shared::Round;
use std::cmp::{Ordering, Reverse};
use std::collections::{BTreeMap, BTreeSet};

/// The six courses in direction-number order (East is 0)
pub const DIRECTIONS: [Direction; 6] = [
    Direction::East,
    Direction::NorthEast,
    Direction::NorthWest,
    Direction::West,
    Direction::SouthWest,
    Direction::SouthEast,
];

///Window in which is worth computing wind changes
/// since it blows in each `direction` at least once every 60 turns
const WINDOW: Round = 60;

/// A point in the search: standing in `cell`, free to act from `round`, with
/// `hull` hull points left
#[derive(Copy, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Debug)]
pub struct State {
    cell: Cell,
    round: Round,
    hull: u32,
}

impl State {
    #[must_use]
    pub const fn new(cell: Cell, round: Round, hull: u32) -> Self {
        Self { cell, round, hull }
    }

    /// The cell the ship stands in
    #[must_use]
    pub const fn cell(self) -> Cell {
        self.cell
    }

    /// The first round in which the ship can act from `cell`
    #[must_use]
    pub const fn round(self) -> Round {
        self.round
    }

    /// The hull points left.
    #[must_use]
    pub const fn hull(self) -> u32 {
        self.hull
    }
}

/// When a cell is reached and with how much hull left. Ordered so that the
/// smaller value is the better one: earlier first, then more hull left
#[derive(Copy, Clone, PartialEq, Eq, Debug)]
pub struct Arrival {
    /// First round in which the ship can act while standing in the cell
    pub round: Round,
    /// Hull points left on arrival
    pub hull_left: u32,
}

impl Ord for Arrival {
    fn cmp(&self, other: &Self) -> Ordering {
        self.round
            .cmp(&other.round)
            .then_with(|| other.hull_left.cmp(&self.hull_left))
    }
}

impl PartialOrd for Arrival {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// A move to submit in a given round: play `Action::Move { to }` in round
/// `depart`, then act again from round `depart + 1`, standing in `to`
#[derive(Copy, Clone, PartialEq, Eq, Debug)]
pub struct PlannedMove {
    /// Round in which the move is submitted
    pub depart: Round,
    /// Neighboring cell to sail into
    pub to: Cell,
}

/// What to do this round to follow a [`Route`].
#[derive(Copy, Clone, PartialEq, Eq, Debug)]
pub enum NextStep {
    /// Already standing on the goal
    Arrived,
    /// Sail into this neighboring cell now (`Action::Move`)
    Move {
        /// The cell to sail into
        to: Cell,
    },
    /// The route departs in a later round, for example because it waits for
    /// the wind to turn: stay still (`Action::Hold`)
    Wait,
}

/// The earliest route to the nearest goal
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Route {
    /// The goal that was reached
    pub goal: Cell,
    /// First round in which the ship can act while standing on `goal`
    pub arrival: Round,
    /// Hull points left on arrival: the start hull minus `rock_damage` for
    /// every rock entered
    pub hull_left: u32,
    /// Moves in order, with strictly increasing `depart`. Empty if the ship
    /// already stands on a goal
    pub moves: Vec<PlannedMove>,
}

impl Route {
    /// What to do in `round`, the round being played now
    ///
    /// Moves whose `depart` is already in the past are skipped, so the same
    /// route can be followed across rounds
    #[must_use]
    pub fn next_step(&self, round: Round) -> NextStep {
        match self.moves.iter().find(|m| m.depart >= round) {
            None => NextStep::Arrived,
            Some(m) if m.depart == round => NextStep::Move { to: m.to },
            Some(_) => NextStep::Wait,
        }
    }
}

/// How the planner treats a cell it might sail into
#[derive(Copy, Clone, PartialEq, Eq, Debug)]
pub enum Entry {
    /// Clear water: free to enter
    Clear,
    /// A rock: costs `rock_damage` hull, and may be entered only if the hull
    /// stays at 1 or more
    Rock,
    /// Land, a cell outside the sea, or a cell in `blocked`: never entered
    Closed,
}

/// How the planner treats `cell`: [`Entry::Closed`] if it is in `blocked` or
/// is land or outside the sea, otherwise [`Entry::Rock`] for
/// [`Terrain::Rock`] and [`Entry::Clear`] for [`Terrain::Clear`]
#[must_use]
pub fn entry(map: &impl Map, blocked: &BTreeSet<Cell>, cell: Cell) -> Entry {
    if blocked.contains(&cell) {
        return Entry::Closed;
    }
    match map.terrain(cell) {
        Some(Terrain::Clear) => Entry::Clear,
        Some(Terrain::Rock) => Entry::Rock,
        _ => Entry::Closed,
    }
}
/// First round at or after `from` in which sailing in `direction` is allowed
/// and the move still arrives by `horizon`, or `None` if there is none
///
/// The wind of round `r` is `wind.at(r)` ([`WindTable::at`]).
#[must_use]
pub fn first_open_round(direction: Direction, from: Round, horizon: Round, wind: &WindTable) -> Option<Round> {
    // Departing in round r arrives in round r + 1, so we need r + 1 <= horizon
    let last_departure = horizon.checked_sub(1)?;
    // An open round always exists within 60 rounds of `from`, so look no further
    let last_scanned = last_departure.min(from.saturating_add(WINDOW - 1));
    (from..=last_scanned).find(|&r| direction.relative_angle(wind.at(r)) != 3)
}
/// The states reachable from `from` in one move, each with the course sailed,
/// in [`DIRECTIONS`] order. Moves into closed cells, into a rock the hull
/// cannot afford (`from.hull() <= rock_damage`), or that would arrive after
/// `horizon`, are left out. Entering a rock subtracts `rock_damage` from the
/// new state's hull
#[must_use]
pub fn successors(
    map: &impl Map,
    wind: &WindTable,
    blocked: &BTreeSet<Cell>,
    rock_damage: u32,
    from: State,
    horizon: Round,
) -> Vec<(Direction, State)> {
    let mut result = Vec::new();
    for direction in DIRECTIONS {
        let to = from.cell().neighbour(direction);

        let hull = match entry(map, blocked, to) {
            Entry::Clear => from.hull(),
            Entry::Rock if from.hull() > rock_damage => from.hull() - rock_damage,
            Entry::Rock | Entry::Closed => continue,
        };

        let Some(depart) = first_open_round(direction, from.round(), horizon, wind) else {
            continue;
        };

        result.push((direction, State::new(to, depart + 1, hull)));
    }
    result
}

/// Admissible, consistent estimate of the rounds left from `cell`: the hex
/// distance to the nearest of `goals`. `None` if `goals` is empty
#[must_use]
pub fn heuristic(cell: Cell, goals: &[Cell]) -> Option<u32> {
    goals.iter().map(|&goal| cell.distance(goal)).min()
}

/// A* from `start` to the nearest of `goals`.
///
/// Returns `None` if no goal is reachable with arrival round up to and
/// including `horizon`. Among routes that arrive at the same round, the one
/// with more hull left wins
#[must_use]
pub fn route_to_nearest(
    map: &impl Map,
    wind: &WindTable,
    blocked: &BTreeSet<Cell>,
    rock_damage: u32,
    start: State,
    goals: &[Cell],
    horizon: Round,
) -> Option<Route> {
    //edge cases
    let h0 = heuristic(start.cell(), goals)?;
    if h0 == 0 {
        return Some(Route {
            goal: start.cell(),
            arrival: start.round(),
            hull_left: start.hull(),
            moves: Vec::new(),
        });
    }
    if start.round() + h0 > horizon {
        return None;
    }
    // open list, ordered by (f, Reverse(hull), h, state)
    // Reverse(hull) comes before h because with same f the algorithm should
    // prioritize remaining hull instead of heuristic
    let mut open: BTreeSet<(u32, Reverse<u32>, u32, State)> = BTreeSet::new();
    // states that are final
    let mut settled: BTreeSet<(Cell, u32)> = BTreeSet::new(); // (cell, hull)
    // best arrival round found so far for each (cell, hull)
    let mut best: BTreeMap<(Cell, u32), Round> = BTreeMap::new();
    // the parent of each state, to rebuild the route
    let mut parent: BTreeMap<State, State> = BTreeMap::new();

    open.insert((start.round() + h0, Reverse(start.hull()), h0, start));
    best.insert((start.cell(), start.hull()), start.round());

    //pop the first element
    while let Some((_, _, _, current)) = open.pop_first() {
        //insert in visited if not present
        if !settled.insert((current.cell(), current.hull())) {
            continue;
        }

        //if the goal is reached return the route
        if goals.contains(&current.cell()) {
            return Some(build_route(current, &parent, start));
        }
        for (_direction, next) in successors(map, wind, blocked, rock_damage, current, horizon) {
            let key = (next.cell(), next.hull());
            //if already present continue
            if settled.contains(&key) {
                continue;
            }
            //compute heuristic
            let Some(h) = heuristic(next.cell(), goals) else {
                continue;
            };
            if next.round() + h > horizon {
                continue;
            }
            if best.get(&key).is_some_and(|&r| r <= next.round()) {
                continue;
            }

            //update best results and parent for routing
            best.insert(key, next.round());
            parent.insert(next, current);
            //add neighbors to queue
            open.insert((next.round() + h, Reverse(next.hull()), h, next));
        }
    }
    None // the queue is empty so no goal can be reached within horizon
}

///Builds the route from start to `goal_state` using parent tree
fn build_route(goal_state: State, parent: &BTreeMap<State, State>, start: State) -> Route {
    let mut moves = Vec::new();
    let mut state = goal_state;
    while state != start {
        moves.push(PlannedMove {
            depart: state.round() - 1,
            to: state.cell(),
        });
        state = parent[&state];
    }
    moves.reverse();
    Route {
        goal: goal_state.cell(),
        arrival: goal_state.round(),
        hull_left: goal_state.hull(),
        moves,
    }
}

/// Best [`Arrival`] for every reachable cell: the same search with `h = 0`,
/// for scoring many targets (such as all Islands) with one pass.
///
/// Cells that cannot be reached by `horizon` are absent from the result.
#[must_use]
pub fn arrival_rounds(
    map: &impl Map,
    wind: &WindTable,
    blocked: &BTreeSet<Cell>,
    rock_damage: u32,
    start: State,
    horizon: Round,
) -> BTreeMap<Cell, Arrival> {
    let mut result = BTreeMap::new();
    let mut open: BTreeSet<(Round, Reverse<u32>, State)> = BTreeSet::new();
    let mut settled: BTreeSet<(Cell, u32)> = BTreeSet::new();
    let mut best: BTreeMap<(Cell, u32), Round> = BTreeMap::new();

    open.insert((start.round(), Reverse(start.hull()), start));
    best.insert((start.cell(), start.hull()), start.round());

    //pop head of queue
    while let Some((_, _, current)) = open.pop_first() {
        //add current cell to results
        if !settled.insert((current.cell(), current.hull())) {
            continue;
        }
        result.entry(current.cell()).or_insert(Arrival {
            round: current.round(),
            hull_left: current.hull(),
        });
        //push neighbors to queue (if not present and if it found a better path)
        for (_direction, next) in successors(map, wind, blocked, rock_damage, current, horizon) {
            let key = (next.cell(), next.hull());
            if settled.contains(&key) {
                continue;
            }
            if best.get(&key).is_some_and(|&r| r <= next.round()) {
                continue;
            }
            best.insert(key, next.round());
            open.insert((next.round(), Reverse(next.hull()), next));
        }
    }
    result
}
#[cfg(test)]
#[path = "tests.rs"]
mod tests;
