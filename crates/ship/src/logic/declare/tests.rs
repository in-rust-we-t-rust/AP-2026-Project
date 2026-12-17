//! Tests for the choice to start declaring and for the cells to try.
//!
//! The game has 200 rounds and the round being decided is 100 unless said otherwise.
use clue::{Axis, Bound, Clue};
use geometry::{DefaultMap, Terrain};
use islandtrait::island::IslandResponse;
use shared::{IslandId, ShipId};

use super::*;
use crate::knowledge::islands::IslandChart;

const CAP: Round = 200;

/// Ten candidates five rounds away, the next Clue in hand in twelve rounds, no rival near: the
/// hunt would take about fifteen rounds, so the Clue comes first.
fn situation() -> DeclareSituation {
    DeclareSituation {
        round: 100,
        round_cap: CAP,
        candidates: 10,
        to_candidate: Some(5),
        to_clue: Some(12),
        rival_closer: false,
    }
}

// --------------------------------------------------------------- hunt_rounds

#[test]
fn hunt_rounds_adds_the_sail_to_one_round_per_candidate() {
    assert_eq!(hunt_rounds(0, 1), 1);
    assert_eq!(hunt_rounds(5, 10), 15);
    assert_eq!(hunt_rounds(3, 0), 3);
}

#[test]
fn hunt_rounds_saturates_instead_of_overflowing() {
    assert_eq!(hunt_rounds(Round::MAX - 1, 5), Round::MAX);
    assert_eq!(hunt_rounds(0, usize::MAX), Round::MAX);
}

// -------------------------------------------------------------------- choose

#[test]
fn the_base_situation_gets_a_clue_first() {
    assert_eq!(choose(&situation()), DeclareChoice::GetClue);
}

#[test]
fn no_reachable_candidate_never_hunts() {
    let s = DeclareSituation {
        to_candidate: None,
        to_clue: None,
        candidates: 1,
        ..situation()
    };
    assert_eq!(choose(&s), DeclareChoice::GetClue);
}

#[test]
fn no_candidate_left_never_hunts() {
    let s = DeclareSituation {
        candidates: 0,
        to_candidate: Some(0),
        to_clue: None,
        ..situation()
    };
    assert_eq!(choose(&s), DeclareChoice::GetClue);
}

#[test]
fn a_proven_treasure_is_hunted_even_with_a_rival_near_and_a_clue_close() {
    let s = DeclareSituation {
        candidates: 1,
        to_candidate: Some(30),
        to_clue: Some(1),
        rival_closer: true,
        ..situation()
    };
    assert_eq!(choose(&s), DeclareChoice::Hunt);
}

#[test]
fn standing_on_the_proven_treasure_declares() {
    let s = DeclareSituation {
        candidates: 1,
        to_candidate: Some(0),
        ..situation()
    };
    assert_eq!(choose(&s), DeclareChoice::Declare);
}

#[test]
fn no_clue_left_to_get_hunts_even_with_a_rival_near() {
    let s = DeclareSituation {
        to_clue: None,
        rival_closer: true,
        ..situation()
    };
    assert_eq!(choose(&s), DeclareChoice::Hunt);
}

#[test]
fn a_clue_that_comes_in_the_last_round_is_too_late() {
    let s = DeclareSituation {
        round: 190,
        to_clue: Some(10),
        ..situation()
    };
    assert_eq!(choose(&s), DeclareChoice::Hunt);
}

#[test]
fn a_clue_that_comes_one_round_before_the_last_is_still_worth_it() {
    let s = DeclareSituation {
        round: 190,
        to_clue: Some(9),
        ..situation()
    };
    assert_eq!(choose(&s), DeclareChoice::GetClue);
}

#[test]
fn a_round_past_the_cap_hunts() {
    let s = DeclareSituation {
        round: CAP + 5,
        ..situation()
    };
    assert_eq!(choose(&s), DeclareChoice::Hunt);
}

#[test]
fn a_cheaper_hunt_starts_before_the_treasure_is_proven() {
    let s = DeclareSituation {
        to_clue: Some(20),
        ..situation()
    };
    assert_eq!(choose(&s), DeclareChoice::Hunt);
}

#[test]
fn a_hunt_as_long_as_the_clue_starts() {
    let s = DeclareSituation {
        to_clue: Some(15),
        ..situation()
    };
    assert_eq!(choose(&s), DeclareChoice::Hunt);
}

#[test]
fn a_hunt_one_round_longer_than_the_clue_waits() {
    let s = DeclareSituation {
        to_clue: Some(14),
        ..situation()
    };
    assert_eq!(choose(&s), DeclareChoice::GetClue);
}

#[test]
fn a_rival_nearer_to_the_candidates_stops_a_cheaper_hunt() {
    let s = DeclareSituation {
        to_clue: Some(20),
        rival_closer: true,
        ..situation()
    };
    assert_eq!(choose(&s), DeclareChoice::GetClue);
}

#[test]
fn standing_on_a_candidate_declares_when_the_hunt_is_worth_it() {
    let s = DeclareSituation {
        candidates: 3,
        to_candidate: Some(0),
        to_clue: Some(5),
        ..situation()
    };
    assert_eq!(choose(&s), DeclareChoice::Declare);
}

#[test]
fn standing_on_a_candidate_does_not_declare_when_the_clue_is_cheaper() {
    let s = DeclareSituation {
        candidates: 10,
        to_candidate: Some(0),
        to_clue: Some(4),
        ..situation()
    };
    assert_eq!(choose(&s), DeclareChoice::GetClue);
}

#[test]
fn choose_is_deterministic() {
    let s = DeclareSituation {
        to_clue: Some(20),
        ..situation()
    };
    for _ in 0..10 {
        assert_eq!(choose(&s), choose(&s));
    }
}

// ---------------------------------------------------------------- hunt_goals

fn half_plane(axis: Axis, bound: Bound) -> Clue {
    Clue::HalfPlane { axis, bound }
}

/// A book on open water of radius 6 holding three Island Clues (q >= 1, q <= 1, r >= -1): the
/// candidates are the cells of the line q = 1 from r = -1 down to r = 4.
fn book_with_line() -> ClueBook {
    let origin = Cell { q: 0, r: 0 };
    let map = DefaultMap::try_new(6, origin.disc(6).map(|c| (c, Terrain::Clear))).expect("valid map");
    let mut book = ClueBook::new(&map, IslandChart::new(&map).ids());
    let clues = [
        half_plane(Axis::Q, Bound::AtLeast(1)),
        half_plane(Axis::Q, Bound::AtMost(1)),
        half_plane(Axis::R, Bound::AtLeast(-1)),
    ];
    for (id, clue) in (0..).zip(clues) {
        book.record_island(IslandId(id), &IslandResponse::Respond(clue));
    }
    book
}

fn line(from_r: i32, to_r: i32) -> Vec<Cell> {
    let mut cells = Vec::new();
    for r in from_r..=to_r {
        cells.push(Cell { q: 1, r });
    }
    cells
}

#[test]
fn without_rumours_every_certain_cell_is_a_goal() {
    let book = book_with_line();
    assert_eq!(hunt_goals(&book), line(-1, 4));
}

#[test]
fn a_rumour_puts_its_cells_first() {
    let mut book = book_with_line();
    book.record_letter(ShipId(1), 3, [half_plane(Axis::R, Bound::AtLeast(2))]);
    assert_eq!(hunt_goals(&book), line(2, 4));
}

#[test]
fn a_liar_s_rumours_are_ignored() {
    let mut book = book_with_line();
    let no_cell_left = half_plane(Axis::Q, Bound::AtLeast(3));
    book.record_letter(ShipId(1), 3, [half_plane(Axis::R, Bound::AtLeast(2)), no_cell_left]);
    assert_eq!(hunt_goals(&book), line(-1, 4));
}

#[test]
fn once_the_rumoured_cells_are_ruled_out_the_rest_come_back() {
    let mut book = book_with_line();
    book.record_letter(ShipId(1), 3, [half_plane(Axis::R, Bound::AtLeast(2))]);
    for cell in line(2, 4) {
        book.record_wrong_declaration(cell);
    }
    assert_eq!(hunt_goals(&book), line(-1, 1));
}

#[test]
fn every_goal_is_certain() {
    let mut book = book_with_line();
    book.record_letter(ShipId(1), 3, [half_plane(Axis::R, Bound::AtMost(0))]);
    let goals = hunt_goals(&book);
    assert_ne!(goals, Vec::new());
    for cell in &goals {
        assert!(book.certain().contains(cell));
    }
}

#[test]
fn no_goal_once_every_cell_is_ruled_out() {
    let mut book = book_with_line();
    for cell in line(-1, 4) {
        book.record_wrong_declaration(cell);
    }
    assert_eq!(hunt_goals(&book), Vec::<Cell>::new());
}
