use ::messages::harness_prelude::{Action, Delivered, EndReason, Letter, Outcome};
use clue::Clue;
use geometry::Map;
use shared::{Params, Round, Seed, ShipId};
use std::fmt;
use std::time::Instant;
use views::{Event, Rejection, ShipView};

pub const MAX_LETTERS: usize = 3;
pub const MAX_CLUES_PER_LETTER: usize = 4;
pub const MAX_CHARS_PER_LETTER: usize = 256;

#[derive(Debug)]
pub struct WelcomeInfo<T: Map + Clone + PartialEq + Send> {
    pub ship: ShipId,
    pub roster: Vec<ShipId>,
    pub params: Params,
    pub map: T,
    pub weather_seed: Seed,
}

#[derive(Debug)]
pub struct ResolvedRound {
    pub round: Round,
    pub events: Vec<Event>,
    pub inbox: Vec<Delivered>,
    pub rejected: Option<Rejection>,
}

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

impl fmt::Display for OutboxError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let msg = match self {
            Self::TooManyLetters => "outbox already holds the maximum number of letters",
            Self::TooManyClues => "letter carries too many clues",
            Self::TextTooLong => "letter text is too long",
        };
        f.write_str(msg)
    }
}

impl std::error::Error for OutboxError {}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Outbox {
    letters: Vec<Letter>,
}

impl Outbox {
    #[must_use]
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
    
    #[must_use]
    pub fn letters(&self) -> &[Letter] {
        &self.letters
    }

    pub(super) fn into_letters(self) -> Vec<Letter> {
        self.letters
    }
}

#[derive(Debug)]
pub struct Decision {
    pub action: Action,
    pub outbox: Outbox,
}

pub trait Strategy<T: Map + Clone + PartialEq + Send> {
    fn on_welcome(&mut self, ship: ShipId, roster: Vec<ShipId>, params: Params, map: T, weather_seed: Seed);

    fn on_result(&mut self, round: Round, events: Vec<Event>, inbox: Vec<Delivered>, rejected: Option<Rejection>);

    fn decide(&mut self, round: Round, view: &ShipView, deadline: Instant) -> (Action, Outbox);

    fn on_game_over(&mut self, _round: Round, _reason: EndReason, _outcome: Option<Outcome>) {}
}

#[cfg(test)]
mod tests {
    use super::*;
    use geometry::Cell;

    #[test]
    fn outbox_accepts_up_to_max_letters() {
        let mut outbox = Outbox::new();
        for (i, ship_id) in ShipId::ALL.iter().copied().take(MAX_LETTERS).enumerate() {
            let _ = i;
            assert!(
                outbox
                    .push(ship_id, Vec::new(), "msg".to_string())
                    .is_ok()
            );
        }
        assert_eq!(outbox.letters().len(), MAX_LETTERS);
        assert_eq!(
            outbox.push(ShipId(5), Vec::new(), "extra".to_string()),
            Err(OutboxError::TooManyLetters)
        );
    }

    #[test]
    fn outbox_rejects_excess_clues_and_chars() {
        let mut outbox = Outbox::new();
        let clue = Clue::Within {
            centre: Cell { q: 0, r: 0 },
            radius: 2,
        };
        let too_many_clues = vec![clue; MAX_CLUES_PER_LETTER + 1];
        assert_eq!(
            outbox.push(ShipId(0), too_many_clues, "ok".to_string()),
            Err(OutboxError::TooManyClues)
        );

        let too_long = "a".repeat(MAX_CHARS_PER_LETTER + 1);
        assert_eq!(
            outbox.push(ShipId(0), Vec::new(), too_long),
            Err(OutboxError::TextTooLong)
        );
        assert!(outbox.letters().is_empty());
    }

    #[test]
    fn outbox_accepts_exact_limits_and_drains_letters() {
        let mut outbox = Outbox::new();
        let clues = vec![
            Clue::Within {
                centre: Cell { q: 0, r: 0 },
                radius: 1,
            };
            MAX_CLUES_PER_LETTER
        ];
        let text = "é".repeat(MAX_CHARS_PER_LETTER);

        assert!(outbox.push(ShipId(1), clues, text).is_ok());
        let letters = outbox.into_letters();
        assert_eq!(letters.len(), 1);
        assert_eq!(letters[0].to, ShipId(1));
        assert_eq!(letters[0].clues.len(), MAX_CLUES_PER_LETTER);
        assert_eq!(letters[0].text.chars().count(), MAX_CHARS_PER_LETTER);
    }

    #[test]
    fn outbox_error_display_is_non_empty() {
        assert!(!OutboxError::TooManyLetters.to_string().is_empty());
        assert!(!OutboxError::TooManyClues.to_string().is_empty());
        assert!(!OutboxError::TextTooLong.to_string().is_empty());
    }
}