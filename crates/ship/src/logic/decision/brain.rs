//! Chooses the action of each round, using only what the Admiralty sends.
//!
//! Call [`Memory::new`] on `Welcome`, [`Memory::decide`] on `RoundOpen` and
//! [`Memory::observe`] on `RoundResult`.

// Temporary: remove once the bodies are written and `run` calls the brain.
#![allow(dead_code, unused_variables, clippy::needless_pass_by_value)]

use crate::knowledge::blocked::{occupied_cells, other_ships};
use crate::knowledge::clues::ClueBook;
use crate::knowledge::islands::IslandChart;
use crate::logic::mooring::{Answer, Berths, MooredChoice, MooredSituation, choose};
use crate::logic::pathfinding::search::{NextStep, Route, State, arrival_rounds, heuristic, route_to_nearest};
use crate::logic::pathfinding::windtable::WindTable;
use crate::messages::api::{Outbox, Strategy};
use clue::Clue;
use geometry::{Cell, Map};
use messages::harness_prelude::{EndReason, Outcome};
use messages::messages::info_types::{Action, Delivered};

use crate::logic::declare;
use crate::logic::declare::{DeclareChoice, DeclareSituation, hunt_goals};
use crate::logic::diplomacy::diplo::{Diplomacy, Sight};
use shared::{IslandId, Params, Round, Seed, ShipId};
use std::collections::{BTreeMap, BTreeSet};
use std::string::ToString;
use std::time::Instant;
use views::{Event, Rejection, ShipStatus, ShipView};

/// Rounds a rock must save to be worth entering.
const ROCK_SAVING: Round = 20; //todo!()

/// The Ship's own state this round, copied out of `ShipStatus::Afloat`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct OwnStatus {
    position: Cell,
    hull: u32,
    moored: bool,
    ally: Option<ShipId>,
}

/// What is remembered about one Island.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum IslandStatus {
    Untried,
    Waiting {
        until: Round,
    },
    /// A Clue was received but it may be weakened.
    Unconfirmed,
    /// The Island has nothing more to offer.
    Full,
    Refused {
        retry_at: Round,
    },
}

/// What is remembered about one rival.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Rival {
    /// Where and when it was last seen.
    last_seen: Option<(Cell, Round)>,
    hull: u32,
    /// It fired on this Ship in the last round.
    attacked_us: bool,
}

pub struct Letter {
    pub to: ShipId,
    /// Need not be clues the sender holds. Lying is the point.
    pub clues: Vec<Clue>,
    pub text: String,
}
impl Rival {
    pub fn new(params: Params) -> Self {
        Rival {
            last_seen: None,
            hull: params.hull_strength,
            attacked_us: false,
        }
    }
}

/// Where the Ship is heading.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Goal {
    Island(IslandId),
    /// A cell that may hold the Treasure.
    Treasure(Cell),
}
/// A route being followed.
struct Plan {
    goal: Goal,
    /// Where the Ship stood when the route was computed.
    start: Cell,
    route: Route,
}

pub(crate) struct Brain<T: Map> {
    memory: Option<Memory<T>>,
}
impl<T: Map> Default for Brain<T> {
    /// A brain that knows nothing yet: its memory is built on `Welcome`.
    fn default() -> Self {
        Self { memory: None }
    }
}
/// Everything the Ship remembers between rounds.
pub(crate) struct Memory<T: Map> {
    ship: ShipId,
    params: Params,
    map: T,
    wind: WindTable,
    /// Narrowed by proven facts only: always contains the Treasure.
    book: ClueBook,
    pending_declared: Vec<Cell>,
    /// `sound`, further narrowed by the claims accepted from rivals.
    believed: BTreeSet<Cell>,
    ///  The land cells of each Island and Water cells from which each Island can be moored at.
    island_chart: IslandChart,
    rivals: BTreeMap<ShipId, Rival>,
    /// `ShipView` only says whether the Ship is moored, not where.
    berths: Berths,
    last_action: Action,
    fired_on: bool,
    plan: Option<Plan>,
    /// Alliances, aggressors, liars and who to fire at: kept for the whole game.
    diplomacy: Diplomacy,
    /// The Island this Ship left last, so the sail step does not go straight back to it.
    last_left: Option<IslandId>,
}

impl<T: Map + Clone + PartialEq + Send> Memory<T> {
    pub fn new(ship: ShipId, roster: Vec<ShipId>, params: Params, map: T, weather_seed: Seed) -> Self {
        let island_chart = IslandChart::new(&map);
        let book = ClueBook::new(&map, island_chart.ids());
        Memory {
            ship,
            params,
            book,
            map,
            wind: WindTable::new(weather_seed, params.round_cap),
            pending_declared: Vec::new(),
            believed: BTreeSet::new(),
            island_chart,
            rivals: roster
                .into_iter()
                .filter(|&id| id != ship)
                .map(|id| {
                    let rival = Rival {
                        last_seen: None,
                        hull: params.hull_strength,
                        attacked_us: false,
                    };
                    (id, rival)
                })
                .collect(),
            last_action: Action::Hold,
            plan: None,
            fired_on: false,
            berths: Berths::new(),
            diplomacy: Diplomacy::new(ship, &params),
            last_left: None,
        }
    }
    pub fn round_results(
        &mut self,
        round: Round,
        events: Vec<Event>,
        inbox: Vec<Delivered>,
        rejected: Option<Rejection>,
    ) {
        //todo!("On rejection")
        for letter in &inbox {
            self.book
                .record_letter(letter.from, letter.round, letter.clues.iter().copied());
        }
        self.fired_on = false;
        for i in &events {
            match i {
                Event::Fired { by, target } => {
                    if *target == self.ship {
                        self.fired_on = true;
                    }
                }
                Event::Hit { target, hull_left } => {
                    if *target == self.ship {
                        self.fired_on = true;
                    } else if let Some(rival) = self.rivals.get_mut(target) {
                        rival.hull = *hull_left;
                    }
                }
                Event::Moored { island } => {
                    self.berths.record_moored(*island);
                    self.last_left = None;
                }
                Event::Answered { island, answer } => {
                    self.book.record_island(*island, answer);
                    self.berths.record_answer(*island, round, answer);
                }
                Event::Inherited { from, clues } => self.book.record_inherited(*from, round, clues.iter().copied()),
                Event::Declared { cell, .. } => self.pending_declared.push(*cell),
                _ => (), //todo!("alliance");
                         /*Event::AllianceFormed { proposer, accepter } => {
                             if *proposer == self.ship {

                             } else {
                                 ()
                             }
                         }
                         Event::AllianceBroken { by, with } => {
                             if *with == self.ship {
                             } else {
                                 ()
                             }
                         }*/
            }
        }
        self.diplomacy.observe(round, &events, &inbox, rejected);
    }

    // ---------------------------------------------------------------- memory

    /// Reads the view and updates rival sightings. `None` if the Ship has sunk.
    fn round_open(&mut self, round: Round, deadline: Instant, view: &ShipView) -> Option<OwnStatus> {
        for cell in self.pending_declared.drain(..) {
            self.book.record_wrong_declaration(cell);
        }
        match view.ship_status {
            ShipStatus::Sunk { .. } => None,
            ShipStatus::Afloat {
                position,
                hull,
                moored,
                ally,
                ..
            } => {
                if !moored {
                    self.berths.record_left();
                }
                for (ship, seen) in view.ship_position.iter() {
                    if let Some(cell) = seen {
                        if let Some(rival) = self.rivals.get_mut(&ship) {
                            rival.last_seen = Some((*cell, round));
                        }
                    }
                }
                Some(OwnStatus {
                    position,
                    hull,
                    moored,
                    ally,
                })
            }
        }
    }
    fn use_island(&self, round: Round, status: &OwnStatus) -> Option<Action> {
        if !status.moored {
            return None;
        }
        let Some(island) = self.berths.moored_at() else {
            return Some(Action::AskClue);
        };
        let Some(answer) = self.berths.answer() else {
            return Some(Action::AskClue);
        };

        let mut full_strength = false;
        if let Some(stored) = self.book.island_clues().get(&island) {
            full_strength = stored.full_strength;
        }

        let mut other_islands_left = false;
        for id in self.book.islands_to_visit() {
            if id != island {
                other_islands_left = true;
            }
        }

        let situation = MooredSituation {
            round,
            round_cap: self.params.round_cap,
            treasure_known: self.book.treasure().is_some(),
            in_danger: self.fired_on || status.hull <= self.params.bombard_damage,
            full_strength,
            answer,
            other_islands_left,
        };
        match choose(&situation) {
            MooredChoice::Ask => Some(Action::AskClue),
            MooredChoice::Wait => Some(Action::Hold),
            MooredChoice::Leave => None,
        }
    }

    /// `letters` (diplomacy's), then a greeting to each rival while there is room.
    fn create_outbox(&self, letters: Outbox) -> Outbox {
        let mut res = letters;
        for i in self.rivals.keys() {
            if res.push(*i, Vec::new(), "ciao".to_string()).is_err() {
                break;
            }
        }
        res
    }
    fn declare_steps(&self, round: Round, status: &OwnStatus, blocked: &BTreeSet<Cell>) -> Option<Action> {
        let start = State::new(status.position, round, status.hull);
        let rock_damage = self.params.rock_damage();

        let goals = hunt_goals(&self.book);
        let route = route_to_nearest(
            &self.map,
            &self.wind,
            blocked,
            rock_damage,
            start,
            &goals,
            self.params.round_cap,
        );
        let mut to_candidate = None;
        if let Some(route) = &route {
            to_candidate = Some(route.arrival.saturating_sub(round));
        }
        let situation = DeclareSituation {
            round,
            round_cap: self.params.round_cap,
            candidates: self.book.certain().len(),
            to_candidate,
            to_clue: self.rounds_to_next_clue(round, status, blocked),
            rival_closer: self.rival_closer(status.position, status.ally, &goals),
        };
        match declare::choose(&situation) {
            DeclareChoice::Declare => Some(Action::Declare),
            DeclareChoice::Hunt => match route?.next_step(round) {
                NextStep::Move { to } => Some(Action::Move { to }),
                NextStep::Wait => Some(Action::Hold),
                NextStep::Arrived => Some(Action::Declare),
            },
            DeclareChoice::GetClue => None,
        }
    }
    //rounds until the next Island Clue would be in hand, None if no Island can give one.
    fn rounds_to_next_clue(&self, round: Round, status: &OwnStatus, blocked: &BTreeSet<Cell>) -> Option<Round> {
        let to_visit = self.book.islands_to_visit();

        // Moored at an Island that still has a Clue: only the wait and one AskClue are left.
        if status.moored {
            if let Some(island) = self.berths.moored_at() {
                if to_visit.contains(&island) {
                    if let Some(Answer::Waiting { ready_at }) = self.berths.answer() {
                        return Some(ready_at.saturating_sub(round).saturating_add(1));
                    }
                    return Some(1);
                }
            }
        }
        // Otherwise: sail to the nearest anchorage, then Moor and AskClue (2 rounds).
        let start = State::new(status.position, round, status.hull);
        let arrivals = arrival_rounds(
            &self.map,
            &self.wind,
            blocked,
            self.params.rock_damage(),
            start,
            self.params.round_cap,
        );
        let mut best: Option<Round> = None;
        for island in to_visit {
            let Some(anchorage) = self.island_chart.anchorage_of(island) else {
                continue;
            };
            for cell in anchorage {
                if let Some(arrival) = arrivals.get(cell) {
                    let rounds = arrival.round.saturating_sub(round).saturating_add(2);
                    let better = match best {
                        Some(b) => rounds < b,
                        None => true,
                    };
                    if better {
                        best = Some(rounds);
                    }
                }
            }
        }
        best
    }
    /// Whether a rival (not the ally) was last seen nearer to the candidates than this Ship.
    fn rival_closer(&self, me: Cell, ally: Option<ShipId>, goals: &[Cell]) -> bool {
        let Some(mine) = heuristic(me, goals) else {
            return false;
        };
        for (id, rival) in &self.rivals {
            if Some(*id) == ally {
                continue;
            }
            if let Some((cell, _seen)) = rival.last_seen {
                if let Some(theirs) = heuristic(cell, goals) {
                    if theirs < mine {
                        return true;
                    }
                }
            }
        }
        false
    }
    /// The Islands worth sailing to: those that still have a Clue to give, except the one this
    /// Ship just left. Islands that refused it come only when no other is left, and the one just
    /// left only when it is the last.
    fn islands_to_sail_to(&self) -> Vec<IslandId> {
        let to_visit = self.book.islands_to_visit();
        let mut fresh = Vec::new();
        let mut refused = Vec::new();
        for island in &to_visit {
            if Some(*island) == self.last_left {
                continue;
            }
            if self.berths.refused_at(*island).is_some() {
                refused.push(*island);
            } else {
                fresh.push(*island);
            }
        }
        if !fresh.is_empty() {
            return fresh;
        }
        if !refused.is_empty() {
            return refused;
        }
        if let Some(island) = self.last_left {
            if to_visit.contains(&island) {
                return vec![island];
            }
        }
        Vec::new()
    }

    fn sail_step(&self, round: Round, status: &OwnStatus, blocked: &BTreeSet<Cell>) -> Option<Action> {
        // to_visit minus last left, refused ones last
        let islands = self.islands_to_sail_to();
        let mut goals = Vec::new();
        for island in &islands {
            if let Some(anchorage) = self.island_chart.anchorage_of(*island) {
                for cell in anchorage {
                    goals.push(*cell);
                }
            }
        }

        let start = State::new(status.position, round, status.hull);
        let cap = self.params.round_cap;
        let safe = route_to_nearest(&self.map, &self.wind, blocked, status.hull, start, &goals, cap);
        let rocky = route_to_nearest(
            &self.map,
            &self.wind,
            blocked,
            self.params.rock_damage(),
            start,
            &goals,
            cap,
        );
        let route = match (safe, rocky) {
            (Some(s), Some(r)) if s.arrival >= r.arrival.saturating_add(ROCK_SAVING) => r,
            (Some(s), _) => s,
            (None, r) => r?,
        };

        match route.next_step(round) {
            NextStep::Arrived => {
                for island in self.island_chart.islands_beside(status.position) {
                    if islands.contains(&island) {
                        return Some(Action::Moor { island });
                    }
                }
                None
            }
            NextStep::Move { to } => Some(Action::Move { to }),
            NextStep::Wait => Some(Action::Hold),
        }
    }
}

impl<T> Strategy<T> for Brain<T>
where
    T: Map + Clone + PartialEq + Send,
{
    fn on_welcome(&mut self, ship: ShipId, roster: Vec<ShipId>, params: Params, map: T, weather_seed: Seed) {
        self.memory = Some(Memory::new(ship, roster, params, map, weather_seed));
    }

    /// Records the contents of `RoundResult`.
    fn on_result(&mut self, round: Round, events: Vec<Event>, inbox: Vec<Delivered>, rejected: Option<Rejection>) {
        if let Some(memory) = &mut self.memory {
            memory.round_results(round, events, inbox, rejected);
        }
    }

    /// The best action for `round`. Returns `Action::Hold` if the Ship has sunk.
    fn decide(&mut self, round: Round, view: &ShipView, deadline: Instant) -> (Action, Outbox) {
        let Some(memory) = &mut self.memory else {
            return (Action::Hold, Outbox::new());
        };
        let Some(status) = memory.round_open(round, deadline, view) else {
            return (Action::Hold, Outbox::new());
        };
        let blocked = occupied_cells(view, memory.ship);

        // Diplomacy looks every round, so it remembers who is where and who fired.
        let other_ships = other_ships(view, memory.ship);
        let sight = Sight {
            position: status.position,
            hull: status.hull,
            ally: status.ally,
            ships: other_ships,
        };
        let fight = memory
            .diplomacy
            .decide(&memory.map, &memory.wind, round, &sight, &memory.book);

        // First `Some` wins: declare, use island, fight or run, sail to; otherwise Hold.
        let mut action = memory.declare_steps(round, &status, &blocked);

        //use island
        if action.is_none() {
            action = memory.use_island(round, &status);
            if action.is_none() && status.moored {
                // The mooring step chose to leave: do not sail straight back.
                memory.last_left = memory.berths.moored_at();
            }
        }

        //fight or run
        if action.is_none() {
            action = fight.action;
        }

        //sail to
        if action.is_none() {
            action = memory.sail_step(round, &status, &blocked);
        }

        let action = action.unwrap_or(Action::Hold);
        memory.diplomacy.played(action);
        (action, memory.create_outbox(fight.outbox))
    }
    fn on_game_over(&mut self, _round: Round, _reason: EndReason, _outcome: Option<Outcome>) {}
}
