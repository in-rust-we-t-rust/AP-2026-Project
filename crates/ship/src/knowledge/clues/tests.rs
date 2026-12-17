//! Tests for the clue book.
//!
//! The maps are small and built by hand, so every expected set can be checked by reasoning about
//! the hex grid. The Treasure is always `TREASURE`, and every "Island" Clue is true of it.
use clue::{Axis, Bound};
use geometry::DefaultMap;

use super::*;
use crate::knowledge::islands::IslandChart;

const ORIGIN: Cell = Cell { q: 0, r: 0 };
const TREASURE: Cell = Cell { q: 1, r: -1 };

fn map(radius: u32, terrain: impl Fn(Cell) -> Terrain) -> DefaultMap {
    DefaultMap::try_new(radius, ORIGIN.disc(radius).map(|c| (c, terrain(c)))).expect("valid map")
}

/// A book for `map`, with the Islands read from the map as the Ship does at the start.
fn new_book(map: &DefaultMap) -> ClueBook {
    ClueBook::new(map, IslandChart::new(map).ids())
}

fn open_sea(radius: u32) -> DefaultMap {
    map(radius, |_| Terrain::Clear)
}

fn half_plane(axis: Axis, bound: Bound) -> Clue {
    Clue::HalfPlane { axis, bound }
}

/// Four true Clues that leave exactly `TREASURE` (q = 1, r = -1) on `open_sea(6)`:
/// q >= 1, q <= 1, r >= -1, and nearer to (1, -3) than to (1, 3), which means r < 0.
fn pinning_clues() -> [Clue; 4] {
    [
        half_plane(Axis::Q, Bound::AtLeast(1)),
        half_plane(Axis::Q, Bound::AtMost(1)),
        half_plane(Axis::R, Bound::AtLeast(-1)),
        Clue::Nearer {
            a: Cell { q: 1, r: -3 },
            b: Cell { q: 1, r: 3 },
        },
    ]
}

/// A book on `open_sea(6)` that already holds the first three pinning Clues: the cells left are
/// q = 1 with r >= -1, so `TREASURE` and the cells south of it.
fn book_with_line() -> ClueBook {
    let mut book = new_book(&open_sea(6));
    for (id, clue) in (0..).zip(&pinning_clues()[..3]) {
        book.record_island(IslandId(id), &IslandResponse::Respond(*clue));
    }
    book
}

/// A Clue that is false of `TREASURE` but true of the other cells of `book_with_line`.
fn false_but_plausible() -> Clue {
    half_plane(Axis::R, Bound::AtLeast(0))
}

/// A Clue that no cell of `book_with_line` satisfies.
fn provably_false() -> Clue {
    half_plane(Axis::Q, Bound::AtLeast(3))
}

// ------------------------------------------------------------- new book

#[test]
fn new_book_keeps_only_cells_where_the_treasure_may_lie() {
    let map = map(4, |c| match (c.q, c.r) {
        (2, 0) => Terrain::Island(IslandId(7)),
        (0, 2) => Terrain::Cliff,
        (-2, 0) => Terrain::Rock,
        _ => Terrain::Clear,
    });
    let book = new_book(&map);
    let certain = book.certain();

    assert!(certain.contains(&ORIGIN), "plain clear water");
    assert!(!certain.contains(&Cell { q: 2, r: 0 }), "the Island itself");
    assert!(!certain.contains(&Cell { q: 1, r: 0 }), "next to an Island");
    assert!(!certain.contains(&Cell { q: 0, r: 1 }), "next to a cliff");
    assert!(!certain.contains(&Cell { q: -2, r: 0 }), "a rock");
    assert!(!certain.contains(&Cell { q: -4, r: 0 }), "a corner");
    assert!(!certain.contains(&Cell { q: -3, r: 0 }), "next to a corner");
    assert!(certain.contains(&Cell { q: -2, r: -1 }), "two steps from the corner");
    assert!(certain.iter().all(|&c| may_hold_treasure(&map, c)));
    assert!(book.treasure().is_none());
    assert!(book.liars().is_empty());
    assert_eq!(book.islands_to_visit(), [IslandId(7)]);
}

#[test]
fn a_map_without_room_for_the_treasure_is_safe() {
    // Radius 0 and 1: every cell is a corner or next to one.
    for radius in [0, 1] {
        let mut book = new_book(&open_sea(radius));
        assert!(book.certain().is_empty(), "radius {radius}");
        book.record_island(IslandId(0), &IslandResponse::Respond(pinning_clues()[0]));
        book.record_letter(ShipId(1), 1, [provably_false()]);
        assert!(book.treasure().is_none());
        assert!(book.likely().is_empty());
        assert!(book.liars().is_empty(), "nothing can be proven without candidates");
        assert!(!book.could_be_true(pinning_clues()[0]));
    }
}

// --------------------------------------------------------- island clues

#[test]
fn an_island_clue_keeps_exactly_the_cells_where_it_holds() {
    let empty = new_book(&open_sea(6));
    let clue = pinning_clues()[0];
    let mut book = empty.clone();
    book.record_island(IslandId(0), &IslandResponse::Respond(clue));
    let expected: BTreeSet<Cell> = empty.certain().iter().copied().filter(|&c| clue.holds(c)).collect();
    assert_eq!(*book.certain(), expected);
}

#[test]
fn island_clues_narrow_down_to_the_treasure() {
    let mut book = new_book(&open_sea(6));
    for (id, clue) in (0..).zip(pinning_clues()) {
        assert!(book.treasure().is_none(), "solved too early, before island {id}");
        book.record_island(IslandId(id), &IslandResponse::Respond(clue));
        assert!(book.certain().contains(&TREASURE), "island {id} removed the Treasure");
    }
    assert_eq!(book.treasure(), Some(TREASURE));
    assert_eq!(book.likely(), BTreeSet::from([TREASURE]));
}

#[test]
fn the_tightest_island_clue_is_kept() {
    let within = |radius| Clue::Within {
        centre: Cell { q: 2, r: -2 },
        radius,
    };
    let mut book = new_book(&open_sea(6));
    let island = IslandId(3);
    book.record_island(island, &IslandResponse::Respond(within(4)));
    book.record_island(island, &IslandResponse::Respond(within(2)));
    let after_tight = book.certain().clone();
    book.record_island(island, &IslandResponse::Respond(within(5)));

    assert_eq!(
        book.island_clues()[&island].clue,
        within(2),
        "a looser clue does not replace"
    );
    assert_eq!(*book.certain(), after_tight, "a looser clue does not widen the search");
    assert!(book.certain().contains(&TREASURE));
}

#[test]
fn nothing_more_marks_the_clue_as_full_strength() {
    let clue = pinning_clues()[0];
    let island = IslandId(0);
    let mut book = new_book(&map(6, |c| {
        if c == (Cell { q: -3, r: 3 }) {
            Terrain::Island(island)
        } else {
            Terrain::Clear
        }
    }));
    book.record_island(island, &IslandResponse::Wait(3));
    book.record_island(island, &IslandResponse::NothingMore);
    assert!(
        book.island_clues().is_empty(),
        "NothingMore without a clue teaches nothing"
    );

    book.record_island(island, &IslandResponse::Respond(clue));
    assert!(!book.island_clues()[&island].full_strength);
    assert_eq!(book.islands_to_visit().len(), 1, "a clue alone may be weakened");

    book.record_island(island, &IslandResponse::NothingMore);
    assert!(book.island_clues()[&island].full_strength);
    assert_eq!(book.full_strength_count(), 1);
    assert_eq!(book.islands_to_visit().len(), 0);

    book.record_island(island, &IslandResponse::Respond(clue));
    assert!(
        book.island_clues()[&island].full_strength,
        "the same clue again keeps the flag"
    );
}

#[test]
fn wait_and_refused_change_nothing() {
    let before = book_with_line();
    let mut book = before.clone();
    book.record_island(IslandId(0), &IslandResponse::Wait(5));
    book.record_island(IslandId(5), &IslandResponse::Refused);
    assert_eq!(book, before);
}

#[test]
fn a_clue_that_cannot_be_compared_replaces_the_stored_one() {
    let within = Clue::Within {
        centre: Cell { q: 2, r: -2 },
        radius: 4,
    };
    let half = pinning_clues()[0];
    let empty = new_book(&open_sea(6));
    let mut book = empty.clone();
    let island = IslandId(3);
    book.record_island(island, &IslandResponse::Respond(within));
    book.record_island(island, &IslandResponse::Respond(half));

    assert_eq!(
        book.island_clues()[&island].clue,
        half,
        "different kinds: the new one is stored"
    );
    assert!(!book.island_clues()[&island].full_strength);
    let expected: BTreeSet<Cell> = empty
        .certain()
        .iter()
        .copied()
        .filter(|&c| within.holds(c) && half.holds(c))
        .collect();
    assert_eq!(*book.certain(), expected, "both clues still narrow the search");
    assert!(book.certain().contains(&TREASURE));
}

#[test]
fn a_tighter_clue_after_nothing_more_is_not_full_strength() {
    let within = |radius| Clue::Within {
        centre: Cell { q: 2, r: -2 },
        radius,
    };
    let island = IslandId(3);
    let mut book = ClueBook::new(&open_sea(6), [island]);
    book.record_island(island, &IslandResponse::Respond(within(4)));
    book.record_island(island, &IslandResponse::NothingMore);
    assert!(book.island_clues()[&island].full_strength);

    book.record_island(island, &IslandResponse::Respond(within(2)));
    assert_eq!(book.island_clues()[&island].clue, within(2));
    assert!(
        !book.island_clues()[&island].full_strength,
        "a new clue is not known to be full strength"
    );
    assert_eq!(book.full_strength_count(), 0);
    assert_eq!(book.islands_to_visit(), [island]);
}

#[test]
fn duplicate_island_ids_are_ignored() {
    let book = ClueBook::new(&open_sea(6), [IslandId(2), IslandId(0), IslandId(2)]);
    assert_eq!(book.islands_to_visit(), [IslandId(0), IslandId(2)]);
}

#[test]
fn islands_to_visit_lists_unfinished_islands_in_ascending_order() {
    let map = map(6, |c| match (c.q, c.r) {
        (-3, 3) => Terrain::Island(IslandId(5)),
        (3, -3) => Terrain::Island(IslandId(1)),
        (-3, 0) => Terrain::Island(IslandId(3)),
        _ => Terrain::Clear,
    });
    let mut book = new_book(&map);
    assert_eq!(book.islands_to_visit(), [IslandId(1), IslandId(3), IslandId(5)]);

    // Island 3 gives its full-strength clue: done.
    book.record_island(IslandId(3), &IslandResponse::Respond(pinning_clues()[0]));
    book.record_island(IslandId(3), &IslandResponse::NothingMore);
    // Island 1 gives a clue that may be weakened: still to visit.
    book.record_island(IslandId(1), &IslandResponse::Respond(pinning_clues()[1]));

    assert_eq!(book.islands_to_visit(), [IslandId(1), IslandId(5)]);
    assert_eq!(book.full_strength_count(), 1);
}

#[test]
fn an_island_not_on_the_map_is_still_recorded() {
    let empty = new_book(&open_sea(6));
    assert!(empty.islands_to_visit().is_empty(), "the open sea has no Islands");
    let clue = pinning_clues()[0];
    let unknown = IslandId(9);
    let mut book = empty.clone();
    book.record_island(unknown, &IslandResponse::Respond(clue));
    book.record_island(unknown, &IslandResponse::NothingMore);

    assert_eq!(book.island_clues()[&unknown].clue, clue);
    assert_eq!(book.full_strength_count(), 1);
    assert!(
        book.certain().len() < empty.certain().len(),
        "its clue still narrows the search"
    );
    assert!(book.islands_to_visit().is_empty(), "but it is never listed to visit");
}

// ------------------------------------------------------------- rumours

#[test]
fn a_provably_false_letter_makes_the_sender_a_liar() {
    let mut book = book_with_line();
    let certain = book.certain().clone();
    book.record_letter(ShipId(2), 4, [pinning_clues()[3], provably_false()]);

    assert_eq!(*book.liars(), BTreeSet::from([ShipId(2)]));
    assert_eq!(*book.certain(), certain, "rumours never touch the certain set");
    assert_eq!(book.rumours().len(), 2);
    assert_eq!(
        book.rumours()[1],
        Rumour {
            clue: provably_false(),
            source: Source::Letter(ShipId(2)),
            round: 4,
        }
    );
    // The liar's true clue is ignored as well.
    assert_eq!(book.likely(), certain);
}

#[test]
fn a_lie_is_caught_when_a_later_island_clue_refutes_it() {
    let mut book = book_with_line();
    book.record_letter(ShipId(4), 2, [half_plane(Axis::R, Bound::AtLeast(1))]);
    assert!(book.liars().is_empty(), "still plausible");
    assert!(!book.likely().contains(&TREASURE), "and believed");

    book.record_island(IslandId(3), &IslandResponse::Respond(pinning_clues()[3]));
    assert_eq!(*book.liars(), BTreeSet::from([ShipId(4)]));
    assert_eq!(book.likely(), BTreeSet::from([TREASURE]));
}

#[test]
fn a_plausible_rumour_narrows_likely_but_never_certain() {
    let mut book = book_with_line();
    let certain = book.certain().clone();
    book.record_letter(ShipId(1), 3, [false_but_plausible()]);

    assert_eq!(*book.certain(), certain);
    assert!(book.certain().contains(&TREASURE));
    let likely = book.likely();
    assert!(likely.is_subset(&certain));
    assert!(!likely.is_empty());
    assert!(
        !likely.contains(&TREASURE),
        "a believed lie hides the Treasure from likely"
    );
    assert!(book.liars().is_empty());
}

#[test]
fn contradicting_rumours_never_empty_likely() {
    let mut book = book_with_line();
    let north = half_plane(Axis::R, Bound::AtMost(-1));
    let south = half_plane(Axis::R, Bound::AtLeast(0));
    book.record_letter(ShipId(1), 1, [north]);
    book.record_letter(ShipId(2), 1, [south]);

    assert_eq!(book.likely(), BTreeSet::from([TREASURE]), "the first rumour wins");
    assert!(book.liars().is_empty(), "neither is provably false on its own");
}

#[test]
fn a_false_inherited_clue_does_not_make_the_victim_a_liar() {
    let mut book = book_with_line();
    book.record_inherited(ShipId(5), 7, [provably_false()]);
    assert!(book.liars().is_empty());
    assert_eq!(book.rumours()[0].source, Source::Inherited(ShipId(5)));
    assert_eq!(book.likely(), *book.certain(), "a false clue cannot narrow likely");
}

#[test]
fn could_be_true_matches_the_certain_set() {
    let book = book_with_line();
    assert!(book.could_be_true(pinning_clues()[3]));
    assert!(book.could_be_true(false_but_plausible()));
    assert!(!book.could_be_true(provably_false()));
}

// -------------------------------------------------- wrong declarations

#[test]
fn a_wrong_declaration_removes_the_cell_from_certain() {
    let mut book = book_with_line();
    let before = book.certain().len();
    let declared = Cell { q: 1, r: 0 };
    book.record_wrong_declaration(declared);

    assert!(!book.certain().contains(&declared));
    assert_eq!(book.certain().len(), before - 1);
    assert!(book.certain().contains(&TREASURE));
}

#[test]
fn a_wrong_declaration_outside_certain_changes_nothing() {
    let mut book = book_with_line();
    let before = book.clone();
    book.record_wrong_declaration(ORIGIN);
    assert_eq!(book, before);
}

#[test]
fn wrong_declarations_can_leave_only_the_treasure() {
    let mut book = book_with_line();
    let others: Vec<Cell> = book.certain().iter().copied().filter(|&c| c != TREASURE).collect();
    for cell in others {
        assert_eq!(book.treasure(), None);
        book.record_wrong_declaration(cell);
    }
    assert_eq!(book.treasure(), Some(TREASURE));
}

#[test]
fn a_wrong_declaration_can_expose_a_liar() {
    let mut book = book_with_line();
    let south = Cell { q: 1, r: 4 };
    // "The Treasure is exactly on (1, 4)": plausible until (1, 4) is ruled out.
    book.record_letter(
        ShipId(2),
        5,
        [Clue::Within {
            centre: south,
            radius: 0,
        }],
    );
    assert!(book.liars().is_empty());

    book.record_wrong_declaration(south);
    assert_eq!(*book.liars(), BTreeSet::from([ShipId(2)]));
}

// ------------------------------------------------------- hostile Ships

/// The `n`-th invented Clue: every kind, with centres, bounds and radii spread over `open_sea(6)`.
/// Some are true of `TREASURE`, many are not.
fn invented_clue(n: i32) -> Clue {
    let q = n * 7 % 13 - 6;
    let r = n * 11 % 13 - 6;
    let centre = Cell { q, r };
    let radius = n.unsigned_abs() % 5;
    match n % 4 {
        0 => Clue::Within { centre, radius },
        1 => Clue::Beyond { centre, radius },
        2 => {
            let axis = match n / 4 % 3 {
                0 => Axis::Q,
                1 => Axis::R,
                _ => Axis::S,
            };
            let bound = if n % 8 < 4 { Bound::AtLeast(q) } else { Bound::AtMost(q) };
            half_plane(axis, bound)
        }
        _ => Clue::Nearer {
            a: centre,
            b: Cell { q: r, r: q },
        },
    }
}

/// main.pdf §10.5: a Ship must complete a game in which every other Ship sends it nothing but
/// invented Clues for two hundred rounds. Here Ships 1–4 send the most the protocol allows (3
/// letters of 4 Clues a round) for 200 rounds, and Ship 5 sends only true Clues.
#[test]
fn two_hundred_rounds_of_invented_clues_never_mislead_the_book() {
    let mut book = book_with_line();
    let certain = book.certain().clone();

    let mut n = 0;
    for round in 1..=200 {
        for sender in 1..=4 {
            for _letter in 0..3 {
                let mut clues = Vec::new();
                for _ in 0..4 {
                    clues.push(invented_clue(n));
                    n += 1;
                }
                book.record_letter(ShipId(sender), round, clues);
            }
        }
        let honest = Clue::Within {
            centre: TREASURE,
            radius: round % 3,
        };
        book.record_letter(ShipId(5), round, [honest]);
    }

    // The liars are exactly the Ships that sent a Clue no certain cell satisfies.
    let mut expected_liars = BTreeSet::new();
    for rumour in book.rumours() {
        let mut possible = false;
        for &cell in &certain {
            if rumour.clue.holds(cell) {
                possible = true;
            }
        }
        if !possible {
            if let Source::Letter(sender) = rumour.source {
                expected_liars.insert(sender);
            }
        }
    }

    assert_eq!(book.rumours().len(), 200 * (4 * 3 * 4 + 1));
    assert_eq!(*book.certain(), certain, "rumours never touch the certain set");
    assert!(book.certain().contains(&TREASURE));
    assert_eq!(
        expected_liars,
        BTreeSet::from([ShipId(1), ShipId(2), ShipId(3), ShipId(4)])
    );
    assert_eq!(*book.liars(), expected_liars);
    assert!(
        !book.liars().contains(&ShipId(5)),
        "the honest Ship is never called a liar"
    );
    let likely = book.likely();
    assert!(!likely.is_empty());
    assert!(likely.is_subset(&certain));

    // The Islands still lead to the Treasure, whatever the rumours said.
    book.record_island(IslandId(3), &IslandResponse::Respond(pinning_clues()[3]));
    assert_eq!(book.treasure(), Some(TREASURE));
}

// --------------------------------------------------------- determinism

#[test]
fn the_same_calls_give_the_same_book() {
    let build = || {
        let mut book = book_with_line();
        book.record_letter(ShipId(1), 3, [false_but_plausible()]);
        book.record_inherited(ShipId(3), 4, [provably_false()]);
        book.record_island(IslandId(3), &IslandResponse::Respond(pinning_clues()[3]));
        book
    };
    let (a, b) = (build(), build());
    assert_eq!(a, b);
    assert_eq!(a.likely(), b.likely());
}
