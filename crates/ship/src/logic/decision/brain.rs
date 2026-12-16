//! Chooses the action of each round, using only what the Admiralty sends.
//!
//! Call [`Memory::new`] on `Welcome`, [`Memory::decide`] on `RoundOpen` and
//! [`Memory::observe`] on `RoundResult`.

// Temporary: remove once the bodies are written and `run` calls the brain.
#![allow(dead_code, unused_variables, clippy::needless_pass_by_value)]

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
use views::{Event, Rejection, ShipStatus, ShipView};
use crate::knowledge::blocked::occupied_cells;
use crate::knowledge::clues::ClueBook;
use crate::knowledge::islands::IslandChart;
use crate::logic::pathfinding::pathfinding::{route_to_nearest, Route, State};
use crate::logic::pathfinding::windtable::WindTable;
use crate::messages::api;
use crate::messages::api::{Outbox, Strategy};

/// Declare on a candidate when at most this many remain.
const DECLARE_LIMIT: usize = 5;/// Rounds a rock must save to be worth entering.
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
    islands: BTreeMap<IslandId, IslandStatus>,
    rivals: BTreeMap<ShipId, Rival>,
    /// `ShipView` only says whether the Ship is moored, not where.
    moored_at: Option<IslandId>,
    last_action: Action,
    plan: Option<Plan>,
}

impl<T: Map + Clone + PartialEq + Send> Memory<T> {
    pub fn new(ship: ShipId, roster: Vec<ShipId>, params: Params, map: T, weather_seed: Seed) -> Self {
        let island_chart = IslandChart::new(&map);
        let islands = island_chart.ids().map(|id| (id, IslandStatus::Untried)).collect();
        let book =  ClueBook::new(&map, island_chart.ids());
        //todo!("create path")
        Memory {
            ship,
            params,
            map,
            wind: WindTable::new(weather_seed, params.round_cap),
            book,
            pending_declared: Vec::new(),
            believed: BTreeSet::new(),
            island_chart,
            islands,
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
            moored_at: None,
            last_action: Action::Hold,
            plan: None,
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
        for letter in &inbox{
            self.book.record_letter(letter.from, letter.round, letter.clues.iter().copied());
        }
        for i in &events {
            match i {
                Event::Fired { by, target } => {
                    if *by == self.ship {
                        ()
                    } else {
                        todo!("run away")
                    }
                }
                Event::Hit { target, hull_left } => {
                    if *target == self.ship {
                        todo!("run away")
                    }
                    self.rivals.get_mut(target).unwrap().hull = *hull_left
                }
                Event::Moored { island } => self.moored_at = Some(island.clone()),
                Event::AllianceFormed { proposer, accepter } => {
                    if *proposer == self.ship {
                        todo!("Add ally")
                    } else {
                        ()
                    }
                }
                Event::AllianceBroken { by, with } => {
                    if *with == self.ship {
                        todo!("Remove ally")
                    } else {
                        ()
                    }
                }
                Event::Answered {island, answer} => self.book.record_island(*island, answer),
                Event::Inherited {from, clues } => self.book.record_inherited(*from, round, clues.iter().copied()),
                Event::Declared {cell, ..} => self.pending_declared.push(*cell),
                _ => ()
            }
        }
    }

    // ---------------------------------------------------------------- memory

    /// Reads the view and updates rival sightings. `None` if the Ship has sunk.
    fn round_open(&mut self, round: Round, deadline: Instant, view: &ShipView) -> Option<OwnStatus> {
        for cell in self.pending_declared.drain(..){
            self.book.record_wrong_declaration(cell);
        }
        match &view.ship_status {
            ShipStatus::Sunk { sunk_round, full_strength_clues_at_sinking } => None,
            ShipStatus::Afloat { position, hull, moored, ally, owned_clues } =>
                Some(OwnStatus {
                    position: position.clone(),
                    hull: hull.clone(),
                    moored: moored.clone(),
                    ally: ally.clone()
                })
        }
    }
    fn create_outbox(&self) -> Outbox{
        let mut res = Outbox::new();
        for (i, j) in &self.rivals{
            res.push(i.clone(), Vec::new(), "ciao".to_string()).expect("TODO: panic message");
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
        let mut option_status = Option::None;
        if let Some(memory) = &mut self.memory{
            let option_status = memory.round_open(round, deadline, view);
            match option_status{
                None => return (Action::Hold, Outbox::new()) ,
                _ => ()
            }
        }
        let mut status: OwnStatus = option_status.unwrap();

        if let Some(memory) = &mut self.memory{
            let likely = memory.book.likely();
            //declare winning
            if likely.contains(&status.position) && likely.len() < DECLARE_LIMIT {
                return (Action::Declare, Outbox::new());
            }

            if let moored = Some(memory.moored_at) {
                if
            }

            if !memory.moored_at && inside_moor_range{

            }
            if bombard or run{}
            //todo!("build blocked and goals use path to set horizon")
            let blocked = occupied_cells(view, memory.ship);
            if route_to_nearest(
                memory.map,
                &memory.wind,
                &blocked,
                memory.params.hull_strength.div_ceil(2),
                State::new(status.position, round, status.hull),
            ) {
                Action::Move {to: }
            }


            match status.ally{
                Some(ally) => {
                    if ally attacked {
                        
                    }
                },
                None => {
                    if alliance proposed {
                        Action::AcceptAlliance;
                    } else ()
                }
            }



            Action::Hold



        }


        todo!("ORDER ACTIONS BY PRIORITY, check if status is exhaustive")
    }
    fn on_game_over(&mut self, _round: Round, _reason: EndReason, _outcome: Option<Outcome>) {}
}
