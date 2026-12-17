//! Whether to start declaring before the Treasure is proven, and on which cells.
//! A wrong guess also tells every rival that the Treasure is near this Ship. That rules out the cell for
//! everyone, which the `ClueBook` records with `record_wrong_declaration`.
//! Waiting until `ClueBook::treasure` is `Some` is always safe, but it can be slow
//! [`choose`] compares the two costs, in rounds, and [`hunt_goals`] gives the
//! cells to sail to, in the form `route_to_nearest` takes. `choose` is a pure function: same
//! situation, same choice.

// Not used by the rest of the Ship yet. Remove once the decision module uses it.
#![allow(dead_code)]

#[cfg(test)]
mod tests;

use geometry::Cell;
use shared::Round;

use crate::knowledge::clues::ClueBook;

/// What the Ship does about the Treasure this round.
#[derive(Copy, Clone, PartialEq, Eq, Debug)]
pub enum DeclareChoice {
    /// It stands on a candidate cell and the hunt is worth it: `Action::Declare`.
    Declare,
    /// The hunt is worth it but the Ship is not on a candidate: sail towards the nearest of
    /// [`hunt_goals`], following the route that gave [`DeclareSituation::to_candidate`].
    Hunt,
    /// Not worth it yet: get another Island Clue (or do whatever else the brain decides).
    GetClue,
}

/// What [`choose`] needs to know about this round. The caller fills it in from the round, the
/// `Params`, the `ClueBook` and the routes it computed.
#[derive(Copy, Clone, PartialEq, Eq, Debug)]
pub struct DeclareSituation {
    /// The round being decided.
    pub round: Round,
    /// The last round of the game (`Params::round_cap`): rounds run from 1 to it.
    pub round_cap: Round,
    /// How many cells may still hold the Treasure: `ClueBook::certain().len()`.
    pub candidates: usize,
    /// Rounds until the Ship can act standing on the nearest of [`hunt_goals`]: the route's
    /// `arrival - round`, 0 if it already stands on one. `None` if none can be reached.
    pub to_candidate: Option<Round>,
    /// Rounds until the next Island Clue would be in hand: the rounds to reach the nearest
    /// anchorage of an Island in `ClueBook::islands_to_visit`, plus one to ask, plus any wait
    /// already known. `None` if no Island has a Clue left to give or none can be reached.
    pub to_clue: Option<Round>,
    /// A rival was last seen nearer to the candidate cells than this Ship: a wrong guess would
    /// lead it there.
    pub rival_closer: bool,
}

/// Expected rounds to find the Treasure by trying `candidates` cells, starting `to_candidate`
/// rounds away from the nearest one.
/// Each try after the first costs a move to the next cell and a declaration, about two rounds,
/// and on average half the cells are tried before the right one, so the hunt takes about
/// `to_candidate + candidates` rounds. Saturates at `Round::MAX` instead of overflowing. Never
/// panics.
#[must_use]
pub fn hunt_rounds(to_candidate: Round, candidates: usize) -> Round {
    let tries = Round::try_from(candidates).unwrap_or(Round::MAX);
    to_candidate.saturating_add(tries)
}

/// Whether to declare, sail to a candidate, or get another Clue. The hunt is worth it when:
/// 1. no candidate is left or none can be reached -> never: [`DeclareChoice::GetClue`]
/// 2. only one candidate is left (the Treasure is proven) -> always
/// 3. no Clue can be had in time: none left, none reachable, or it would only come in the last
///    round or later -> always
/// 4. a rival is nearer to the candidates -> not yet: a wrong guess would lead it there
/// 5. otherwise -> if [`hunt_rounds`] is at most `to_clue`
///
/// When the hunt is worth it, the choice is [`DeclareChoice::Declare`] if the Ship already stands
/// on a candidate (`to_candidate == Some(0)`), else [`DeclareChoice::Hunt`].
/// Never panics.
#[must_use]
pub fn choose(situation: &DeclareSituation) -> DeclareChoice {
    let Some(to_candidate) = situation.to_candidate else {
        return DeclareChoice::GetClue;
    };
    if situation.candidates == 0 {
        return DeclareChoice::GetClue;
    }
    if !worth_hunting(situation, to_candidate) {
        return DeclareChoice::GetClue;
    }
    if to_candidate == 0 {
        DeclareChoice::Declare
    } else {
        DeclareChoice::Hunt
    }
}

/// Rules 2 to 5 of [`choose`], for a situation with a reachable candidate.
fn worth_hunting(situation: &DeclareSituation, to_candidate: Round) -> bool {
    if situation.candidates == 1 {
        return true;
    }
    let rounds_left = situation.round_cap.saturating_sub(situation.round);
    let Some(to_clue) = situation.to_clue else {
        return true;
    };
    if to_clue >= rounds_left {
        return true;
    }
    if situation.rival_closer {
        return false;
    }
    hunt_rounds(to_candidate, situation.candidates) <= to_clue
}

/// The cells to try, for the `goals` of `route_to_nearest`: the candidates that the rumours of
/// Ships not caught lying agree with (`ClueBook::likely`), in ascending order.
/// Every cell returned is in `ClueBook::certain`, and the list is empty only if `certain` is.
/// Each wrong declaration removes a cell from `certain`; once the cells the rumours pointed to
/// are all ruled out, `likely` skips the rumours that would leave nothing, so the list falls back
/// to the rest of `certain` by itself. Never panics.
#[must_use]
pub fn hunt_goals(book: &ClueBook) -> Vec<Cell> {
    let mut goals = Vec::new();
    for cell in book.likely() {
        goals.push(cell);
    }
    goals
}
