//! What the Ship knows about the Treasure's cell.
//!
//! [`ClueBook`] collects every Clue the Ship hears about and narrows the sea to the cells where
//! the Treasure can still be. It keeps two kinds of Clue apart:
//!
//! - Island Clues are always true (possibly weakened, which is still true). Their
//!   intersection is [`ClueBook::certain`]: the Treasure is guaranteed to be in it.
//! - Rumours come from other Ships, by letter or inherited from a sunk Ship, and may be
//!   forged. They never shrink [`ClueBook::certain`]; they only narrow [`ClueBook::likely`].
//!   A rumour that no certain cell satisfies is proven false, and its sender is a liar.

// The book is not used by the rest of the Ship yet. I will remove this once the decision module uses it.
#![allow(dead_code)]

use std::collections::{BTreeMap, BTreeSet};

use clue::Clue;
use geometry::{Cell, Map, Terrain};
use islandtrait::island::IslandResponse;
use shared::{IslandId, Round, ShipId};

/// Where a Clue that did not come from an Island came from.
#[derive(Copy, Clone, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Source {
    /// Sent in a letter by this Ship. The sender cannot be forged, the Clue can.
    Letter(ShipId),
    /// Inherited from this Ship when it was sunk. The victim may have held Clues that others
    /// forged for it, so a false inherited Clue does not prove that the victim lied.
    Inherited(ShipId),
}

/// A Clue from another Ship: it may be true, weakened, altered or invented.
#[derive(Copy, Clone, PartialEq, Eq, Debug)]
pub struct Rumour {
    /// The Clue as received.
    pub clue: Clue,
    /// Who it came from, and how.
    pub source: Source,
    /// The round in which it was sent or inherited.
    pub round: Round,
}

/// The tightest Clue received so far from one Island.
#[derive(Copy, Clone, PartialEq, Eq, Debug)]
pub struct IslandClue {
    /// The tightest version received so far. Always true of the Treasure's cell.
    pub clue: Clue,
    /// `true` once the Island answered `NothingMore` after giving `clue`: `clue` is then the
    /// Island's full-strength Clue.
    pub full_strength: bool,
}

/// Everything the Ship knows about where the Treasure is.
///
/// Guarantees, as long as every Island Clue passed to [`ClueBook::record_island`] really came
/// from an Island and every cell passed to [`ClueBook::record_wrong_declaration`] really was
/// declared wrongly:
/// - [`ClueBook::certain`] always contains the Treasure's cell;
/// - rumours never remove a cell from [`ClueBook::certain`];
/// - a Ship is listed in [`ClueBook::liars`] only if it sent a Clue that is provably false;
/// - [`ClueBook::likely`] is a subset of [`ClueBook::certain`] and is never empty unless
///   [`ClueBook::certain`] is;
/// - the result depends only on the map and on the order of the calls (deterministic).
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct ClueBook {
    /// Every Island on the map.
    islands: BTreeSet<IslandId>,
    /// The tightest Clue received from each Island.
    island_clues: BTreeMap<IslandId, IslandClue>,
    /// Clues from Ships, in the order they arrived.
    rumours: Vec<Rumour>,
    /// Ships that sent a provably false Clue by letter.
    liars: BTreeSet<ShipId>,
    /// Cells the Treasure may occupy that satisfy every Island Clue.
    certain: BTreeSet<Cell>,
}

impl ClueBook {
    /// An empty book for `map`: no Clues yet, so [`ClueBook::certain`] holds every cell where the
    /// rules allow the Treasure to lie (see [`may_hold_treasure`]). `islands` are the Islands of
    /// the map, usually `IslandChart::new(map).ids()`; duplicates are ignored.
    ///
    /// # Panics
    ///
    /// Panics if `map.radius()` exceeds `i32::MAX / 2`, as the [`Map`] methods do. Never
    /// happens for a map that honours the [`Map`] contract.
    #[must_use]
    pub fn new(map: &impl Map, islands: impl IntoIterator<Item = IslandId>) -> Self {
        //every cell where the treasure could be
        let mut certain = BTreeSet::new();
        for cell in (Cell { q: 0, r: 0 }).disc(map.radius()) {
            if may_hold_treasure(map, cell) {
                certain.insert(cell);
            }
        }
        Self {
            //list of islands to visit
            islands: islands.into_iter().collect(),
            island_clues: BTreeMap::new(),
            rumours: Vec::new(),
            liars: BTreeSet::new(),
            certain,
        }
    }

    /// Records what `island` answered to this Ship.
    ///
    /// - `Respond(clue)`: `clue` is true, so [`ClueBook::certain`] keeps only the cells where it
    ///   holds. It becomes the Island's stored Clue unless the stored one is tighter.
    /// - `NothingMore`: the stored Clue of `island` is its full-strength Clue.
    /// - Any other answer (`Wait`, `Refused`, ...) teaches nothing about the Treasure.
    ///
    /// An `island` that is not on the map is still recorded.
    pub fn record_island(&mut self, island: IslandId, answer: &IslandResponse) {
        match answer {
            IslandResponse::Respond(clue) => self.add_island_clue(island, *clue),
            IslandResponse::NothingMore => {
                if let Some(stored) = self.island_clues.get_mut(&island) {
                    stored.full_strength = true;
                }
            }
            _ => {}
        }
    }

    /// Records the Clues of a letter that `from` sent in `round`, as rumours.
    ///
    /// If one of them is provably false, `from` becomes a liar.
    pub fn record_letter(&mut self, from: ShipId, round: Round, clues: impl IntoIterator<Item = Clue>) {
        self.add_rumours(Source::Letter(from), round, clues);
    }

    /// Records the Clues inherited in `round` from the sunk Ship `from`, as rumours.
    ///
    /// They are never trusted: the victim may have held forged Clues. A false one does not make
    /// `from` a liar.
    pub fn record_inherited(&mut self, from: ShipId, round: Round, clues: impl IntoIterator<Item = Clue>) {
        self.add_rumours(Source::Inherited(from), round, clues);
    }

    /// Records that a Ship declared `cell` and the game went on: the declaration was wrong, so
    /// the Treasure is not in `cell`, and `cell` leaves [`ClueBook::certain`].
    ///
    /// Call it only for a declaration that did not end the game (an `Event::Declared` in a
    /// round result that is not followed by `GameOver`): a correct declaration ends the game, so
    /// every declaration seen while the game goes on was wrong. Called for a correct one, it
    /// would remove the Treasure's cell and break the guarantees of [`ClueBook`].
    ///
    /// A `cell` that is not in [`ClueBook::certain`] changes nothing. With a smaller
    /// [`ClueBook::certain`], rumours already received may now be proven false.
    pub fn record_wrong_declaration(&mut self, cell: Cell) {
        if self.certain.remove(&cell) {
            self.find_liars();
        }
    }

    /// Cells that satisfy every Island Clue and where the rules allow the Treasure to lie.
    ///
    /// The Treasure's cell is always in this set.
    #[must_use]
    pub fn certain(&self) -> &BTreeSet<Cell> {
        &self.certain
    }

    /// The Treasure's cell, once the Island Clues leave exactly one cell. Safe to declare.
    #[must_use]
    pub fn treasure(&self) -> Option<Cell> {
        match self.certain.len() {
            1 => self.certain.first().copied(),
            _ => None,
        }
    }

    /// [`ClueBook::certain`] narrowed further by the rumours of Ships not known to be liars.
    ///
    /// Rumours are applied in arrival order; one that would leave no cell is skipped, so the
    /// result is empty only if [`ClueBook::certain`] is. Unlike [`ClueBook::certain`], it may
    /// exclude the Treasure's cell if a rumour is false but not yet proven so.
    #[must_use]
    pub fn likely(&self) -> BTreeSet<Cell> {
        let mut cells = self.certain.clone();
        for rumour in &self.rumours {
            // Skip every letter from a Ship already caught lying.
            if let Source::Letter(sender) = rumour.source {
                if self.liars.contains(&sender) {
                    continue;
                }
            }
            // Keep only the cells where the rumour holds.
            let mut narrowed = BTreeSet::new();
            for &cell in &cells {
                if rumour.clue.holds(cell) {
                    narrowed.insert(cell);
                }
            }
            // A rumour that leaves no cell cannot be true together with the others: ignore it.
            if !narrowed.is_empty() {
                cells = narrowed;
            }
        }
        cells
    }

    /// Whether `clue` could be true given the Island Clues: `false` means it is provably false.
    ///
    /// Also `false` for every Clue if [`ClueBook::certain`] is empty.
    #[must_use]
    pub fn could_be_true(&self, clue: Clue) -> bool {
        for &cell in &self.certain {
            if clue.holds(cell) {
                // The Treasure could be here, so the Clue might be true.
                return true;
            }
        }
        // No cell where the Treasure can be satisfies it: the Clue is provably false.
        false
    }

    /// Ships that sent, by letter, a Clue that is provably false.
    #[must_use]
    pub fn liars(&self) -> &BTreeSet<ShipId> {
        &self.liars
    }

    /// Every rumour received, in arrival order.
    #[must_use]
    pub fn rumours(&self) -> &[Rumour] {
        &self.rumours
    }

    /// The tightest Clue received from each Island, by Island.
    #[must_use]
    pub fn island_clues(&self) -> &BTreeMap<IslandId, IslandClue> {
        &self.island_clues
    }

    /// Islands on the map whose full-strength Clue the Ship does not have yet, in ascending order.
    #[must_use]
    pub fn islands_to_visit(&self) -> Vec<IslandId> {
        let mut to_visit = Vec::new();
        for &id in &self.islands {
            // An Island is done once its full-strength Clue is stored.
            let done = match self.island_clues.get(&id) {
                Some(stored) => stored.full_strength,
                None => false,
            };
            if !done {
                to_visit.push(id);
            }
        }
        to_visit
    }

    /// How many Islands are known to have given their full-strength Clue (they answered
    /// `NothingMore` after their last Clue).
    ///
    /// A lower bound of what ranks Ships when nobody wins: the ranking counts every held Clue
    /// equal to one the Chart issued, also one received by letter or inherited, or one received
    /// at full strength from an Island that was never asked again. The book cannot recognise
    /// those.
    #[must_use]
    pub fn full_strength_count(&self) -> usize {
        self.island_clues.values().filter(|stored| stored.full_strength).count()
    }

    /// Applies a true `clue` from `island` and keeps the tighter of it and the stored one.
    //only record_island calls it
    fn add_island_clue(&mut self, island: IslandId, clue: Clue) {
        // The clue is true: drop every cell where it does not hold.
        self.certain.retain(|&cell| clue.holds(cell));

        // Keep the stored clue if the new one is the same (so the full-strength flag stays) or
        // looser. Otherwise (no stored clue, tighter, or not comparable) store the new one.
        let keep_stored = match self.island_clues.get(&island) {
            Some(stored) => clue == stored.clue || clue.is_weaker_than(stored.clue).unwrap_or(false),
            None => false,
        };
        if !keep_stored {
            let fresh = IslandClue {
                clue,
                full_strength: false,
            };
            self.island_clues.insert(island, fresh);
        }

        self.find_liars();
    }

    /// Stores `clues` as rumours from `source` and checks them for lies.
    fn add_rumours(&mut self, source: Source, round: Round, clues: impl IntoIterator<Item = Clue>) {
        for clue in clues {
            self.rumours.push(Rumour { clue, source, round });
        }
        self.find_liars();
    }

    /// Adds to `liars` every letter sender with a rumour that no certain cell satisfies.
    ///
    /// Does nothing while `certain` is empty: then nothing can be proven.
    fn find_liars(&mut self) {
        if self.certain.is_empty() {
            return;
        }
        for rumour in &self.rumours {
            // Only letters can make a liar: an inherited Clue may have been forged for the victim.
            if let Source::Letter(sender) = rumour.source {
                // A known liar stays a liar: skip its Clues. Checking a false Clue scans the whole
                // certain set, and a Ship flooded with invented Clues would do it for each of
                // them on every new letter.
                if self.liars.contains(&sender) {
                    continue;
                }
                if !self.could_be_true(rumour.clue) {
                    self.liars.insert(sender);
                }
            }
        }
    }
}

/// Whether the rules allow the Treasure to lie in `cell`: clear water (not a rock), not adjacent
/// to land, and neither a corner of the map nor adjacent to one.
///
/// # Panics
///
/// Panics if `map.radius()` exceeds `i32::MAX / 2`, as the [`Map`] methods do.
#[must_use]
pub fn may_hold_treasure(map: &impl Map, cell: Cell) -> bool {
    map.terrain(cell) == Some(Terrain::Clear)
        && !cell.neighbours().iter().any(|&next| map.is_land(next))
        && map.corners().iter().all(|&corner| corner.distance(cell) > 1)
}

#[cfg(test)]
mod tests;
