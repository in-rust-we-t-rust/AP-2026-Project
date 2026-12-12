//! Interfaccia tra la Ship e il suo brain.

use ::messages::harness_prelude::{Action, Delivered, EndReason, Letter, Outcome};
use clue::Clue;
use geometry::Map;
use shared::{Params, Round, Seed, ShipId};
use std::time::Duration;
use views::{Event, Rejection, ShipView};


pub const MAX_LETTERS: usize = 3;
pub const MAX_CLUES_PER_LETTER: usize = 4;
pub const MAX_CHARS_PER_LETTER: usize = 256;


/// Contenuto di Welcome
#[derive(Debug)]
pub struct WelcomeInfo<T: Map + Clone + PartialEq + Send> {
    pub ship: ShipId,
    pub roster: Vec<ShipId>,
    pub params: Params,
    pub map: T,
    pub weather_seed: Seed,
}

/// Round risolto
#[derive(Debug)]
pub struct ResolvedRound {
    pub round: Round,
    pub events: Vec<Event>,
    pub inbox: Vec<Delivered>,
    pub rejected: Option<Rejection>,
}

/// Fine partita 
#[derive(Debug)]
pub struct GameEnd {
    pub round: Round,
    pub reason: EndReason,
    pub outcome: Option<Outcome>,
}


#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutboxError {
    TooManyLetters,
    TooManyClues,
    TextTooLong,
}

#[derive(Debug, Default)]
pub struct Outbox {
    letters: Vec<Letter>,
}

impl Outbox {
    pub fn new() -> Self {
        Self::default()
    }

    
    pub fn push(&mut self, to: ShipId, clues: Vec<Clue>, text: String) -> Result<(), OutboxError> {
        if self.letters.len() >= MAX_LETTERS {
            return Err(OutboxError::TooManyLetters);
        }
        if clues.len() > MAX_CLUES_PER_LETTER {
            return Err(OutboxError::TooManyClues);
        }
        if text.chars().count() > MAX_CHARS_PER_LETTER {
            return Err(OutboxError::TextTooLong);
        }
        self.letters.push(Letter { to, clues, text });
        Ok(())
    }

    /// Usato dal link per costruire la submit.
    pub(super) fn into_letters(self) -> Vec<Letter> {
        self.letters
    }
}

/// Risposta del brain per un round.
#[derive(Debug)]
pub struct Decision {
    pub action: Action,
    pub outbox: Outbox,
}

/// Interfaccia che il brain in teoria dovrebbe implementare (forse)
pub trait Strategy<T: Map + Clone + PartialEq + Send> {
    fn on_welcome(
        &mut self,
        ship: ShipId,
        roster: Vec<ShipId>,
        params: Params,
        map: T,
        weather_seed: Seed,
    );

    fn on_result(
        &mut self,
        round: Round,
        events: Vec<Event>,
        inbox: Vec<Delivered>,
        rejected: Option<Rejection>,
    );

    fn decide(&mut self, round: Round, view: &ShipView, deadline: Duration) -> (Action, Outbox);

    fn on_game_over(&mut self, _round: Round, _reason: EndReason, _outcome: Option<Outcome>) {}
}
