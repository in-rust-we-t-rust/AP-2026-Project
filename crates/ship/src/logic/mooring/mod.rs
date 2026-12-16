//! Whether a moored Ship stays at its Island or leaves.
//!
//! A moored Ship asks its Island for a Clue (`AskClue`), and the Island answers with the Clue
//! (maybe weakened), asks it to wait some rounds, refuses, or says it has nothing more to give
//! (`islandtrait`). Every Island must sell its full-strength Clue in the end to a Ship that waits
//! as long as asked, but leaving the berth resets the wait (`leave_berth`), and a moored
//! Ship is easy to find, because Island positions are public.
//!
//! [`Berths`] remembers what the Island answered during the current stay, and [`choose`] turns
//! that, plus what the rest of the Ship knows, into a [`MooredChoice`]. `choose` is a pure
//! function: same situation, same choice.

// Not used by the rest of the Ship yet. Remove once the decision module uses it.
#![allow(dead_code)]

#[cfg(test)]
mod tests;

use std::collections::BTreeMap;

use clue::Clue;
use islandtrait::island::IslandResponse;
use shared::{IslandId, Round};

/// The longest wait accepted while other Islands are still unvisited is
/// `round_cap / PATIENCE_DIVISOR` rounds: a tenth of the game.
const PATIENCE_DIVISOR: Round = 10;

/// What the Island answered last during the current stay.
#[derive(Copy, Clone, PartialEq, Eq, Debug)]
pub enum Answer {
    /// Nothing asked yet since mooring.
    NotAsked,
    /// The Island asked to wait: it should answer from round `ready_at` on.
    Waiting {
        /// The round from which asking again should get a Clue.
        ready_at: Round,
    },
    /// The Island gave this Clue, which may be weakened.
    Clue(Clue),
    /// The Island gave the same Clue twice in a row without asking to wait: staying brings
    /// nothing new.
    Repeated(Clue),
    /// The Island refused, or gave an answer this Ship does not know.
    Refused,
    /// The Island has nothing more: the Ship already holds its full-strength Clue.
    NothingMore,
}

/// What a moored Ship does this round.
#[derive(Copy, Clone, PartialEq, Eq, Debug)]
pub enum MooredChoice {
    /// Ask the Island for its Clue (`Action::AskClue`).
    Ask,
    /// Stay moored and do nothing (`Action::Hold`): the wait goes on.
    Wait,
    /// Sail away. Not an action itself: the caller picks where to go, and the first `Move`
    /// leaves the berth.
    Leave,
}

/// What [`choose`] needs to know about this round. The caller fills it in from the round, the
/// `Params`, the `ClueBook` and [`Berths::answer`].
#[allow(clippy::struct_excessive_bools)]
#[derive(Copy, Clone, PartialEq, Eq, Debug)]
pub struct MooredSituation {
    /// The round being decided.
    pub round: Round,
    /// The last round of the game (`Params::round_cap`): rounds run from 1 to it.
    pub round_cap: Round,
    /// The Treasure's cell is proven (`ClueBook::treasure` is `Some`).
    pub treasure_known: bool,
    /// The Ship is in danger if it stays, e.g. it was fired on last round, or one more hit sinks it.
    pub in_danger: bool,
    /// The Ship already holds this Island's full-strength Clue (from the `ClueBook`).
    pub full_strength: bool,
    /// What the Island answered last during this stay.
    pub answer: Answer,
    /// Some other Island still has a Clue to give (`ClueBook::islands_to_visit` without this one).
    pub other_islands_left: bool,
}

/// The longest wait, in rounds, that the Ship accepts while other Islands are still unvisited:
/// a tenth of `round_cap`, but never less than 1. Never panics.
#[must_use]
pub fn patience(round_cap: Round) -> Round {
    let patience = round_cap / PATIENCE_DIVISOR;
    if patience == 0 { 1 } else { patience }
}

/// Whether to ask, wait or leave. Rules, first match wins:
///
/// 1. the Treasure is proven → [`MooredChoice::Leave`], to go and declare it
/// 2. in danger -> `Leave`: sinking loses every Clue
/// 3. the full-strength Clue is held, or the Island answered `NothingMore`, refused, or repeated
///    itself -> `Leave`
/// 4. nothing asked yet this stay -> [`MooredChoice::Ask`]
/// 5. got a Clue not known to be full strength -> `Ask` again: the next answer says whether a
///    sharper one exists
/// 6. waiting: the wait is over -> `Ask`; it ends after `round_cap` -> `Leave` (the Clue would come
///    too late, even for the ranking); more than [`patience`] rounds are left and other Islands
///    are still unvisited -> `Leave` (they may make this Clue unnecessary); otherwise
///    [`MooredChoice::Wait`].
///
/// Leaving resets the wait, and the Clues are usually all needed, so a Ship that is not in danger
/// waits unless the wait is very long. Never panics.
#[must_use]
pub fn choose(situation: &MooredSituation) -> MooredChoice {
    if situation.treasure_known || situation.in_danger || situation.full_strength {
        return MooredChoice::Leave;
    }
    match situation.answer {
        Answer::NotAsked | Answer::Clue(_) => MooredChoice::Ask,
        Answer::Refused | Answer::NothingMore | Answer::Repeated(_) => MooredChoice::Leave,
        Answer::Waiting { ready_at } => {
            if situation.round >= ready_at {
                return MooredChoice::Ask;
            }
            if ready_at > situation.round_cap {
                return MooredChoice::Leave;
            }
            let remaining = ready_at - situation.round;
            if remaining > patience(situation.round_cap) && situation.other_islands_left {
                return MooredChoice::Leave;
            }
            MooredChoice::Wait
        }
    }
}

/// What the Ship knows about its berth: the Island it is moored at, what that Island answered
/// during this stay, and the last round each Island refused it.
///
/// Guarantees:
/// - [`Berths::answer`] describes the current stay only: leaving forgets it, because the Island
///   resets the wait too;
/// - a refusal is remembered after leaving, until the same Island gives a Clue or `NothingMore`.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Berths {
    /// The Island the Ship is moored at, and its last answer during this stay.
    stay: Option<(IslandId, Answer)>,
    /// The last round each Island refused this Ship.
    refused: BTreeMap<IslandId, Round>,
}

impl Berths {
    /// No stay and no refusal yet.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Records `Event::Moored`: a new stay at `island` starts, with nothing asked yet.
    pub fn record_moored(&mut self, island: IslandId) {
        self.stay = Some((island, Answer::NotAsked));
    }

    /// Records that the Ship is no longer moored. Call it whenever the view says `moored` is
    /// `false`.
    pub fn record_left(&mut self) {
        self.stay = None;
    }

    /// Records `Event::Answered` received for `round`.
    ///
    /// An answer proves the Ship is moored at `island`, so a missed `Moored` event is made good.
    /// `Wait(n)` means the Island answers from round `round + n` on (saturating, so a huge `n`
    /// from a hostile Island cannot overflow). The same Clue twice in a row becomes
    /// [`Answer::Repeated`]. An answer this Ship does not know is treated as a refusal, but is
    /// not remembered as one. Never panics.
    pub fn record_answer(&mut self, island: IslandId, round: Round, answer: &IslandResponse) {
        let previous = match self.stay {
            Some((moored_at, previous)) if moored_at == island => previous,
            _ => Answer::NotAsked,
        };
        let recorded = match answer {
            IslandResponse::Respond(clue) => {
                self.refused.remove(&island);
                if previous == Answer::Clue(*clue) || previous == Answer::Repeated(*clue) {
                    Answer::Repeated(*clue)
                } else {
                    Answer::Clue(*clue)
                }
            }
            IslandResponse::Wait(rounds) => Answer::Waiting {
                ready_at: round.saturating_add(*rounds),
            },
            IslandResponse::NothingMore => {
                self.refused.remove(&island);
                Answer::NothingMore
            }
            IslandResponse::Refused => {
                self.refused.insert(island, round);
                Answer::Refused
            }
            _ => Answer::Refused,
        };
        self.stay = Some((island, recorded));
    }

    /// The Island the Ship is moored at, or `None` if it is not moored (as far as recorded).
    #[must_use]
    pub fn moored_at(&self) -> Option<IslandId> {
        let (island, _) = self.stay?;
        Some(island)
    }

    /// The last answer of the Island the Ship is moored at during this stay, or `None` if it is
    /// not moored.
    #[must_use]
    pub fn answer(&self) -> Option<Answer> {
        let (_, answer) = self.stay?;
        Some(answer)
    }

    /// The last round `island` refused this Ship, if it has not given anything since. The caller
    /// can use it to visit such Islands last.
    #[must_use]
    pub fn refused_at(&self, island: IslandId) -> Option<Round> {
        self.refused.get(&island).copied()
    }
}
