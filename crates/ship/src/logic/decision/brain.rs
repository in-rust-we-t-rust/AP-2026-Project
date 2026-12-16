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
use std::time::{Duration, Instant};
use views::{Event, Rejection, ShipStatus, ShipView};

use crate::knowledge::islands::IslandChart;
use crate::logic::pathfinding::pathfinding::{route_to_nearest, Route, State};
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
        //todo!("create path")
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
    fn round_open(&mut self, round: Round, deadline: Instant, view: &ShipView) -> Option<OwnStatus> {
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
    //todo!("fn create_outbox")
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
        //todo!("declare")
        if let Some(memory) = &mut self.memory{
            if memory.moored_at && not_asked{

            }
            if !memory.moored_at && inside_moor_range{

            }
            if bombard or run
            //todo!("flavio rocks")
            //todo!("build blocked and goals use path to set horizon")
            if route_to_nearest(
                memory.map,
                &memory.wind,
                blocked,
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
