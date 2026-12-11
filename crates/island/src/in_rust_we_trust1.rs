use islandtrait::island::{Island, IslandInit, IslandResponse, MoorResponse};
use islandtrait::types::{Clue, Params, Round, Seed, ShipId};
use std::collections::{BTreeMap, BTreeSet};

/// Fewest berths an Island of this type has.
const MIN_BERTHS: usize = 2;
/// How many different berth counts the seed can pick from (`MIN_BERTHS..MIN_BERTHS + BERTH_CHOICES`).
const BERTH_CHOICES: u64 = 2;
/// The base wait is `round_cap / WAIT_DIVISOR` rounds (5% of the game).
const WAIT_DIVISOR: u32 = 20;
/// How many extra rounds the seed can add to the base wait (`0..WAIT_SPREAD`).
const WAIT_SPREAD: u64 = 5;
/// First Island of In Rust We Trust.
///
/// Guarantees:
/// - it never lies: every Clue it answers with is its original Clue (no weakening yet);
/// - a Ship that stays moored for `total_wait` rounds always receives the full-strength
///   Clue, after which the Island has nothing more to offer it;
/// - the wait quoted to a Ship when it moors never changes during that stay;
/// - a Ship that leaves before being served loses its progress: mooring again starts a new wait;
/// - at most `berths` Ships are moored at once;
/// - `berths` and `total_wait` depend only on `IslandInit::seed` and `IslandInit::params`,
///   so copies with different seeds behave differently;
/// - it is deterministic and never panics.
#[derive(Debug)]
pub struct InRustWeTrust1 {
    // using BTree because Hashmap iterates in different order on different runs, BTree iterates in ascending order on ShipId
    /// The clue handed over by the Chart at construction.
    clue: Clue,
    /// How many Ships may be moored here at the same time (2 or 3, from the seed).
    berths: usize,
    /// Rounds a Ship must stay moored before it gets the full Clue (from seed and `round_cap`).
    total_wait: u32,
    /// Ships currently moored here.
    moored: BTreeSet<ShipId>,
    /// The current stay of each moored Ship: its quoted wait and the rounds already waited.
    stays: BTreeMap<ShipId, Stay>,
    /// Ships that already received the full-strength Clue.
    served_full: BTreeSet<ShipId>,
}

/// One uninterrupted stay of a Ship at this Island.
/// Created when the Ship moors and dropped when it leaves, so waiting progress never
/// carries over from one stay to the next.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Stay {
    /// Rounds the Ship must wait for the full Clue, fixed when it moors and never changed after.
    quote: u32,
    /// Rounds the Ship has waited so far in this stay, never more than `quote`.
    waited: u32,
}

impl Stay {
    /// Starts a stay with the given quote and no rounds waited yet.
    fn new(quote: u32) -> Self {
        Self { quote, waited: 0 }
    }
    /// Rounds still to wait for the full Clue; 0 once the quote is paid. Never panics.
    fn remaining(self) -> u32 {
        //saturating_sub() stops at 0 instead of underflowing.
        self.quote.saturating_sub(self.waited)
    }
    /// Counts one more round waited, stopping at the quote so it can never overflow.
    fn wait_one_round(&mut self) {
        if self.waited < self.quote {
            self.waited += 1;
        }
    }
}

/// Mixes `seed` into a well-spread 64-bit value using `SplitMix64` formula.
/// The same seed always gives the same value, nearby seeds give very different values.
/// Never panics: all arithmetic wraps.
fn mix(seed: Seed) -> u64 {
    let mut z = seed.wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// Number of berths for the Island built from `seed`: in `MIN_BERTHS..MIN_BERTHS + BERTH_CHOICES`. So we get 2 or 3 berths.
fn berths_from(seed: Seed) -> usize {
    let extra = usize::try_from(mix(seed) % BERTH_CHOICES).unwrap_or(0);
    MIN_BERTHS + extra
}

/// Rounds of waiting for the full Clue, for the Island built from `seed` and `params`.
/// It is `round_cap / WAIT_DIVISOR` (at least 1) plus `0..WAIT_SPREAD` rounds picked by the seed,
/// capped at half of `round_cap` (at least 1), so the result is always at least 1 and a Ship
/// can always be served within the game. Never panics.
fn total_wait_from(seed: Seed, params: &Params) -> u32 {
    //base is 5% of the game length
    let base = (params.round_cap / WAIT_DIVISOR).max(1);
    // use the high bits so the wait is not tied to the berth count, there are 0 to 4 extra rounds
    let extra = u32::try_from((mix(seed) >> 32) % WAIT_SPREAD).unwrap_or(0);
    //wait is never more than half the game, so a ship can get served in time
    let cap = (params.round_cap / 2).max(1);
    //if sum overflows, it stays at the maximum instead of panicking
    base.saturating_add(extra).min(cap)
}

impl Island for InRustWeTrust1 {
    fn new(init: IslandInit) -> Self {
        // stores clue, derives berths and wait from seed and params, starts empty sets
        Self {
            clue: init.clue,
            berths: berths_from(init.seed),
            total_wait: total_wait_from(init.seed, &init.params),
            moored: BTreeSet::new(),
            stays: BTreeMap::new(),
            served_full: BTreeSet::new(),
        }
    }

    fn moor(&mut self, ship: ShipId) {
        // add the ship to moored; a new mooring starts a new stay with the price fixed now
        // (a duplicate moor keeps the current stay and its progress)
        if self.moored.insert(ship) {
            self.stays.insert(ship, Stay::new(self.total_wait));
        }
    }

    fn can_moor(&self, ship: ShipId) -> MoorResponse {
        // Accepted if the Ship is already moored or a berth is free, else NoBerth
        // TODO: Have to decide criteria for MoorResponse::Refused.
        if self.moored.contains(&ship) || self.moored.len() < self.berths {
            MoorResponse::Accepted
        } else {
            MoorResponse::NoBerth
        }
    }

    fn is_moored(&self, ship: ShipId) -> bool {
        self.moored.contains(&ship)
    }

    fn leave_berth(&mut self, ship: ShipId) {
        // remove ship from moored and end its stay: leaving resets progress
        self.moored.remove(&ship);
        self.stays.remove(&ship);
    }

    fn ask_clue(&mut self, ship: ShipId) -> IslandResponse {
        if self.served_full.contains(&ship) {
            return IslandResponse::NothingMore;
        }
        if !self.moored.contains(&ship) {
            // The Chart should never ask for a Ship that is not moored; answer, don't panic.
            return IslandResponse::Refused;
        }
        //match remaining rounds, in practice the default 0 is never used because an unmoored ship has already been answered Refused
        match self.stays.get(&ship).map_or(0, |stay| stay.remaining()) {
            0 => {
                // TODO: Have to decide if we answer with a weakened Clue (same kind) on early visits.
                self.served_full.insert(ship);
                IslandResponse::Respond(self.clue)
            }
            n => IslandResponse::Wait(n),
        }
    }

    fn remaining_wait(&self, ship: ShipId) -> Option<u32> {
        if self.served_full.contains(&ship) {
            return None;
        }
        //get the remaining rounds to wait
        self.stays.get(&ship).map(|stay| stay.remaining())
    }

    fn has_more_to_offer(&self, ship: ShipId) -> bool {
        !self.served_full.contains(&ship)
    }

    fn round_advance(&mut self, _round: Round) {
        // every moored ship that is not served yet has waited one more round
        for (ship, stay) in &mut self.stays {
            if !self.served_full.contains(ship) {
                stay.wait_one_round();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use clue::{Axis, Bound};
    use islandtrait::island::OptionalServiceResponse;

    const CLUE: Clue = Clue::HalfPlane {
        axis: Axis::Q,
        bound: Bound::AtLeast(1),
    };

    fn island() -> InRustWeTrust1 {
        InRustWeTrust1::new(IslandInit {
            clue: CLUE,
            seed: 42,
            params: Params::default(),
        })
    }

    // A moored Ship that waits total_wait rounds gets the full Clue, then NothingMore.
    #[test]
    fn full_clue_after_waiting_then_nothing_more() {
        let mut island = island();
        let ship = ShipId(0);
        island.moor(ship);

        for round in 2..2 + island.total_wait {
            assert!(matches!(island.ask_clue(ship), IslandResponse::Wait(_)));
            island.round_advance(round);
        }

        assert_eq!(island.ask_clue(ship), IslandResponse::Respond(CLUE));
        assert!(!island.has_more_to_offer(ship));
        assert_eq!(island.ask_clue(ship), IslandResponse::NothingMore);
        assert_eq!(island.remaining_wait(ship), None);
    }

    // Once every berth is taken new Ships get `NoBerth`, and leaving frees a berth.
    #[test]
    fn berths_are_limited_and_freed_on_leave() {
        let mut island = island();
        let berths = island.berths;
        let ships: Vec<ShipId> = (0..=u8::try_from(berths).unwrap_or(u8::MAX)).map(ShipId).collect();
        for &ship in &ships[..berths] {
            island.moor(ship);
        }

        let late = ships[berths];
        assert_eq!(island.can_moor(late), MoorResponse::NoBerth);
        island.leave_berth(ships[0]);
        assert_eq!(island.can_moor(late), MoorResponse::Accepted);
    }

    // Asking can_moor does not moor the Ship.
    #[test]
    fn can_moor_does_not_change_state() {
        let island = island();
        let ship = ShipId(1);
        assert_eq!(island.can_moor(ship), MoorResponse::Accepted);
        assert!(!island.is_moored(ship));
    }

    // A Ship that is not moored is refused the Clue, and nothing panics.
    #[test]
    fn unmoored_ship_is_refused_without_panicking() {
        let mut island = island();
        assert_eq!(island.ask_clue(ShipId(3)), IslandResponse::Refused);
        island.leave_berth(ShipId(3));
        assert!(island.has_more_to_offer(ShipId(3)));
    }

    // Plays a fixed script of calls and records every observable answer.
    fn play_script(island: &mut InRustWeTrust1) -> Vec<String> {
        let (a, b, c) = (ShipId(0), ShipId(1), ShipId(2));
        let mut log = Vec::new();
        log.push(format!("{:?}", island.can_moor(a)));
        island.moor(a);
        island.moor(b);
        log.push(format!("{:?}", island.can_moor(c)));
        for round in 2..10 {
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

    // Two Islands built from the same init and given the same calls answer identically.
    #[test]
    fn same_init_and_calls_give_same_results() {
        let first = play_script(&mut island());
        let second = play_script(&mut island());
        assert_eq!(first, second);
    }

    // A Ship that leaves before being served starts the full wait again when it returns.
    #[test]
    fn leaving_resets_waiting_progress() {
        let mut island = island();
        let wait = island.total_wait;
        let ship = ShipId(0);
        island.moor(ship);
        island.round_advance(2);
        island.round_advance(3);
        assert_eq!(island.remaining_wait(ship), Some(wait - 2));

        island.leave_berth(ship);
        assert_eq!(island.remaining_wait(ship), None);

        island.moor(ship);
        assert_eq!(island.remaining_wait(ship), Some(wait));
        assert_eq!(island.ask_clue(ship), IslandResponse::Wait(wait));
    }

    // The quote fixed at mooring stays the same for the whole stay, while the wait goes down by one per round.
    #[test]
    fn quote_is_fixed_for_the_whole_stay() {
        let mut island = island();
        let wait = island.total_wait;
        let ship = ShipId(0);
        island.moor(ship);
        assert_eq!(island.stays.get(&ship), Some(&Stay::new(wait)));

        for (waited, round) in (1..=wait).zip(2..) {
            island.round_advance(round);
            let stay = island.stays.get(&ship).copied();
            assert_eq!(stay.map(|s| s.quote), Some(wait));
            assert_eq!(island.remaining_wait(ship), Some(wait - waited));
        }
    }

    // Leaving ends the stay, and a new mooring starts from zero rounds waited at the same quote.
    #[test]
    fn new_stay_starts_from_zero() {
        let mut island = island();
        let wait = island.total_wait;
        let ship = ShipId(0);
        island.moor(ship);
        for round in 2..5 {
            island.round_advance(round);
        }

        island.leave_berth(ship);
        assert!(!island.stays.contains_key(&ship));

        island.moor(ship);
        assert_eq!(island.stays.get(&ship), Some(&Stay::new(wait)));
    }

    // Rounds waited stop at the quote, however many rounds pass.
    #[test]
    fn waited_never_exceeds_quote() {
        let mut stay = Stay::new(3);
        for _ in 0..10 {
            stay.wait_one_round();
        }
        assert_eq!(stay.waited, 3);
        assert_eq!(stay.remaining(), 0);

        let mut free = Stay::new(0);
        free.wait_one_round();
        assert_eq!(free.remaining(), 0);
    }

    // Rounds that pass before a Ship moors do not shorten its wait.
    #[test]
    fn rounds_at_sea_do_not_count() {
        let mut island = island();
        let wait = island.total_wait;
        let ship = ShipId(0);
        for round in 2..20 {
            island.round_advance(round);
        }
        island.moor(ship);
        assert_eq!(island.remaining_wait(ship), Some(wait));
        assert_eq!(island.ask_clue(ship), IslandResponse::Wait(wait));
    }

    // Each Ship pays its own wait one Ship's waiting does not help another.
    #[test]
    fn each_ship_has_its_own_countdown() {
        let mut island = island();
        let wait = island.total_wait;
        let (early, late) = (ShipId(0), ShipId(1));
        island.moor(early);
        island.round_advance(2);
        island.round_advance(3);
        island.moor(late);

        assert_eq!(island.remaining_wait(early), Some(wait - 2));
        assert_eq!(island.remaining_wait(late), Some(wait));

        // the remaining wait - 2 rounds: early is done, late is still 2 rounds behind
        for round in 4..2 + wait {
            island.round_advance(round);
        }
        assert_eq!(island.ask_clue(early), IslandResponse::Respond(CLUE));
        assert_eq!(island.ask_clue(late), IslandResponse::Wait(2));
    }

    // Repeated calls to the read-only methods leave the Island's state unchanged.
    #[test]
    fn read_only_methods_do_not_change_state() {
        let mut island = island();
        island.moor(ShipId(0));
        island.round_advance(2);
        let before = format!("{island:?}");

        for _ in 0..3 {
            for ship in (0..6).map(ShipId) {
                let _ = island.can_moor(ship);
                let _ = island.is_moored(ship);
                let _ = island.remaining_wait(ship);
                let _ = island.has_more_to_offer(ship);
            }
        }

        assert_eq!(format!("{island:?}"), before);
    }

    // Unusual call orders (double moor/leave, extra rounds, Round::MAX) do not panic.
    #[test]
    fn odd_call_orders_do_not_panic() {
        let mut island = island();
        let wait = island.total_wait;
        let ship = ShipId(0);

        // Rounds with nobody moored.
        island.round_advance(2);

        // Mooring twice keeps one berth and does not reset progress.
        island.moor(ship);
        island.round_advance(3);
        island.moor(ship);
        assert_eq!(island.remaining_wait(ship), Some(wait - 1));
        assert!(island.is_moored(ship));

        // Many more rounds than needed: the countdown stops at zero.
        for round in 4..50 {
            island.round_advance(round);
        }
        assert_eq!(island.remaining_wait(ship), Some(0));
        assert_eq!(island.ask_clue(ship), IslandResponse::Respond(CLUE));
        assert_eq!(island.ask_clue(ship), IslandResponse::NothingMore);
        assert_eq!(island.ask_clue(ship), IslandResponse::NothingMore);

        // Leaving twice, and leaving a Ship that never moored.
        island.leave_berth(ship);
        island.leave_berth(ship);
        island.leave_berth(ShipId(5));
        assert!(!island.is_moored(ship));

        // Extreme round number.
        island.round_advance(Round::MAX);
    }

    // A Ship that already has the full Clue gets NothingMore when it comes back.
    #[test]
    fn served_ship_returning_gets_nothing_more() {
        let mut island = island();
        let ship = ShipId(0);
        island.moor(ship);
        for round in 2..2 + island.total_wait {
            island.round_advance(round);
        }
        assert_eq!(island.ask_clue(ship), IslandResponse::Respond(CLUE));
        island.leave_berth(ship);

        assert_eq!(island.can_moor(ship), MoorResponse::Accepted);
        island.moor(ship);
        assert_eq!(island.ask_clue(ship), IslandResponse::NothingMore);
        assert_eq!(island.remaining_wait(ship), None);
        assert!(!island.has_more_to_offer(ship));
    }

    // This Island offers neither hull repairs nor mooring history.
    #[test]
    fn optional_services_are_not_offered() {
        let mut island = island();
        let ship = ShipId(0);
        island.moor(ship);
        assert_eq!(island.repair_hull(ship), OptionalServiceResponse::NotImplemented);
        assert_eq!(island.ask_history(ship), OptionalServiceResponse::NotImplemented);
    }

    fn island_from(seed: Seed, params: Params) -> InRustWeTrust1 {
        InRustWeTrust1::new(IslandInit {
            clue: CLUE,
            seed,
            params,
        })
    }

    // With the default params the wait is 10..15 rounds and there are 2 or 3 berths.
    #[test]
    fn default_params_give_expected_ranges() {
        for seed in 0..100 {
            let island = island_from(seed, Params::default());
            assert!((10..15).contains(&island.total_wait), "seed {seed}");
            assert!((2..=3).contains(&island.berths), "seed {seed}");
        }
    }

    // The same seed and params always build the same Island.
    #[test]
    fn same_seed_gives_same_configuration() {
        for seed in [0, 1, 42, Seed::MAX] {
            let first = island_from(seed, Params::default());
            let second = island_from(seed, Params::default());
            assert_eq!(first.total_wait, second.total_wait);
            assert_eq!(first.berths, second.berths);
        }
    }

    // Different seeds give different copies: every wait and berth count is used.
    #[test]
    fn different_seeds_give_different_copies() {
        let mut waits = BTreeSet::new();
        let mut berths = BTreeSet::new();
        for seed in 0..100 {
            let island = island_from(seed, Params::default());
            waits.insert(island.total_wait);
            berths.insert(island.berths);
        }
        assert_eq!(waits.len(), 5);
        assert_eq!(berths.len(), 2);
    }

    // The wait follows `round_cap`: a longer game means a longer wait.
    #[test]
    fn wait_scales_with_round_cap() {
        let short = island_from(7, Params::default().with_round_cap(100));
        let long = island_from(7, Params::default().with_round_cap(400));
        assert_eq!(long.total_wait - short.total_wait, 400 / 20 - 100 / 20);
    }

    // Tiny and huge round caps neither panic nor give a wait of 0 or longer than half the game.
    #[test]
    fn extreme_round_caps_are_safe() {
        for cap in [0, 1, 2, 3, 10, Round::MAX] {
            for seed in [0, 1, 42, Seed::MAX] {
                let island = island_from(seed, Params::default().with_round_cap(cap));
                assert!(island.total_wait >= 1, "cap {cap}, seed {seed}");
                assert!(island.total_wait <= (cap / 2).max(1), "cap {cap}, seed {seed}");
            }
        }
    }
}
