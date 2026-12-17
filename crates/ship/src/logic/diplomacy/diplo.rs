#![allow(dead_code)]

use clue::Clue;
use geometry::{Cell, Map, visible};
use messages::messages::info_types::{Action, Delivered};
use shared::{Params, Round, ShipId};
use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};
use views::{Event, Rejection, ShipStatus, ShipView};

use crate::knowledge::clues::ClueBook;
use crate::messages::api::{MAX_CHARS_PER_LETTER, MAX_CLUES_PER_LETTER, MAX_LETTERS, Outbox};

/// Temporary solution for alliance
pub const ALLIANCE_TAG: &str = "[ALLIANCE]";

const HULL_MEMORY_ROUNDS: Round = 5;
const FRIENDLY_ROUNDS: Round = 10;
const PROPOSAL_COOLDOWN: Round = 5;
const REPROPOSE_AFTER: Round = 20;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum Posture {
    /// Fire only at Ships that fired at us
    Peaceful,
    /// Also fire at Ships that broke an alliance with us or lied to us
    #[default]
    Retaliatory,
    /// Fire at every visible Ship that is not an ally
    Aggressive,
}

/// What the rest of the brain receives
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Decision {
    pub action: Option<Action>,
    pub outbox: Outbox,
}

impl Decision {
    /// Adds the letters to the brain's outbox, as long as it has room
    pub fn add_letters_to(&self, outbox: &mut Outbox) {
        for letter in self.outbox.letters() {
            if outbox
                .push(letter.to, letter.clues.clone(), letter.text.clone())
                .is_err()
            {
                break;
            }
        }
    }
}

/// What this Ship can see
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sight {
    pub position: Cell,
    pub hull: u32,
    pub ally: Option<ShipId>,
    pub ships: Vec<(ShipId, Cell)>,
}

impl Sight {
    /// `None` if the Ship has sunk
    #[must_use]
    pub fn from_view(view: &ShipView) -> Option<Self> {
        match view.ship_status {
            ShipStatus::Afloat {
                position, hull, ally, ..
            } => Some(Self {
                position,
                hull,
                ally,
                ships: view
                    .ship_position
                    .iter()
                    .filter_map(|(id, cell)| cell.map(|c| (id, c)))
                    .collect(),
            }),
            ShipStatus::Sunk { .. } => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Reason {
    Opportunity,
    Liar,
    Betrayer,
    Aggressor,
}

/// A letter waiting for the next decide
#[derive(Debug, Clone, PartialEq, Eq)]
struct Draft {
    to: ShipId,
    clues: Vec<Clue>,
    text: String,
}

/// Alliances, letters and bombardment
#[derive(Debug)]
pub struct Diplomacy {
    me: ShipId,
    params: Params,
    posture: Posture,
    alliances: bool,

    ally: Option<ShipId>,
    claimed_proposers: BTreeSet<ShipId>,
    heard_from: BTreeMap<ShipId, Round>,
    proposed_to: BTreeMap<ShipId, Round>,

    aggressors: BTreeSet<ShipId>,
    betrayers: BTreeSet<ShipId>,
    sunk: BTreeSet<ShipId>,

    known_hull: BTreeMap<ShipId, (u32, Round)>,
    last_seen: BTreeMap<ShipId, (Cell, Round)>,
    last_action: Option<Action>,
    drafts: Vec<Draft>,
}

impl Diplomacy {
    /// Call it on Welcome
    #[must_use]
    pub fn new(me: ShipId, params: &Params) -> Self {
        Self {
            me,
            params: *params,
            posture: Posture::default(),
            alliances: false,
            ally: None,
            claimed_proposers: BTreeSet::new(),
            heard_from: BTreeMap::new(),
            proposed_to: BTreeMap::new(),
            aggressors: BTreeSet::new(),
            betrayers: BTreeSet::new(),
            sunk: BTreeSet::new(),
            known_hull: BTreeMap::new(),
            last_seen: BTreeMap::new(),
            last_action: None,
            drafts: Vec::new(),
        }
    }

    /// Choose how ready the Ship is to open fire
    pub fn set_posture(&mut self, posture: Posture) {
        self.posture = posture;
    }

    /// Alliances are currently off
    pub fn set_alliances(&mut self, on: bool) {
        self.alliances = on;
    }

    /// Call if the brain plays an action different from the suggested one
    pub fn played(&mut self, action: Action) {
        self.last_action = Some(action);
    }

    /// Queue a letter for the next decide
    pub fn say(&mut self, to: ShipId, mut clues: Vec<Clue>, text: &str) {
        if to == self.me || self.drafts.len() >= MAX_LETTERS {
            return;
        }
        clues.truncate(MAX_CLUES_PER_LETTER);
        let text = text.chars().take(MAX_CHARS_PER_LETTER).collect();
        self.drafts.push(Draft { to, clues, text });
    }

    /// What happened in the round
    pub fn observe(&mut self, round: Round, events: &[Event], inbox: &[Delivered], rejected: Option<Rejection>) {
        self.handle_rejection(rejected);
        self.handle_events(events, round);
        self.handle_inbox(inbox, round);
    }

    /// Entry point used each round
    pub fn decide<M: Map>(&mut self, map: &M, round: Round, sight: &Sight, clues: &ClueBook) -> Decision {
        // A new alliance is a peace: whatever the new ally did before is forgiven
        if let Some(new_ally) = sight.ally.filter(|&a| Some(a) != self.ally) {
            self.aggressors.remove(&new_ally);
            self.betrayers.remove(&new_ally);
        }
        self.ally = sight.ally;
        if self.ally.is_some() {
            self.claimed_proposers.clear();
        }

        let liars = clues.liars();
        let action = self.choose_action(map, sight, round, liars);
        if let Some(Action::ProposeAlliance { to }) = action {
            self.announce_proposal(to, round);
        }
        self.remember_sight(sight, round);
        self.last_action = action;
        Decision {
            action,
            outbox: self.take_outbox(liars),
        }
    }

    /// Letters to a liar are dropped
    fn take_outbox(&mut self, liars: &BTreeSet<ShipId>) -> Outbox {
        let mut outbox = Outbox::new();
        for draft in std::mem::take(&mut self.drafts) {
            if liars.contains(&draft.to) {
                continue;
            }
            if outbox.push(draft.to, draft.clues, draft.text).is_err() {
                break;
            }
        }
        outbox
    }

    fn handle_rejection(&mut self, rejected: Option<Rejection>) {
        match (rejected, self.last_action) {
            (Some(Rejection::NoSuchProposal), Some(Action::AcceptAlliance { proposer })) => {
                self.claimed_proposers.remove(&proposer);
            }
            (
                Some(Rejection::TargetHasSunk),
                Some(Action::Bombard { target } | Action::ProposeAlliance { to: target }),
            ) => {
                self.sunk.insert(target);
            }
            _ => {}
        }
    }

    fn handle_events(&mut self, events: &[Event], round: Round) {
        for event in events {
            match event {
                Event::Fired { by, target } if *target == self.me && *by != self.me => {
                    self.aggressors.insert(*by);
                }
                Event::AllianceBroken { by, with } if *with == self.me && *by != self.me => {
                    self.betrayers.insert(*by);
                }
                Event::Hit { target, hull_left } => {
                    self.known_hull.insert(*target, (*hull_left, round));
                }
                Event::Sunk { ship, .. } => {
                    self.sunk.insert(*ship);
                    self.known_hull.remove(ship);
                }
                _ => {}
            }
        }
    }

    fn handle_inbox(&mut self, inbox: &[Delivered], round: Round) {
        for letter in inbox.iter().filter(|l| l.from != self.me) {
            self.heard_from.insert(letter.from, round);
            if letter.text.contains(ALLIANCE_TAG) {
                self.claimed_proposers.insert(letter.from);
            }
        }
    }

    fn choose_action<M: Map>(&self, map: &M, sight: &Sight, round: Round, liars: &BTreeSet<ShipId>) -> Option<Action> {
        let ally_is_hostile = self
            .ally
            .is_some_and(|a| liars.contains(&a) || self.aggressors.contains(&a));
        if ally_is_hostile {
            return Some(Action::BreakAlliance);
        }
        if let Some(shot) = self.choose_bombard(map, sight, round, liars) {
            return Some(shot);
        }
        if self.ally.is_some() || !self.alliances {
            return None;
        }
        // Accepting comes before proposing
        let accepted = self
            .claimed_proposers
            .iter()
            .copied()
            .find(|s| !liars.contains(s))
            .map(|proposer| Action::AcceptAlliance { proposer });
        accepted.or_else(|| self.choose_proposal(round, liars))
    }

    /// Proposes to the Ship that wrote last, if it is not hostile
    fn choose_proposal(&self, round: Round, liars: &BTreeSet<ShipId>) -> Option<Action> {
        let last_proposal = self.proposed_to.values().copied().max();
        if last_proposal.is_some_and(|r| round.saturating_sub(r) < PROPOSAL_COOLDOWN) {
            return None;
        }
        self.heard_from
            .iter()
            .filter(|&(&id, &heard)| {
                round.saturating_sub(heard) <= FRIENDLY_ROUNDS
                    && self.is_friendly(id, liars)
                    && self
                        .proposed_to
                        .get(&id)
                        .is_none_or(|&r| round.saturating_sub(r) >= REPROPOSE_AFTER)
            })
            .max_by_key(|&(&id, &heard)| (heard, Reverse(id)))
            .map(|(&to, _)| Action::ProposeAlliance { to })
    }

    /// Not a liar, not hostile to us, not sunk
    fn is_friendly(&self, ship: ShipId, liars: &BTreeSet<ShipId>) -> bool {
        ship != self.me
            && !liars.contains(&ship)
            && !self.aggressors.contains(&ship)
            && !self.betrayers.contains(&ship)
            && !self.sunk.contains(&ship)
    }

    /// The tag goes first, so a full outbox never drops it
    fn announce_proposal(&mut self, to: ShipId, round: Round) {
        self.proposed_to.insert(to, round);
        let tag = Draft {
            to,
            clues: Vec::new(),
            text: ALLIANCE_TAG.to_string(),
        };
        self.drafts.insert(0, tag);
        self.drafts.truncate(MAX_LETTERS);
    }

    /// Picks the best target in sight, or nobody
    fn choose_bombard<M: Map>(&self, map: &M, sight: &Sight, round: Round, liars: &BTreeSet<ShipId>) -> Option<Action> {
        let range = self.params.bombard_range;
        sight
            .ships
            .iter()
            .filter(|&&(id, _)| id != self.me && Some(id) != sight.ally && !self.sunk.contains(&id))
            .filter_map(|&(id, cell)| {
                let distance = sight.position.distance(cell);
                let reason = self.reason(id, liars)?;
                let in_reach = distance <= range && visible(map, sight.position, cell, self.params.vision_range);
                let safe_shot = distance < range || self.stationary(id, cell, round);
                (in_reach && safe_shot).then(|| (self.can_finish(id, round), reason, Reverse(id)))
            })
            .max()
            .map(|(_, _, Reverse(target))| Action::Bombard { target })
    }

    fn reason(&self, ship: ShipId, liars: &BTreeSet<ShipId>) -> Option<Reason> {
        if self.aggressors.contains(&ship) {
            return Some(Reason::Aggressor);
        }
        if self.posture == Posture::Peaceful {
            return None;
        }
        if self.betrayers.contains(&ship) {
            Some(Reason::Betrayer)
        } else if liars.contains(&ship) {
            Some(Reason::Liar)
        } else if self.posture == Posture::Aggressive {
            Some(Reason::Opportunity)
        } else {
            None
        }
    }

    /// Seen in the same cell in the previous round
    fn stationary(&self, ship: ShipId, cell: Cell, round: Round) -> bool {
        self.last_seen
            .get(&ship)
            .is_some_and(|&(c, r)| c == cell && r + 1 == round)
    }

    fn can_finish(&self, ship: ShipId, round: Round) -> bool {
        self.known_hull.get(&ship).is_some_and(|&(hull, seen)| {
            round.saturating_sub(seen) <= HULL_MEMORY_ROUNDS && hull <= self.params.bombard_damage
        })
    }

    fn remember_sight(&mut self, sight: &Sight, round: Round) {
        for &(id, cell) in &sight.ships {
            self.last_seen.insert(id, (cell, round));
        }
    }
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
