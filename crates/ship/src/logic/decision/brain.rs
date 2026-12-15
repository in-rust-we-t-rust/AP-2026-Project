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
use shared::{IslandId, Params, Round, Seed, ShipId};
use std::collections::{BTreeMap, BTreeSet};
use std::ops::Deref;
use std::time::Duration;
use views::{Event, Rejection, ShipView};

use crate::knowledge::islands::IslandChart;
use crate::logic::pathfinding::pathfinding::Route;
use crate::logic::pathfinding::windtable::WindTable;
use crate::messages::api;
use crate::messages::api::{Outbox, Strategy};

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

pub(crate) struct Brain<T: Map> {
    memory: Option<Memory<T>>,
}

/// Everything the Ship remembers between rounds.
pub(crate) struct Memory<T: Map> {
    ship: ShipId,
    params: Params,
    map: T,
    wind: WindTable,
    /// Narrowed by proven facts only: always contains the Treasure.
    sound: BTreeSet<Cell>,
    /// `sound`, further narrowed by the claims accepted from rivals.
    believed: BTreeSet<Cell>,
    ///  The land cells of each Island and Water cells from which each Island can be moored at.
    island_chart: IslandChart,
    islands: BTreeMap<IslandId, IslandStatus>,
    rivals: BTreeMap<ShipId, Rival>,
    /// `ShipView` only says whether the Ship is moored, not where.
    moored_at: Option<IslandId>,
    last_action: Action,
    goal: Option<Goal>,
}

impl<T: Map + Clone + PartialEq + Send> Memory<T> {
    pub fn new(ship: ShipId, roster: Vec<ShipId>, params: Params, map: T, weather_seed: Seed) -> Self {
        let island_chart = IslandChart::new(&map);
        let islands = island_chart.ids().map(|id| (id, IslandStatus::Untried)).collect();

        Memory {
            ship,
            params,
            map,
            wind: WindTable::new(weather_seed, params.round_cap),
            sound: BTreeSet::new(),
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
            goal: None,
        }
    }
    pub fn round_results(
        &mut self,
        round: Round,
        events: Vec<Event>,
        inbox: Vec<Delivered>,
        rejected: Option<Rejection>,
    ) {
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
                Event::Inherited { from, clues } => todo!("flavio finisce il modulo"),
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
                Event::Declared { ship, cell } => todo!("remove this cell from Certain and from Maybe"),
                _ => (),
            }
        }
    }

    // ---------------------------------------------------------------- memory

    /// Reads the view and updates rival sightings. `None` if the Ship has sunk.
    fn see(&mut self, round: Round, view: &ShipView) -> Option<OwnStatus> {
        todo!()
    }

    fn on_event(&mut self, round: Round, event: &Event) {
        todo!()
    }

    fn on_answer(&mut self, round: Round, island: IslandId, answer: &IslandResponse) {
        todo!()
    }

    /// A letter's Clues are claims: they may only narrow `believed`.
    fn on_letter(&mut self, letter: &Delivered) {
        todo!()
    }

    fn on_rejected(&mut self, round: Round, rejection: Rejection) {
        todo!()
    }

    // ------------------------------------------------------------ candidates

    /// Clear water, not next to land, more than 1 from every corner.
    fn starting_cells(map: &T) -> BTreeSet<Cell> {
        todo!()
    }

    /// Applies an Island's Clue to both sets.
    fn narrow(&mut self, clue: Clue) {
        todo!()
    }

    /// Removes a cell that was declared wrongly.
    fn rule_out(&mut self, cell: Cell) {
        todo!()
    }

    // ------------------------------------------------------------- decisions

    /// `Declare` when standing on a candidate worth naming.
    fn declare(&self, round: Round, me: OwnStatus) -> Option<Action> {
        todo!()
    }

    /// Attack or escape.
    fn engage(&self, round: Round, me: OwnStatus) -> Option<Action> {
        todo!()
    }

    /// The rival worth a `Bombard` this round.
    fn attack_target(&self, round: Round, me: OwnStatus) -> Option<ShipId> {
        todo!()
    }

    /// The neighbouring cell to flee to, if the Ship is in danger.
    fn escape_cell(&self, round: Round, me: OwnStatus) -> Option<Cell> {
        todo!()
    }

    /// `AskClue` if moored and useful, `Moor` if next to the goal Island.
    fn use_island(&self, round: Round, me: OwnStatus) -> Option<Action> {
        todo!()
    }

    /// The next `Move` towards the goal, or `Hold` to wait for the wind.
    fn sail(&mut self, round: Round, me: OwnStatus) -> Option<Action> {
        todo!()
    }

    // ------------------------------------------------------------- itinerary

    /// Keeps the current goal while it is still useful, otherwise picks one.
    fn choose_goal(&self, round: Round, me: OwnStatus) -> Option<Goal> {
        todo!()
    }

    /// The route to `goal`, avoiding rocks unless they save `ROCK_SAVING` rounds.
    fn route_to(&self, round: Round, me: OwnStatus, goal: Goal) -> Option<Route> {
        todo!()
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
    fn decide(&mut self, round: Round, view: &ShipView, deadline: Duration) -> (Action, Outbox) {
        // First `Some` wins: declare, engage, use_island, sail; otherwise Hold.
        todo!()
    }
    fn on_game_over(&mut self, _round: Round, _reason: EndReason, _outcome: Option<Outcome>) {}
}
