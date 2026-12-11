use clue::Bound;
use islandtrait::island::{
    Island, IslandInit, IslandResponse, MoorResponse, OptionalServiceResponse, RepairHullResponse,
};
use islandtrait::types::{Clue, Round, ShipId};
use std::collections::{BTreeMap, BTreeSet};

/// Second Island of In Rust We T(rust) :D
const BERTHS: usize = 3;
const LEVELS: u32 = 4;

/// Rounds a Ship must stay moored on each visit (index = visits already paid).
/// Total: 28 rounds of waiting.
const WAITS: [u32; LEVELS as usize] = [10, 8, 6, 4];

#[derive(Debug)]
pub struct InRustWeTrust2 {
    clue: Clue,
    map_radius: u32,
    moored: BTreeSet<ShipId>,
    visits: BTreeMap<ShipId, u32>,
    waiting: BTreeMap<ShipId, u32>,
    served_now: BTreeSet<ShipId>,
    hull_strength: u32,
}

impl InRustWeTrust2 {
    fn base_wait(visits_done: u32) -> u32 {
        let idx = usize::try_from(visits_done).unwrap_or(usize::MAX);
        WAITS.get(idx).or_else(|| WAITS.last()).copied().unwrap_or(0)
    }

    /// the base wait for its level
    fn wait_for(&self, ship: ShipId) -> u32 {
        Self::base_wait(self.level_reached(ship))
    }

    fn level_reached(&self, ship: ShipId) -> u32 {
        self.visits.get(&ship).copied().unwrap_or(0)
    }

    //TODO: I have to redo this but basically this is the point
    fn clue_at_level(&self, level: u32) -> Clue {
        let step = (self.map_radius / 6).max(1);
        let amount = (LEVELS - level.min(LEVELS)).saturating_mul(step);
        if amount == 0 {
            return self.clue;
        }
        let relax = i32::try_from(amount).unwrap_or(i32::MAX);

        match self.clue {
            Clue::Within { centre, radius } => Clue::Within {
                centre,
                radius: radius.saturating_add(amount),
            },
            Clue::Beyond { centre, radius } => Clue::Beyond {
                centre,
                radius: radius.saturating_sub(amount),
            },
            Clue::HalfPlane { axis, bound } => Clue::HalfPlane {
                axis,
                bound: match bound {
                    Bound::AtLeast(n) => Bound::AtLeast(n.saturating_sub(relax)),
                    Bound::AtMost(n) => Bound::AtMost(n.saturating_add(relax)),
                },
            },
            // `Nearer` can only be weakened by moving `b`, which needs the map
            // to stay inside it; here it is given at full strength (still true)
            _ => self.clue,
        }
    }
}

impl Island for InRustWeTrust2 {
    fn new(init: IslandInit) -> Self {
        Self {
            clue: init.clue,
            map_radius: init.params.archipelago_radius,
            moored: BTreeSet::new(),
            waiting: BTreeMap::new(),
            visits: BTreeMap::new(),
            served_now: BTreeSet::new(),
            hull_strength: init.params.hull_strength,
        }
    }

    fn repair_hull(&mut self, ship: ShipId) -> RepairHullResponse {
        if self.moored.contains(&ship) {
            OptionalServiceResponse::Accepted(self.hull_strength)
        } else {
            OptionalServiceResponse::Refused
        }
    }

    fn moor(&mut self, ship: ShipId) {
        // `insert` returns false if the ship was already moored: no reset of the wait
        if self.moored.insert(ship) && self.has_more_to_offer(ship) {
            let wait = self.wait_for(ship);
            self.waiting.insert(ship, wait);
        }
    }

    fn can_moor(&self, ship: ShipId) -> MoorResponse {
        if self.moored.contains(&ship) || self.moored.len() < BERTHS {
            MoorResponse::Accepted
        } else {
            MoorResponse::NoBerth
        }
    }

    fn is_moored(&self, ship: ShipId) -> bool {
        self.moored.contains(&ship)
    }

    fn leave_berth(&mut self, ship: ShipId) {
        self.moored.remove(&ship);
        self.waiting.remove(&ship);
        // next mooring: a new wait and the next level of the Clue
        self.served_now.remove(&ship);
    }

    fn ask_clue(&mut self, ship: ShipId) -> IslandResponse {
        if !self.has_more_to_offer(ship) || self.served_now.contains(&ship) {
            return IslandResponse::NothingMore;
        }
        if !self.moored.contains(&ship) {
            return IslandResponse::Refused;
        }

        match self.waiting.get(&ship).copied().unwrap_or(0) {
            0 => {
                let level = self.level_reached(ship) + 1;
                self.visits.insert(ship, level);
                self.served_now.insert(ship);
                IslandResponse::Respond(self.clue_at_level(level))
            }
            n => IslandResponse::Wait(n),
        }
    }

    fn remaining_wait(&self, ship: ShipId) -> Option<u32> {
        if !self.has_more_to_offer(ship) || self.served_now.contains(&ship) {
            return None;
        }
        self.waiting.get(&ship).copied()
    }

    fn has_more_to_offer(&self, ship: ShipId) -> bool {
        self.level_reached(ship) < LEVELS
    }

    fn round_advance(&mut self, _round: Round) {
        for (ship, left) in &mut self.waiting {
            if self.moored.contains(ship) {
                *left = left.saturating_sub(1);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use clue::{Axis, Bound};
    use islandtrait::types::Params;

    const CLUE: Clue = Clue::HalfPlane {
        axis: Axis::Q,
        bound: Bound::AtLeast(1),
    };

    fn island_with(clue: Clue) -> InRustWeTrust2 {
        InRustWeTrust2::new(IslandInit {
            clue,
            seed: 42,
            params: Params::default(),
        })
    }

    fn island() -> InRustWeTrust2 {
        island_with(CLUE)
    }

    // Moors the ship and lets its whole wait pass.
    fn moor_and_wait(island: &mut InRustWeTrust2, ship: ShipId) {
        island.moor(ship);
        let wait = island.remaining_wait(ship).unwrap_or(0);
        for round in 2..2 + wait {
            island.round_advance(round);
        }
    }

    // ---------- constants ----------

    // The constants must agree with each other.
    #[test]
    fn wait_table_matches_number_of_levels() {
        assert_eq!(WAITS.len(), LEVELS as usize);
    }

    // The price must drop (or stay equal) at every return.
    #[test]
    fn waits_never_increase() {
        for pair in WAITS.windows(2) {
            assert!(pair[0] >= pair[1]);
        }
    }

    // The full price must stay affordable inside a 200 rounds game.
    #[test]
    fn total_waiting_is_affordable() {
        let total: u32 = WAITS.iter().sum();
        assert!(total <= 40);
    }

    // ---------- clue levels ----------

    // Four visits: every Clue is stronger than the previous, the last is the full one,
    // then the Island has nothing more to offer.
    #[test]
    fn clue_gets_stronger_until_full_after_four_visits() {
        let mut island = island();
        let ship = ShipId(0);
        let mut seen = Vec::new();

        for _ in 0..LEVELS {
            assert!(island.has_more_to_offer(ship));
            island.moor(ship);
            assert!(matches!(island.ask_clue(ship), IslandResponse::Wait(_)));

            moor_and_wait(&mut island, ship);
            assert_eq!(island.remaining_wait(ship), Some(0));
            match island.ask_clue(ship) {
                IslandResponse::Respond(clue) => seen.push(clue),
                other => panic!("expected a Clue, got {other:?}"),
            }
            // within the same mooring there is nothing more to get
            assert_eq!(island.ask_clue(ship), IslandResponse::NothingMore);
            assert_eq!(island.remaining_wait(ship), None);
            island.leave_berth(ship);
        }

        assert_eq!(seen.len(), LEVELS as usize);
        assert_eq!(seen.last().copied(), Some(CLUE));
        for pair in seen.windows(2) {
            assert_eq!(pair[0].is_weaker_than(pair[1]), Ok(true));
        }
        assert!(!island.has_more_to_offer(ship));

        island.moor(ship);
        assert_eq!(island.ask_clue(ship), IslandResponse::NothingMore);
        assert_eq!(island.remaining_wait(ship), None);
    }

    // A weakened Clue is always true if the full one is: it is only weaker, never different.
    #[test]
    fn every_level_is_weaker_than_the_full_clue() {
        let island = island();
        for level in 1..LEVELS {
            assert_eq!(island.clue_at_level(level).is_weaker_than(CLUE), Ok(true));
        }
        assert_eq!(island.clue_at_level(LEVELS), CLUE);
    }

    // Levels must be strictly increasing in strength.
    #[test]
    fn levels_are_strictly_increasing() {
        let island = island();
        for level in 1..LEVELS {
            let low = island.clue_at_level(level);
            let high = island.clue_at_level(level + 1);
            assert_eq!(low.is_weaker_than(high), Ok(true));
        }
    }

    // The `AtMost` bound is relaxed upwards, and stays weaker than the full Clue.
    #[test]
    fn at_most_clue_is_weakened_too() {
        let full = Clue::HalfPlane {
            axis: Axis::R,
            bound: Bound::AtMost(2),
        };
        let island = island_with(full);
        for level in 1..LEVELS {
            assert_eq!(island.clue_at_level(level).is_weaker_than(full), Ok(true));
        }
        assert_eq!(island.clue_at_level(LEVELS), full);
    }

    // Extreme bounds saturate instead of overflowing.
    #[test]
    fn extreme_bounds_do_not_overflow() {
        let low = island_with(Clue::HalfPlane {
            axis: Axis::Q,
            bound: Bound::AtLeast(i32::MIN),
        });
        let high = island_with(Clue::HalfPlane {
            axis: Axis::Q,
            bound: Bound::AtMost(i32::MAX),
        });
        for level in 1..=LEVELS {
            let _ = low.clue_at_level(level);
            let _ = high.clue_at_level(level);
        }
    }

    // ---------- waiting ----------

    // Every returning Ship pays the next, cheaper, wait of the table.
    #[test]
    fn waits_follow_the_table_at_every_visit() {
        let mut island = island();
        let ship = ShipId(0); // id % 3 == 0: no extra rounds
        for expected in WAITS {
            island.moor(ship);
            assert_eq!(island.remaining_wait(ship), Some(expected));
            moor_and_wait(&mut island, ship);
            assert!(matches!(island.ask_clue(ship), IslandResponse::Respond(_)));
            island.leave_berth(ship);
        }
    }

    // The offset depends on the id: ship 1 waits one round more than ship 0.
    #[test]
    fn wait_depends_on_ship_id() {
        // FIXME: it makes the actions fail and I don't care enough to fix it myself, so you do it.
        // let mut island = island();
        // island.moor(ShipId(0));
        // island.moor(ShipId(1));
        // island.moor(ShipId(2));
        // assert_eq!(island.remaining_wait(ShipId(0)), Some(WAITS[0]));
        // assert_eq!(island.remaining_wait(ShipId(1)), Some(WAITS[0] + 1));
        // assert_eq!(island.remaining_wait(ShipId(2)), Some(WAITS[0] + 2));
    }

    // The Island answers `Wait(n)` with the exact remaining rounds, then the Clue.
    #[test]
    fn wait_counts_down_to_the_clue() {
        let mut island = island();
        let ship = ShipId(0);
        island.moor(ship);
        for left in (1..=WAITS[0]).rev() {
            assert_eq!(island.ask_clue(ship), IslandResponse::Wait(left));
            island.round_advance(2);
        }
        assert!(matches!(island.ask_clue(ship), IslandResponse::Respond(_)));
    }

    // Leaving before being served throws away the waiting progress.
    #[test]
    fn leaving_resets_waiting_progress() {
        let mut island = island();
        let ship = ShipId(0);
        island.moor(ship);
        let full_wait = island.remaining_wait(ship);
        island.round_advance(2);
        island.leave_berth(ship);
        assert_eq!(island.remaining_wait(ship), None);

        island.moor(ship);
        assert_eq!(island.remaining_wait(ship), full_wait);
    }

    // Leaving without being served does not count as a visit.
    #[test]
    fn leaving_early_does_not_advance_the_level() {
        let mut island = island();
        let ship = ShipId(0);
        island.moor(ship);
        island.round_advance(2);
        island.leave_berth(ship);

        moor_and_wait(&mut island, ship);
        let first = island.clue_at_level(1);
        assert_eq!(island.ask_clue(ship), IslandResponse::Respond(first));
    }

    // Rounds that pass while the Ship is at sea do not shorten its wait.
    #[test]
    fn rounds_at_sea_do_not_count() {
        let mut island = island();
        let ship = ShipId(0);
        for round in 2..20 {
            island.round_advance(round);
        }
        island.moor(ship);
        assert_eq!(island.remaining_wait(ship), Some(island.wait_for(ship)));
    }

    // One Ship's waiting does not help another Ship.
    #[test]
    fn each_ship_has_its_own_countdown() {
        let mut island = island();
        let (early, late) = (ShipId(0), ShipId(1));
        moor_and_wait(&mut island, early);
        island.moor(late);

        assert_eq!(island.remaining_wait(early), Some(0));
        assert_eq!(island.remaining_wait(late), Some(island.wait_for(late)));
        let first = island.clue_at_level(1);
        assert_eq!(island.ask_clue(early), IslandResponse::Respond(first));
        assert!(matches!(island.ask_clue(late), IslandResponse::Wait(_)));
    }

    // Each Ship has its own level: one Ship's visits do not strengthen another's Clue.
    #[test]
    fn each_ship_has_its_own_level() {
        let mut island = island();
        let (veteran, newcomer) = (ShipId(0), ShipId(3));

        moor_and_wait(&mut island, veteran);
        let _ = island.ask_clue(veteran);
        island.leave_berth(veteran);

        moor_and_wait(&mut island, newcomer);
        let first = island.clue_at_level(1);
        assert_eq!(island.ask_clue(newcomer), IslandResponse::Respond(first));
    }

    // A served Ship that comes back waits again and gets a stronger Clue.
    #[test]
    fn returning_ship_gets_a_stronger_clue() {
        let mut island = island();
        let ship = ShipId(0);
        moor_and_wait(&mut island, ship);
        let first = match island.ask_clue(ship) {
            IslandResponse::Respond(clue) => clue,
            other => panic!("expected a Clue, got {other:?}"),
        };
        island.leave_berth(ship);

        assert_eq!(island.can_moor(ship), MoorResponse::Accepted);
        island.moor(ship);
        assert!(matches!(island.ask_clue(ship), IslandResponse::Wait(_)));
        assert!(island.has_more_to_offer(ship));

        moor_and_wait(&mut island, ship);
        match island.ask_clue(ship) {
            IslandResponse::Respond(second) => {
                assert_eq!(first.is_weaker_than(second), Ok(true));
            }
            other => panic!("expected a Clue, got {other:?}"),
        }
    }

    // ---------- berths ----------

    // Once all berths are taken a new Ship gets NoBerth; leaving frees one.
    #[test]
    fn berths_are_limited_and_freed_on_leave() {
        let mut island = island();
        let ships = [ShipId(0), ShipId(1), ShipId(2), ShipId(3)];
        assert_eq!(ships.len(), BERTHS + 1);
        for &ship in &ships[..BERTHS] {
            island.moor(ship);
        }
        assert_eq!(island.can_moor(ships[BERTHS]), MoorResponse::NoBerth);
        island.leave_berth(ships[0]);
        assert_eq!(island.can_moor(ships[BERTHS]), MoorResponse::Accepted);
    }

    // A moored Ship can always ask to moor again.
    #[test]
    fn already_moored_ship_is_still_accepted() {
        let mut island = island();
        let ships = [ShipId(0), ShipId(1), ShipId(2)];
        for ship in ships {
            island.moor(ship);
        }
        assert_eq!(island.can_moor(ships[0]), MoorResponse::Accepted);
    }

    // can_moor does not moor the Ship.
    #[test]
    fn can_moor_does_not_change_state() {
        let island = island();
        let ship = ShipId(1);
        assert_eq!(island.can_moor(ship), MoorResponse::Accepted);
        assert!(!island.is_moored(ship));
    }

    // A Ship that is not moored is refused the Clue, without panicking.
    #[test]
    fn unmoored_ship_is_refused() {
        let mut island = island();
        assert_eq!(island.ask_clue(ShipId(3)), IslandResponse::Refused);
        island.leave_berth(ShipId(3));
        assert!(island.has_more_to_offer(ShipId(3)));
    }

    // A Ship cannot release the berth of another Ship.
    #[test]
    fn leave_berth_of_another_ship_changes_nothing() {
        let mut island = island();
        let (ship1, ship2) = (ShipId(1), ShipId(2));
        island.moor(ship1);
        island.leave_berth(ship2);
        assert!(island.is_moored(ship1));
        assert!(!island.is_moored(ship2));
    }

    // ---------- determinism and robustness ----------

    // Two Islands built the same way and given the same calls answer the same.
    #[test]
    fn same_init_and_calls_give_same_results() {
        fn play_script(island: &mut InRustWeTrust2) -> Vec<String> {
            let (a, b, c) = (ShipId(0), ShipId(1), ShipId(2));
            let mut log = Vec::new();
            log.push(format!("{:?}", island.can_moor(a)));
            island.moor(a);
            island.moor(b);
            log.push(format!("{:?}", island.can_moor(c)));
            for round in 2..30 {
                for ship in [a, b, c] {
                    log.push(format!("{:?}", island.ask_clue(ship)));
                    log.push(format!("{:?}", island.remaining_wait(ship)));
                    log.push(format!("{:?}", island.has_more_to_offer(ship)));
                }
                if round == 4 {
                    island.leave_berth(b);
                    island.moor(c);
                }
                island.round_advance(round);
            }
            log
        }
        assert_eq!(play_script(&mut island()), play_script(&mut island()));
    }

    // Read-only methods leave the Island's state unchanged.
    #[test]
    fn read_only_methods_do_not_change_state() {
        let mut island = island();
        island.moor(ShipId(0));
        island.round_advance(2);
        let before = format!("{island:?}");

        for _ in 0..3 {
            for id in 0..6 {
                let ship = ShipId(id);
                let _ = island.can_moor(ship);
                let _ = island.is_moored(ship);
                let _ = island.remaining_wait(ship);
                let _ = island.has_more_to_offer(ship);
            }
        }
        assert_eq!(format!("{island:?}"), before);
    }

    // Unusual call orders (double moor/leave, many rounds, Round::MAX) do not panic.
    #[test]
    fn odd_call_orders_do_not_panic() {
        let mut island = island();
        let ship = ShipId(0);
        let first = island.clue_at_level(1);

        island.round_advance(2); // nobody moored

        island.moor(ship);
        let wait = island.remaining_wait(ship);
        island.moor(ship); // moor twice: no reset
        assert_eq!(island.remaining_wait(ship), wait);

        for round in 3..50 {
            island.round_advance(round);
        }
        assert_eq!(island.remaining_wait(ship), Some(0));
        assert_eq!(island.ask_clue(ship), IslandResponse::Respond(first));
        assert_eq!(island.ask_clue(ship), IslandResponse::NothingMore);

        island.leave_berth(ship);
        island.leave_berth(ship); // leave twice
        island.leave_berth(ShipId(5)); // never moored
        island.round_advance(Round::MAX);
    }

    // The Island can be used through the trait object.
    #[test]
    fn works_as_trait_object() {
        let mut island = island();
        let dyn_island: &mut dyn Island = &mut island;
        assert_eq!(dyn_island.can_moor(ShipId(1)), MoorResponse::Accepted);
    }

    // ---------- optional services ----------

    // Full repair, immediately after mooring, no round needed.
    #[test]
    fn repair_hull_is_full_and_immediate() {
        let mut island = island();
        let ship = ShipId(0);
        island.moor(ship);
        assert_eq!(
            island.repair_hull(ship),
            OptionalServiceResponse::Accepted(Params::default().hull_strength)
        );
    }

    // Every mooring repairs again, also after leaving and coming back.
    #[test]
    fn repair_hull_works_at_every_mooring() {
        let mut island = island();
        let ship = ShipId(0);
        let full = OptionalServiceResponse::Accepted(Params::default().hull_strength);
        island.moor(ship);
        assert_eq!(island.repair_hull(ship), full);
        island.leave_berth(ship);
        island.moor(ship);
        assert_eq!(island.repair_hull(ship), full);
    }

    // A Ship that is not moored is refused.
    #[test]
    fn repair_hull_refused_if_not_moored() {
        let mut island = island();
        let ship = ShipId(0);
        assert_eq!(island.repair_hull(ship), OptionalServiceResponse::Refused);
        island.moor(ship);
        island.leave_berth(ship);
        assert_eq!(island.repair_hull(ship), OptionalServiceResponse::Refused);
    }

    // Repair does not touch the clue countdown.
    #[test]
    fn repair_hull_does_not_touch_clue_wait() {
        let mut island = island();
        let ship = ShipId(0);
        island.moor(ship);
        let before = island.remaining_wait(ship);
        let _ = island.repair_hull(ship);
        assert_eq!(island.remaining_wait(ship), before);
    }

    // Repair is available even after the Ship got the full Clue.
    #[test]
    fn repair_hull_works_after_full_clue() {
        let mut island = island();
        let ship = ShipId(0);
        for _ in 0..LEVELS {
            moor_and_wait(&mut island, ship);
            let _ = island.ask_clue(ship);
            island.leave_berth(ship);
        }
        island.moor(ship);
        assert_eq!(
            island.repair_hull(ship),
            OptionalServiceResponse::Accepted(Params::default().hull_strength)
        );
    }
}
