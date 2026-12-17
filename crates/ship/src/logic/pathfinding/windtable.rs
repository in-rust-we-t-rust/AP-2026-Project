///Precomputed wind table with direction for all the rounds in the game
use geometry::Direction;
use shared::{Round, Seed};
use wind::wind_at;

/// Most rounds the table caches, whatever the round cap says.
pub const MAX_CACHED_ROUNDS: Round = 200;

/// The wind of every round of the game, computed once.
#[derive(Clone, Debug)]
pub struct WindTable {
    seed: Seed,
    /// `directions[r]` is the wind of round `r`; slot 0 is round 0.
    pub directions: Vec<Direction>,
}

impl WindTable {
    /// Caches the wind of rounds `0..=min(round_cap, MAX_CACHED_ROUNDS)`.
    ///
    /// `round_cap = 0` is valid and caches round 0 only.
    #[must_use]
    pub fn new(seed: Seed, round_cap: Round) -> Self {
        let last = round_cap.min(MAX_CACHED_ROUNDS);
        let directions = (0..=last).map(|round| wind_at(seed, round)).collect();
        Self { seed, directions }
    }
    /// The weather seed the table was built from.
    #[must_use]
    pub fn seed(&self) -> Seed {
        self.seed
    }

    /// The last round answered from the cache; later rounds are recomputed.
    #[cfg(test)]
    #[must_use]
    pub fn last_cached_round(&self) -> Round {
        // The table always holds round 0, so `len() >= 1`.
        Round::try_from(self.directions.len().saturating_sub(1)).unwrap_or(Round::MAX)
    }

    /// The wind of `round`: a lookup inside the cache, `wind::wind_at` past it.
    ///
    /// Always equals `wind::wind_at(self.seed(), round)`. Never panics.
    #[must_use]
    pub fn at(&self, round: Round) -> Direction {
        usize::try_from(round)
            .ok()
            .and_then(|index| self.directions.get(index).copied())
            .unwrap_or_else(|| wind_at(self.seed(), round))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SEED: Seed = 42;

    #[test]
    fn matches_wind_at_inside_and_past_the_cap() {
        let cap = 200;
        let table = WindTable::new(SEED, cap);
        for r in 0..=cap + 100 {
            assert_eq!(table.at(r), wind_at(SEED, r), "round {r}");
        }
    }

    #[test]
    fn zero_cap_is_valid() {
        let table = WindTable::new(SEED, 0);
        assert_eq!(table.at(0), wind_at(SEED, 0));
        assert_eq!(table.at(5), wind_at(SEED, 5));
    }

    #[test]
    fn huge_cap_is_clamped() {
        let table = WindTable::new(SEED, Round::MAX);
        assert_eq!(table.last_cached_round(), MAX_CACHED_ROUNDS);
    }
}
