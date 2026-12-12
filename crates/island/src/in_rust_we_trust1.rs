use islandtrait::island::{Island, IslandInit, IslandResponse, MoorResponse};
use islandtrait::island::{OptionalServiceResponse, RepairHullResponse};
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
/// Clue levels within one stay: level 0 is "wait", levels `1..LEVELS` are weakened Clues
/// getting stronger, and level `LEVELS` is the full-strength Clue.
const LEVELS: u32 = 4;
/// Hull points granted by a repair, at most once per stay.
const REPAIR_POINTS: u32 = 1;
/// First Island of In Rust We Trust.
///
/// Guarantees:
/// - it never lies: every Clue it answers with is its original Clue or a weakening of it of the
///   same kind, so every cell that satisfies the original also satisfies the answer;
/// - pay as you go: during one stay, the longer a Ship waits, the stronger the Clue it gets
///   (never weaker than an earlier answer in the same stay); `Nearer` Clues are never weakened,
///   so for them the Ship waits for the full Clue;
/// - a `Wait(n)` answer means a better answer after `n` more rounds moored; within a stay the
///   `n` only go down;
/// - a Ship that stays moored for `total_wait` rounds always receives the full-strength
///   Clue, after which the Island has nothing more to offer it;
/// - the wait quoted to a Ship when it moors never changes during that stay;
/// - a Ship that leaves before being served loses its progress: mooring again starts a new wait;
/// - it repairs a moored Ship's hull by `REPAIR_POINTS` at most once per stay (whether the
///   Chart offers the repair once after mooring or every round) and refuses otherwise, so it
///   never harms a Ship;
/// - at most `berths` Ships are moored at once;
/// - a Ship that already received the full Clue may moor again only if a berth stays free for
///   the others after it (otherwise `Refused`), so served Ships never take the last berth from a
///   Ship that still needs the Clue;
/// - it tells a Ship the rounds in which the other Ships moored here (never the asking Ship's own
///   visits): each list is in strictly ascending order and lists only real moorings;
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
    /// Radius of the archipelago (`Params::archipelago_radius`), needed to weaken the Clue.
    map_radius: u32,
    /// Ships currently moored here.
    moored: BTreeSet<ShipId>,
    /// The current stay of each moored Ship: its quoted wait, the rounds already waited and
    /// whether it was repaired.
    stays: BTreeMap<ShipId, Stay>,
    /// Ships that already received the full-strength Clue.
    served_full: BTreeSet<ShipId>,
    /// The current round: 1 at the start, then the value of the last `round_advance`.
    round: Round,
    /// For every Ship that ever moored here, the rounds in which it moored, ascending.
    history: BTreeMap<ShipId, Vec<Round>>,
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
    /// Whether the Ship's hull was already repaired during this stay.
    repaired: bool,
}

impl Stay {
    /// Starts a stay with the given quote, no rounds waited yet and no repair given yet.
    fn new(quote: u32) -> Self {
        Self {
            quote,
            waited: 0,
            repaired: false,
        }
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
    /// Clue level reached so far: `waited * LEVELS / quote`, from 0 (nothing yet) to `LEVELS`
    /// (full Clue, reached exactly when the quote is paid). Never panics, even for quote 0.
    // it turns rounds waited into a level from 0 to 4
    fn level(self) -> u32 {
        if self.waited >= self.quote {
            return LEVELS;
        }
        // u64 so the product cannot overflow; waited < quote here, so quote > 0 and the result < LEVELS
        let level = u64::from(self.waited) * u64::from(LEVELS) / u64::from(self.quote);
        u32::try_from(level).unwrap_or(LEVELS)
    }
    /// Rounds still to wait to reach clue `level`; 0 if already reached. Never panics.
    fn rounds_to_level(self, level: u32) -> u32 {
        // smallest w with w * LEVELS / quote >= level is ceil(level * quote / LEVELS)
        let needed = (u64::from(level) * u64::from(self.quote)).div_ceil(u64::from(LEVELS));
        u32::try_from(needed).unwrap_or(u32::MAX).saturating_sub(self.waited)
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

impl InRustWeTrust1 {
    /// The Clue given at partial `level` (`1..LEVELS`): the original weakened by
    /// `(LEVELS - level) * step`, with `step = map_radius / LEVELS` (at least 1), so a higher
    /// level gives a stronger (or, when weakening saturates, equal) Clue.
    /// Always the same kind as the original and never stronger than it; if weakening fails,
    /// the original itself. Never panics.
    //how much it weakens, level 1 weakens 3 steps, level 2 two steps, level 3 one step. So each level is stronger than the one before.
    fn weakened(&self, level: u32) -> Clue {
        //It scales with the map. So it stays meaningful instead of being trivially small. Minimum 1 so even with a small map there's some weakening
        let step = (self.map_radius / LEVELS).max(1);
        let times = LEVELS.saturating_sub(level).saturating_mul(step);
        // the error value is never inspected, so this works whatever error type weaken returns
        self.clue.weaken(self.map_radius, times).unwrap_or(self.clue)
    }
}
impl Island for InRustWeTrust1 {
    fn new(init: IslandInit) -> Self {
        // stores clue, derives berths and wait from seed and params, starts empty sets
        Self {
            clue: init.clue,
            berths: berths_from(init.seed),
            total_wait: total_wait_from(init.seed, &init.params),
            map_radius: init.params.archipelago_radius,
            moored: BTreeSet::new(),
            stays: BTreeMap::new(),
            served_full: BTreeSet::new(),
            // rounds are numbered from 1, and the first round_advance call is round 2
            round: 1,
            history: BTreeMap::new(),
        }
    }

    fn moor(&mut self, ship: ShipId) {
        // add the ship to moored; a new mooring starts a new stay with the price fixed now
        // (a duplicate moor keeps the current stay and its progress)
        if self.moored.insert(ship) {
            self.stays.insert(ship, Stay::new(self.total_wait));
            // remember the visit, keeping the list strictly ascending: a second visit in the same
            // round adds nothing, and so does a round older than the last one
            let visits = self.history.entry(ship).or_default();
            let is_newer = match visits.last() {
                Some(&last) => self.round > last, //only a later round is added
                None => true, //first visit, always add
            };
            if is_newer {
                visits.push(self.round);
            }
        }
    }

    fn can_moor(&self, ship: ShipId) -> MoorResponse {
        // already moored: nothing changes
        if self.moored.contains(&ship) {
            return MoorResponse::Accepted;
        }
        // every berth taken
        if self.moored.len() >= self.berths {
            return MoorResponse::NoBerth;
        }
        // a served Ship has nothing to buy: it may only take a berth if one stays free after it
        if self.served_full.contains(&ship) && self.moored.len() + 1 >= self.berths {
            return MoorResponse::Refused;
        }
        MoorResponse::Accepted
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
        // only moored Ships have a stay
        let Some(stay) = self.stays.get(&ship).copied() else {
            // The Chart should never ask for a Ship that is not moored; answer, don't panic.
            return IslandResponse::Refused;
        };
        let level = stay.level();
        if level >= LEVELS {
            // quote paid: the full Clue
            self.served_full.insert(ship);
            IslandResponse::Respond(self.clue)
        } else if matches!(self.clue, Clue::Nearer { .. }) {
            // Nearer is never weakened (it can fail near the map edge): wait for the full Clue
            IslandResponse::Wait(stay.remaining())
        } else if level == 0 {
            // nothing earned yet: wait until the first weakened Clue
            IslandResponse::Wait(stay.rounds_to_level(1))
        } else {
            IslandResponse::Respond(self.weakened(level))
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

    fn round_advance(&mut self, round: Round) {
        // the Chart owns the round number: keep it for the history
        self.round = round;
        // every moored ship has waited one more round
        // (a served ship's count is never read: ask_clue and remaining_wait check served_full first)
        for stay in self.stays.values_mut() {
            stay.wait_one_round();
        }
    }

    fn repair_hull(&mut self, ship: ShipId) -> RepairHullResponse {
        // one repair per stay: the flag lives in the stay, so a new mooring allows a new repair
        // and calling this every round or once after moor gives the same result
        match self.stays.get_mut(&ship) {
            Some(stay) if !stay.repaired => {
                stay.repaired = true;
                OptionalServiceResponse::Accepted(REPAIR_POINTS)
            }
            // already repaired in this stay, or not moored (caller error: answer, don't panic)
            _ => OptionalServiceResponse::Refused,
        }
    }

    // full path, so the imports above (line 1 is not mine) keep their order under rustfmt
    fn ask_history(&mut self, requester: ShipId) -> islandtrait::island::HistoryResponse {
        // every other Ship's visits; the requester never sees itself (trait rule)
        let mut disclosed = BTreeMap::new();
        for (&ship, visits) in &self.history {
            if ship != requester {
                disclosed.insert(ship, visits.clone());
            }
        }
        OptionalServiceResponse::Accepted(disclosed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use clue::{Axis, Bound};
    use geometry::Cell;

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

    // A moored Ship that waits total_wait rounds gets the full Clue, then NothingMore; before that it gets only Wait or weakened Clues.
    #[test]
    fn full_clue_after_waiting_then_nothing_more() {
        let mut island = island();
        let ship = ShipId(0);
        island.moor(ship);

        for round in 2..2 + island.total_wait {
            let answer = island.ask_clue(ship);
            assert!(matches!(answer, IslandResponse::Wait(_) | IslandResponse::Respond(_)));
            assert_ne!(answer, IslandResponse::Respond(CLUE));
            assert!(island.has_more_to_offer(ship));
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
        // long enough for a and c to be served, so every branch of can_moor is played too
        for round in 2..40 {
            for ship in [a, b, c] {
                log.push(format!("{:?}", island.ask_clue(ship)));
                log.push(format!("{:?}", island.remaining_wait(ship)));
                log.push(format!("{:?}", island.has_more_to_offer(ship)));
                log.push(format!("{:?}", island.can_moor(ship)));
                log.push(format!("{:?}", island.repair_hull(ship)));
                log.push(format!("{:?}", island.ask_history(ship)));
            }
            if round == 4 {
                island.leave_berth(b);
                island.moor(c);
            }
            if round == 30 {
                // a was served long ago: it leaves and tries to come back
                island.leave_berth(a);
                island.moor(b);
                if island.can_moor(a) == MoorResponse::Accepted {
                    island.moor(a);
                }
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
        assert_eq!(island.ask_clue(ship), IslandResponse::Wait(wait.div_ceil(LEVELS)));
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
        assert_eq!(island.ask_clue(ship), IslandResponse::Wait(wait.div_ceil(LEVELS)));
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
        assert_eq!(island.remaining_wait(late), Some(2));
        assert_ne!(island.ask_clue(late), IslandResponse::Respond(CLUE));
        assert!(island.has_more_to_offer(late));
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

    // A fresh Island has no history to tell: an empty map is a valid answer.
    #[test]
    fn history_starts_empty() {
        let mut island = island();
        assert_eq!(
            island.ask_history(ShipId(0)),
            OptionalServiceResponse::Accepted(BTreeMap::new())
        );
    }

    // Every Ship hears the rounds in which the others moored, never its own visits.
    #[test]
    fn history_lists_the_other_ships_visits() {
        let mut island = island();
        let (a, b, c) = (ShipId(0), ShipId(1), ShipId(2));
        island.moor(a); // round 1
        island.round_advance(2);
        island.moor(b); // round 2
        island.leave_berth(a);
        island.round_advance(3);
        island.round_advance(4);
        island.moor(a); // round 4

        let history =
            |pairs: &[(ShipId, Vec<Round>)]| OptionalServiceResponse::Accepted(pairs.iter().cloned().collect());
        assert_eq!(island.ask_history(a), history(&[(b, vec![2])]));
        assert_eq!(island.ask_history(b), history(&[(a, vec![1, 4])]));
        assert_eq!(island.ask_history(c), history(&[(a, vec![1, 4]), (b, vec![2])]));
    }

    // Mooring twice is one visit; leaving and mooring again in the same round adds no duplicate round.
    #[test]
    fn history_has_no_duplicate_visits() {
        let mut island = island();
        let (a, b) = (ShipId(0), ShipId(1));
        island.round_advance(2);
        island.moor(a);
        island.moor(a);
        island.leave_berth(a);
        island.moor(a);
        island.round_advance(3);
        island.moor(a); // still moored: not a new visit

        assert_eq!(
            island.ask_history(b),
            OptionalServiceResponse::Accepted(BTreeMap::from([(a, vec![2])]))
        );
    }

    // Over a long script of moorings and leavings, every list is strictly ascending and the requester never appears.
    #[test]
    fn history_lists_are_strictly_ascending() {
        let mut island = island();
        let ships: Vec<ShipId> = (0..6).map(ShipId).collect();
        for round in 2..60 {
            for (i, &ship) in (0_u32..).zip(&ships) {
                // each Ship moors and leaves on its own rhythm
                if (round + i) % 3 == 0 {
                    island.leave_berth(ship);
                } else if island.can_moor(ship) == MoorResponse::Accepted {
                    island.moor(ship);
                }
            }
            island.round_advance(round);
        }

        for &requester in &ships {
            let OptionalServiceResponse::Accepted(history) = island.ask_history(requester) else {
                panic!("history is always offered");
            };
            assert!(!history.contains_key(&requester));
            assert!(!history.is_empty());
            for visits in history.values() {
                assert!(visits.windows(2).all(|w| w[0] < w[1]), "{visits:?}");
            }
        }
    }

    // An Island built from `seed` with the default params, which has `berths` berths.
    fn island_with_berths(berths: usize) -> InRustWeTrust1 {
        for seed in 0..100 {
            let island = island_from(seed, Params::default());
            if island.berths == berths {
                return island;
            }
        }
        panic!("no seed below 100 gives {berths} berths");
    }

    // Moors `ship`, waits out the quote, takes the full Clue and leaves.
    fn serve(island: &mut InRustWeTrust1, ship: ShipId, first_round: Round) -> Round {
        island.moor(ship);
        let mut round = first_round;
        for _ in 0..island.total_wait {
            island.round_advance(round);
            round += 1;
        }
        assert_eq!(island.ask_clue(ship), IslandResponse::Respond(CLUE));
        island.leave_berth(ship);
        round
    }

    // A served Ship may not take the last free berth, a Ship that still needs the Clue may.
    #[test]
    fn served_ship_does_not_take_the_last_berth() {
        for berths in [2, 3] {
            let mut island = island_with_berths(berths);
            let served = ShipId(0);
            let newcomer = ShipId(5);
            serve(&mut island, served, 2);

            // fill every berth but one
            for id in 1..berths {
                island.moor(ShipId(u8::try_from(id).unwrap_or(u8::MAX)));
            }
            assert_eq!(island.can_moor(served), MoorResponse::Refused, "{berths} berths");
            assert_eq!(island.can_moor(newcomer), MoorResponse::Accepted, "{berths} berths");

            // the last berth taken: nobody gets in
            island.moor(newcomer);
            assert_eq!(island.can_moor(served), MoorResponse::NoBerth, "{berths} berths");
        }
    }

    // With at least two free berths a served Ship is welcome (e.g. for the repair).
    #[test]
    fn served_ship_is_welcome_when_berths_are_free() {
        let mut island = island_with_berths(3);
        let served = ShipId(0);
        serve(&mut island, served, 2);
        island.moor(ShipId(1));

        assert_eq!(island.can_moor(served), MoorResponse::Accepted);
        island.moor(served);
        assert_eq!(island.repair_hull(served), OptionalServiceResponse::Accepted(1));
        assert_eq!(island.ask_clue(served), IslandResponse::NothingMore);
    }

    // A served Ship that is still moored is not turned away.
    #[test]
    fn served_ship_already_moored_is_accepted() {
        let mut island = island_with_berths(2);
        let ship = ShipId(0);
        island.moor(ship);
        for round in 2..2 + island.total_wait {
            island.round_advance(round);
        }
        assert_eq!(island.ask_clue(ship), IslandResponse::Respond(CLUE));
        island.moor(ShipId(1));
        assert_eq!(island.can_moor(ship), MoorResponse::Accepted);
    }

    // The first repair in a stay grants REPAIR_POINTS; every later call in the same stay is refused, also after more rounds.
    #[test]
    fn repair_once_per_stay() {
        let mut island = island();
        let ship = ShipId(0);
        island.moor(ship);
        assert_eq!(island.repair_hull(ship), OptionalServiceResponse::Accepted(1));
        assert_eq!(island.repair_hull(ship), OptionalServiceResponse::Refused);

        // the Chart may offer services every round (§8.2): still no second repair
        for round in 2..2 + island.total_wait + 5 {
            island.round_advance(round);
            assert_eq!(island.repair_hull(ship), OptionalServiceResponse::Refused);
        }
    }

    // Leaving and mooring again starts a new stay, which can be repaired again.
    #[test]
    fn new_stay_can_be_repaired_again() {
        let mut island = island();
        let ship = ShipId(0);
        island.moor(ship);
        assert_eq!(island.repair_hull(ship), OptionalServiceResponse::Accepted(1));

        island.leave_berth(ship);
        island.moor(ship);
        assert_eq!(island.repair_hull(ship), OptionalServiceResponse::Accepted(1));
        assert_eq!(island.repair_hull(ship), OptionalServiceResponse::Refused);
    }

    // Mooring twice keeps the same stay, so it does not allow a second repair.
    #[test]
    fn mooring_twice_does_not_allow_a_second_repair() {
        let mut island = island();
        let ship = ShipId(0);
        island.moor(ship);
        assert_eq!(island.repair_hull(ship), OptionalServiceResponse::Accepted(1));
        island.moor(ship);
        assert_eq!(island.repair_hull(ship), OptionalServiceResponse::Refused);
    }

    // A Ship that is not moored (never moored, or already left) is refused, and nothing panics.
    #[test]
    fn unmoored_ship_is_not_repaired() {
        let mut island = island();
        let ship = ShipId(0);
        assert_eq!(island.repair_hull(ship), OptionalServiceResponse::Refused);
        assert!(!island.is_moored(ship));

        island.moor(ship);
        island.leave_berth(ship);
        assert_eq!(island.repair_hull(ship), OptionalServiceResponse::Refused);
    }

    // One Ship's repair does not use up another Ship's repair.
    #[test]
    fn repair_is_per_ship() {
        let mut island = island();
        let (a, b) = (ShipId(0), ShipId(1));
        island.moor(a);
        island.moor(b);
        assert_eq!(island.repair_hull(a), OptionalServiceResponse::Accepted(1));
        assert_eq!(island.repair_hull(b), OptionalServiceResponse::Accepted(1));
        assert_eq!(island.repair_hull(a), OptionalServiceResponse::Refused);
        assert_eq!(island.repair_hull(b), OptionalServiceResponse::Refused);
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

    fn island_with(clue: Clue, seed: Seed, params: Params) -> InRustWeTrust1 {
        InRustWeTrust1::new(IslandInit { clue, seed, params })
    }

    // Moors `ship` and asks for the Clue once per round until the quote is paid; returns every answer, the last one being the full Clue.
    fn answers_for_one_stay(island: &mut InRustWeTrust1, ship: ShipId) -> Vec<IslandResponse> {
        island.moor(ship);
        let mut answers = Vec::new();
        for (_, round) in (0..=island.total_wait).zip(2..) {
            answers.push(island.ask_clue(ship));
            island.round_advance(round);
        }
        answers
    }

    fn clues_in(answers: &[IslandResponse]) -> Vec<Clue> {
        answers
            .iter()
            .filter_map(|answer| match answer {
                IslandResponse::Respond(clue) => Some(*clue),
                _ => None,
            })
            .collect()
    }

    fn waits_in(answers: &[IslandResponse]) -> Vec<u32> {
        answers
            .iter()
            .filter_map(|answer| match answer {
                IslandResponse::Wait(n) => Some(*n),
                _ => None,
            })
            .collect()
    }

    // Partial Clues are the same kind and weaker than the full one, each level is strictly stronger, and the stay ends with the full Clue.
    #[test]
    fn partial_clues_grow_level_by_level() {
        let mut island = island();
        let answers = answers_for_one_stay(&mut island, ShipId(0));
        assert_eq!(answers.last(), Some(&IslandResponse::Respond(CLUE)));

        let clues = clues_in(&answers);
        let (full, partial) = clues.split_last().expect("at least the full Clue");
        assert_eq!(*full, CLUE);
        for clue in partial {
            assert_eq!(clue.is_weaker_than(CLUE), Ok(true), "{clue:?}");
        }

        let mut levels = partial.to_vec();
        levels.dedup();
        assert_eq!(u32::try_from(levels.len()), Ok(LEVELS - 1));
        for pair in levels.windows(2) {
            assert_eq!(pair[0].is_weaker_than(pair[1]), Ok(true), "{pair:?}");
        }

        // default map radius 12 → step 3 → the bound is relaxed by 9, then 6, then 3
        let relaxed = |n| Clue::HalfPlane {
            axis: Axis::Q,
            bound: Bound::AtLeast(1 - n),
        };
        assert_eq!(levels, vec![relaxed(9), relaxed(6), relaxed(3)]);
    }

    // For many seeds and game lengths: Waits come first and strictly decrease (the first is ceil(quote / LEVELS)), then Clues never get weaker, ending with the full Clue.
    #[test]
    fn answers_only_get_better_during_a_stay() {
        for cap in [2, 3, 10, 200, 1000] {
            for seed in 0..20 {
                let mut island = island_from(seed, Params::default().with_round_cap(cap));
                let answers = answers_for_one_stay(&mut island, ShipId(0));
                let context = format!("cap {cap}, seed {seed}: {answers:?}");

                let waits = waits_in(&answers);
                assert_eq!(waits.first(), Some(&island.total_wait.div_ceil(LEVELS)), "{context}");
                assert!(waits.iter().all(|&n| n > 0), "{context}");
                assert!(waits.windows(2).all(|w| w[1] < w[0]), "{context}");
                assert!(
                    answers[..waits.len()]
                        .iter()
                        .all(|a| matches!(a, IslandResponse::Wait(_))),
                    "{context}"
                );

                let clues = clues_in(&answers);
                assert_eq!(clues.last(), Some(&CLUE), "{context}");
                for pair in clues.windows(2) {
                    assert!(
                        pair[0] == pair[1] || pair[0].is_weaker_than(pair[1]) == Ok(true),
                        "{context}"
                    );
                }
            }
        }
    }

    // A Nearer Clue is never weakened: the Ship gets Waits counting down to the full Clue.
    #[test]
    fn nearer_clue_is_never_weakened() {
        let nearer = Clue::Nearer {
            a: Cell { q: 0, r: 0 },
            b: Cell { q: 2, r: -1 },
        };
        let mut island = island_with(nearer, 42, Params::default());
        let wait = island.total_wait;
        let answers = answers_for_one_stay(&mut island, ShipId(0));

        let expected_waits: Vec<u32> = (1..=wait).rev().collect();
        assert_eq!(waits_in(&answers), expected_waits);
        assert_eq!(clues_in(&answers), vec![nearer]);
    }

    // Over the whole map, every cell where the original Clue holds also satisfies every answer, including saturating weakenings.
    #[test]
    fn every_answer_keeps_every_true_cell() {
        let params = Params::default();
        let clues = [
            Clue::Within {
                centre: Cell { q: 1, r: -2 },
                radius: 3,
            },
            Clue::Beyond {
                centre: Cell { q: 0, r: 0 },
                radius: 5,
            },
            // radius smaller than the weakening: saturates at 0
            Clue::Beyond {
                centre: Cell { q: 2, r: 2 },
                radius: 1,
            },
            Clue::HalfPlane {
                axis: Axis::S,
                bound: Bound::AtMost(-4),
            },
            CLUE,
        ];
        let map: Vec<Cell> = Cell { q: 0, r: 0 }.disc(params.archipelago_radius).collect();

        for original in clues {
            let mut island = island_with(original, 7, params);
            for answer in clues_in(&answers_for_one_stay(&mut island, ShipId(0))) {
                assert!(
                    answer == original || answer.is_weaker_than(original) == Ok(true),
                    "{answer:?}"
                );
                for &cell in &map {
                    assert!(
                        !original.holds(cell) || answer.holds(cell),
                        "{original:?} → {answer:?} at {cell:?}"
                    );
                }
            }
        }
    }

    // A one-round quote and a zero map radius do not panic and still end with the full Clue.
    #[test]
    fn tiny_quote_and_map_are_safe() {
        let mut island = island_from(0, Params::default().with_round_cap(2));
        assert_eq!(island.total_wait, 1);
        let answers = answers_for_one_stay(&mut island, ShipId(0));
        assert_eq!(answers, vec![IslandResponse::Wait(1), IslandResponse::Respond(CLUE)]);

        let mut island = island_from(0, Params::default().with_archipelago_radius(0));
        let answers = answers_for_one_stay(&mut island, ShipId(0));
        assert_eq!(answers.last(), Some(&IslandResponse::Respond(CLUE)));
    }

    // Clue levels and the rounds to reach them agree, also for quotes smaller than LEVELS and quote 0.
    #[test]
    fn stay_levels_match_rounds_to_level() {
        for quote in 0..20 {
            let mut stay = Stay::new(quote);
            for _ in 0..=quote {
                for level in 0..=LEVELS {
                    let reached = stay.level() >= level;
                    assert_eq!(
                        stay.rounds_to_level(level) == 0,
                        reached,
                        "quote {quote}, {stay:?}, level {level}"
                    );
                }
                assert_eq!(stay.rounds_to_level(LEVELS), stay.remaining());
                stay.wait_one_round();
            }
            assert_eq!(stay.level(), LEVELS);
        }
    }

    // ------------------------------------------------------------ promises

    // Every `Wait(n)` is kept: after exactly n more rounds moored the Island answers with a Clue.
    // Checked for every kind of Clue (Nearer included), many seeds and game lengths.
    #[test]
    fn wait_n_is_followed_by_a_clue_after_n_rounds() {
        let clues = [
            CLUE,
            Clue::Within {
                centre: Cell { q: 2, r: -1 },
                radius: 4,
            },
            Clue::Beyond {
                centre: Cell { q: -3, r: 1 },
                radius: 5,
            },
            Clue::Nearer {
                a: Cell { q: 0, r: 0 },
                b: Cell { q: 2, r: -1 },
            },
        ];
        for clue in clues {
            for cap in [2, 3, 10, 200, 1000] {
                for seed in 0..10 {
                    let mut island = island_with(clue, seed, Params::default().with_round_cap(cap));
                    let ship = ShipId(0);
                    island.moor(ship);
                    let last_round = 2 + island.total_wait;
                    let context = format!("{clue:?}, cap {cap}, seed {seed}");

                    let mut round = 2;
                    loop {
                        assert!(round <= last_round, "never served: {context}");
                        match island.ask_clue(ship) {
                            IslandResponse::Wait(n) => {
                                for _ in 0..n {
                                    island.round_advance(round);
                                    round += 1;
                                }
                                let after = island.ask_clue(ship);
                                assert!(
                                    matches!(after, IslandResponse::Respond(_)),
                                    "Wait({n}) then {after:?}: {context}"
                                );
                                if after == IslandResponse::Respond(clue) {
                                    break;
                                }
                            }
                            IslandResponse::Respond(answer) if answer == clue => break,
                            IslandResponse::Respond(_) => {
                                island.round_advance(round);
                                round += 1;
                            }
                            other => panic!("unexpected {other:?}: {context}"),
                        }
                    }
                    assert_eq!(island.ask_clue(ship), IslandResponse::NothingMore, "{context}");
                }
            }
        }
    }

    // Must sell in the end: six Ships fight for 2 or 3 berths; each one that is turned away comes
    // back, waits as long as asked and leaves once served. Every Ship gets the full Clue in time.
    #[test]
    fn every_ship_that_keeps_coming_back_is_served() {
        for berths in [2, 3] {
            let mut island = island_with_berths(berths);
            let ships: Vec<ShipId> = (0..6).map(ShipId).collect();
            let mut served = BTreeSet::new();
            // the slowest Ship waits for the others in turn: at most 6 full waits, plus slack
            let deadline = 2 + 6 * (island.total_wait + 2);

            let mut round = 2;
            while served.len() < ships.len() {
                assert!(
                    round <= deadline,
                    "{berths} berths: only {served:?} served by round {round}"
                );
                for &ship in &ships {
                    if served.contains(&ship) {
                        continue;
                    }
                    if island.is_moored(ship) {
                        if island.ask_clue(ship) == IslandResponse::Respond(CLUE) {
                            served.insert(ship);
                            island.leave_berth(ship);
                        }
                    } else if island.can_moor(ship) == MoorResponse::Accepted {
                        island.moor(ship);
                    }
                }
                island.round_advance(round);
                round += 1;
            }
            for &ship in &ships {
                assert!(!island.has_more_to_offer(ship));
            }
        }
    }

    // Honesty on many map sizes, for every kind of Clue, all three axes, both bound directions and
    // centres near the edge: every cell of the map that satisfies the original satisfies every answer.
    #[test]
    fn answers_are_honest_on_every_map_size() {
        for radius in [0, 1, 2, 5, 12, 30] {
            let edge = i32::try_from(radius).unwrap_or(i32::MAX);
            let mut clues = vec![
                Clue::Within {
                    centre: Cell { q: edge, r: 0 },
                    radius: 2,
                },
                Clue::Within {
                    centre: Cell { q: 0, r: 0 },
                    radius: radius / 2,
                },
                Clue::Beyond {
                    centre: Cell { q: -edge, r: edge },
                    radius: radius / 2,
                },
                Clue::Beyond {
                    centre: Cell { q: 0, r: 0 },
                    radius: 1,
                },
                Clue::Nearer {
                    a: Cell { q: edge, r: -edge },
                    b: Cell { q: 0, r: 0 },
                },
            ];
            for axis in [Axis::Q, Axis::R, Axis::S] {
                clues.push(half_plane_clue(axis, Bound::AtLeast(edge / 2)));
                clues.push(half_plane_clue(axis, Bound::AtMost(-edge / 2)));
            }
            let map: Vec<Cell> = Cell { q: 0, r: 0 }.disc(radius).collect();
            let params = Params::default().with_archipelago_radius(radius);

            for original in clues {
                for seed in 0..3 {
                    let mut island = island_with(original, seed, params);
                    for answer in clues_in(&answers_for_one_stay(&mut island, ShipId(0))) {
                        let context = format!("radius {radius}: {original:?} → {answer:?}");
                        assert!(
                            answer == original || answer.is_weaker_than(original) == Ok(true),
                            "not a weakening of the same kind: {context}"
                        );
                        for &cell in &map {
                            assert!(!original.holds(cell) || answer.holds(cell), "{context} at {cell:?}");
                        }
                    }
                }
            }
        }
    }

    fn half_plane_clue(axis: Axis, bound: Bound) -> Clue {
        Clue::HalfPlane { axis, bound }
    }

    // ---------------------------------------------------- odd Chart calls

    // Round 0 and rounds going backwards (Chart bugs) never panic and never break the history:
    // every list stays strictly ascending, and the Island keeps working.
    #[test]
    fn odd_round_numbers_keep_the_history_ascending() {
        let mut island = island();
        let (a, b) = (ShipId(0), ShipId(1));
        island.round_advance(0);
        island.moor(a); // round 0
        island.round_advance(5);
        island.leave_berth(a);
        island.moor(a); // round 5
        island.leave_berth(a);
        island.round_advance(3);
        island.moor(a); // round 3 is older than 5: hidden, not out of order

        assert_eq!(
            island.ask_history(b),
            OptionalServiceResponse::Accepted(BTreeMap::from([(a, vec![0, 5])]))
        );
        // the stay itself works as usual
        assert_eq!(island.remaining_wait(a), Some(island.total_wait));
        assert!(island.is_moored(a));
    }

    // A huge archipelago radius never panics, and the answers stay honest near the Clue.
    #[test]
    fn huge_map_radius_is_safe() {
        let params = Params::default().with_archipelago_radius(u32::MAX);
        let clues = [
            CLUE,
            Clue::Within {
                centre: Cell { q: 0, r: 0 },
                radius: 3,
            },
            Clue::Beyond {
                centre: Cell { q: 0, r: 0 },
                radius: 3,
            },
        ];
        let nearby: Vec<Cell> = Cell { q: 0, r: 0 }.disc(10).collect();
        for original in clues {
            let mut island = island_with(original, 0, params);
            let answers = answers_for_one_stay(&mut island, ShipId(0));
            assert_eq!(answers.last(), Some(&IslandResponse::Respond(original)));
            for answer in clues_in(&answers) {
                assert!(answer == original || answer.is_weaker_than(original) == Ok(true));
                for &cell in &nearby {
                    assert!(!original.holds(cell) || answer.holds(cell), "{answer:?} at {cell:?}");
                }
            }
        }
    }

    // Asking for the history (also for a Ship that never moored) does not change the Island.
    #[test]
    fn ask_history_does_not_change_state() {
        let mut island = island();
        island.moor(ShipId(0));
        island.round_advance(2);
        island.moor(ShipId(1));
        let before = format!("{island:?}");

        for ship in (0..6).map(ShipId) {
            assert!(matches!(island.ask_history(ship), OptionalServiceResponse::Accepted(_)));
        }
        assert_eq!(format!("{island:?}"), before);
    }
}
