//! Chooses the action of each round, using only what the Admiralty sends.
//!
//! Call [`Memory::new`] on `Welcome`, [`Memory::decide`] on `RoundOpen` and
//! [`Memory::observe`] on `RoundResult`.

// Temporary: remove once the bodies are written and `run` calls the brain.
#![allow(dead_code, unused_variables, clippy::needless_pass_by_value)]

use crate::knowledge::blocked::occupied_cells;
use crate::knowledge::clues::ClueBook;
use crate::knowledge::islands::IslandChart;
use crate::logic::mooring::{Berths, MooredChoice, MooredSituation, choose};
use crate::logic::pathfinding::pathfinding::{Route, State, route_to_nearest};
use crate::logic::pathfinding::windtable::WindTable;
use crate::messages::api;
use crate::messages::api::{Outbox, Strategy};
use clue::Clue;
use geometry::{Cell, Map};
use islandtrait::island::IslandResponse;
use messages::harness_prelude::{EndReason, Outcome};
use messages::messages::info_types::{Action, Delivered};
use messages::messages::message_types::AdmiraltyToShip;
use shared::{IslandId, Params, Round, Seed, ShipId, TurnToken};
use std::collections::{BTreeMap, BTreeSet};
use std::ops::Deref;
use std::ptr::read_unaligned;
use std::string::ToString;
use std::time::{Duration, Instant};
use views::Event::Moored;
use views::{Event, Rejection, ShipStatus, ShipView};

/// Declare on a candidate when at most this many remain.
const DECLARE_LIMIT: usize = 2;
/// Rounds a rock must save to be worth entering.
const ROCK_SAVING: Round = 6; //todo!()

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
}

impl<T: Map + Clone + PartialEq + Send> Memory<T> {
    pub fn new(ship: ShipId, roster: Vec<ShipId>, params: Params, map: T, weather_seed: Seed) -> Self {
        let island_chart = IslandChart::new(&map);
        let book = ClueBook::new(&map, island_chart.ids());
        //todo!("create path")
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
                        todo!("run away")
                    }else {
                        self.rivals.get_mut(target).unwrap().hull = *hull_left;
                    }
                }
                Event::Moored { island } => self.berths.record_moored(*island),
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
    }

    // ---------------------------------------------------------------- memory

    /// Reads the view and updates rival sightings. `None` if the Ship has sunk.
    fn round_open(&mut self, round: Round, deadline: Instant, view: &ShipView) -> Option<OwnStatus> {
        for cell in self.pending_declared.drain(..) {
            self.book.record_wrong_declaration(cell);
        }
        match &view.ship_status {
            ShipStatus::Sunk {
                sunk_round,
                full_strength_clues_at_sinking,
            } => None,
            ShipStatus::Afloat {
                position,
                hull,
                moored,
                ally,
                owned_clues,
            } => {
                if !*moored {
                    self.berths.record_left();
                }
                Some(OwnStatus {
                    position: position.clone(),
                    hull: hull.clone(),
                    moored: moored.clone(),
                    ally: ally.clone(),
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

    fn create_outbox(&self) -> Outbox {
        let mut res = Outbox::new();
        for (i, j) in &self.rivals {
            res.push(i.clone(), Vec::new(), "ciao".to_string())
                .expect("TODO: panic message");
        }
        res
    }
    /// Cells to stand on to reach `goal`.
    fn goal_cells(&self, goal: Goal) -> Vec<Cell> {
        match goal {
            Goal::Island(id) => self
                .island_chart
                .anchorage_of(id)
                .map(|cells| cells.iter().copied().collect())
                .unwrap_or_default(),
            Goal::Treasure(cell) => vec![cell],
        }
    }

    /// Where the plan says the Ship stands at the start of `round`.
    /// Moves are in increasing `depart` order; a move played in round d lands in round d + 1.
    fn expected_position(plan: &Plan, round: Round) -> Cell {
        plan.route
            .moves
            .iter()
            .take_while(|planned| planned.depart < round)
            .last()
            .map_or(plan.start, |planned| planned.to)
    }

    /// Whether an Island is still worth a visit.
    fn wants_visit(status: IslandStatus, round: Round) -> bool {
        match status {
            IslandStatus::Full => false,
            IslandStatus::Refused { retry_at } => round >= retry_at,
            IslandStatus::Untried | IslandStatus::Waiting { .. } | IslandStatus::Unconfirmed => true,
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
    fn decide(&mut self, round: Round, view: &ShipView, deadline: std::time::Instant) -> (Action, Outbox) {
        // First `Some` wins: declare, engage, use_island, sail; otherwise Hold.
        return if let Some(memory) = &mut self.memory
            && let Some(status) = memory.round_open(round, deadline, view)
        {
            let certain = memory.book.certain();

            //declare winning
            if certain.contains(&status.position) && certain.len() < memory.params.archipelago_radius.div_ceil(50) as usize {
                return (Action::Declare, memory.create_outbox());
            }

            //use island
            if let Some(use_island) = memory.use_island(round, &status) {
                return (use_island, memory.create_outbox());
            }
            //todo!("bombard or run")

            let blocked = occupied_cells(view, memory.ship);
            /*if route_to_nearest(
                            memory.map,
                            &memory.wind,
                            &blocked,
                            memory.params.hull_strength.div_ceil(2),
                            State::new(status.position, round, status.hull),
                        ) {
                            Action::Move {to: }
                        }
            */
            (Action::Hold, memory.create_outbox())
        } else {
            (Action::Hold, Outbox::new())
        };
    }
    fn on_game_over(&mut self, _round: Round, _reason: EndReason, _outcome: Option<Outcome>) {}
}
