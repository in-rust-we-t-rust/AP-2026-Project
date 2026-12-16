//! Tests for the mooring choice and the berth memory.
//!
//! The game has 200 rounds unless said otherwise, so [`patience`] is 20.
use clue::{Axis, Bound};

use super::*;

const CAP: Round = 200;
const ISLAND: IslandId = IslandId(1);
const OTHER: IslandId = IslandId(2);

fn weak() -> Clue {
    Clue::HalfPlane {
        axis: Axis::Q,
        bound: Bound::AtLeast(-3),
    }
}

fn sharp() -> Clue {
    Clue::HalfPlane {
        axis: Axis::Q,
        bound: Bound::AtLeast(1),
    }
}

/// A Ship moored and safe in round 100, with nothing asked yet and other Islands left.
fn situation(answer: Answer) -> MooredSituation {
    MooredSituation {
        round: 100,
        round_cap: CAP,
        treasure_known: false,
        in_danger: false,
        full_strength: false,
        answer,
        other_islands_left: true,
    }
}

fn waiting_until(ready_at: Round) -> MooredSituation {
    situation(Answer::Waiting { ready_at })
}

// ------------------------------------------------------------------ patience

#[test]
fn patience_is_a_tenth_of_the_game() {
    assert_eq!(patience(200), 20);
    assert_eq!(patience(1000), 100);
    assert_eq!(patience(105), 10);
}

#[test]
fn patience_is_never_zero() {
    assert_eq!(patience(9), 1);
    assert_eq!(patience(0), 1);
}

// ------------------------------------------------------------------- choose

#[test]
fn a_proven_treasure_beats_everything() {
    let mut s = waiting_until(101);
    s.treasure_known = true;
    s.in_danger = true;
    assert_eq!(choose(&s), MooredChoice::Leave);
    let mut s = situation(Answer::NotAsked);
    s.treasure_known = true;
    assert_eq!(choose(&s), MooredChoice::Leave);
}

#[test]
fn danger_makes_the_ship_leave() {
    let mut s = waiting_until(101);
    s.in_danger = true;
    assert_eq!(choose(&s), MooredChoice::Leave);
    let mut s = situation(Answer::NotAsked);
    s.in_danger = true;
    assert_eq!(choose(&s), MooredChoice::Leave);
}

#[test]
fn a_full_strength_clue_already_held_makes_the_ship_leave() {
    let mut s = situation(Answer::NotAsked);
    s.full_strength = true;
    assert_eq!(choose(&s), MooredChoice::Leave);
}

#[test]
fn nothing_more_refused_and_repeated_make_the_ship_leave() {
    assert_eq!(choose(&situation(Answer::NothingMore)), MooredChoice::Leave);
    assert_eq!(choose(&situation(Answer::Refused)), MooredChoice::Leave);
    assert_eq!(choose(&situation(Answer::Repeated(weak()))), MooredChoice::Leave);
}

#[test]
fn a_new_stay_starts_by_asking() {
    assert_eq!(choose(&situation(Answer::NotAsked)), MooredChoice::Ask);
}

#[test]
fn a_clue_not_known_to_be_full_strength_is_asked_again() {
    assert_eq!(choose(&situation(Answer::Clue(weak()))), MooredChoice::Ask);
}

#[test]
fn the_ship_waits_while_the_island_asks_it_to() {
    assert_eq!(choose(&waiting_until(105)), MooredChoice::Wait);
}

#[test]
fn the_ship_asks_when_the_wait_is_over() {
    assert_eq!(choose(&waiting_until(100)), MooredChoice::Ask);
    assert_eq!(choose(&waiting_until(90)), MooredChoice::Ask);
}

#[test]
fn a_wait_ending_on_the_last_round_is_worth_it() {
    let mut s = waiting_until(CAP);
    s.round = CAP - 5;
    s.other_islands_left = false;
    assert_eq!(choose(&s), MooredChoice::Wait);
}

#[test]
fn a_wait_ending_after_the_last_round_is_not() {
    let mut s = waiting_until(CAP + 1);
    s.round = CAP - 5;
    s.other_islands_left = false;
    assert_eq!(choose(&s), MooredChoice::Leave);
}

#[test]
fn a_wait_of_exactly_patience_rounds_is_accepted() {
    assert_eq!(choose(&waiting_until(100 + patience(CAP))), MooredChoice::Wait);
}

#[test]
fn a_longer_wait_sends_the_ship_to_the_other_islands_first() {
    assert_eq!(choose(&waiting_until(100 + patience(CAP) + 1)), MooredChoice::Leave);
}

#[test]
fn a_long_wait_is_accepted_when_no_other_island_is_left() {
    let mut s = waiting_until(100 + patience(CAP) + 1);
    s.other_islands_left = false;
    assert_eq!(choose(&s), MooredChoice::Wait);
}

#[test]
fn patience_follows_the_length_of_the_game() {
    // 30 rounds: too long in a 200-round game, fine in a 1000-round one.
    let mut s = waiting_until(130);
    assert_eq!(choose(&s), MooredChoice::Leave);
    s.round_cap = 1000;
    assert_eq!(choose(&s), MooredChoice::Wait);
}

#[test]
fn the_same_situation_always_gives_the_same_choice() {
    let s = waiting_until(110);
    let first = choose(&s);
    for _ in 0..100 {
        assert_eq!(choose(&s), first);
    }
}

// ------------------------------------------------------------------- berths

#[test]
fn new_berths_are_not_moored() {
    let berths = Berths::new();
    assert_eq!(berths.moored_at(), None);
    assert_eq!(berths.answer(), None);
    assert_eq!(berths.refused_at(ISLAND), None);
}

#[test]
fn mooring_starts_a_stay_with_nothing_asked() {
    let mut berths = Berths::new();
    berths.record_moored(ISLAND);
    assert_eq!(berths.moored_at(), Some(ISLAND));
    assert_eq!(berths.answer(), Some(Answer::NotAsked));
}

#[test]
fn wait_n_is_ready_n_rounds_later() {
    let mut berths = Berths::new();
    berths.record_moored(ISLAND);
    berths.record_answer(ISLAND, 50, &IslandResponse::Wait(7));
    assert_eq!(berths.answer(), Some(Answer::Waiting { ready_at: 57 }));
}

#[test]
fn wait_zero_lets_the_ship_ask_next_round() {
    let mut berths = Berths::new();
    berths.record_moored(ISLAND);
    berths.record_answer(ISLAND, 50, &IslandResponse::Wait(0));
    let mut s = situation(berths.answer().expect("moored"));
    s.round = 51;
    assert_eq!(choose(&s), MooredChoice::Ask);
}

#[test]
fn a_huge_wait_does_not_overflow_and_sends_the_ship_away() {
    let mut berths = Berths::new();
    berths.record_moored(ISLAND);
    berths.record_answer(ISLAND, 50, &IslandResponse::Wait(u32::MAX));
    assert_eq!(berths.answer(), Some(Answer::Waiting { ready_at: Round::MAX }));
    let mut s = situation(berths.answer().expect("moored"));
    s.round = 51;
    assert_eq!(choose(&s), MooredChoice::Leave);
}

#[test]
fn a_new_wait_after_a_weak_clue_is_recorded() {
    let mut berths = Berths::new();
    berths.record_moored(ISLAND);
    berths.record_answer(ISLAND, 10, &IslandResponse::Respond(weak()));
    assert_eq!(berths.answer(), Some(Answer::Clue(weak())));
    berths.record_answer(ISLAND, 11, &IslandResponse::Wait(4));
    assert_eq!(berths.answer(), Some(Answer::Waiting { ready_at: 15 }));
}

#[test]
fn a_sharper_clue_is_not_a_repeat() {
    let mut berths = Berths::new();
    berths.record_moored(ISLAND);
    berths.record_answer(ISLAND, 10, &IslandResponse::Respond(weak()));
    berths.record_answer(ISLAND, 11, &IslandResponse::Respond(sharp()));
    assert_eq!(berths.answer(), Some(Answer::Clue(sharp())));
}

#[test]
fn the_same_clue_twice_in_a_row_is_a_repeat() {
    let mut berths = Berths::new();
    berths.record_moored(ISLAND);
    berths.record_answer(ISLAND, 10, &IslandResponse::Respond(weak()));
    berths.record_answer(ISLAND, 11, &IslandResponse::Respond(weak()));
    assert_eq!(berths.answer(), Some(Answer::Repeated(weak())));
}

#[test]
fn the_same_clue_after_a_wait_is_not_a_repeat() {
    let mut berths = Berths::new();
    berths.record_moored(ISLAND);
    berths.record_answer(ISLAND, 10, &IslandResponse::Respond(weak()));
    berths.record_answer(ISLAND, 11, &IslandResponse::Wait(2));
    berths.record_answer(ISLAND, 13, &IslandResponse::Respond(weak()));
    assert_eq!(berths.answer(), Some(Answer::Clue(weak())));
}

#[test]
fn nothing_more_is_recorded() {
    let mut berths = Berths::new();
    berths.record_moored(ISLAND);
    berths.record_answer(ISLAND, 10, &IslandResponse::NothingMore);
    assert_eq!(berths.answer(), Some(Answer::NothingMore));
}

#[test]
fn leaving_forgets_the_wait() {
    let mut berths = Berths::new();
    berths.record_moored(ISLAND);
    berths.record_answer(ISLAND, 10, &IslandResponse::Wait(5));
    berths.record_left();
    assert_eq!(berths.moored_at(), None);
    assert_eq!(berths.answer(), None);
    berths.record_moored(ISLAND);
    assert_eq!(berths.answer(), Some(Answer::NotAsked));
}

#[test]
fn a_refusal_is_remembered_after_leaving() {
    let mut berths = Berths::new();
    berths.record_moored(ISLAND);
    berths.record_answer(ISLAND, 10, &IslandResponse::Refused);
    assert_eq!(berths.answer(), Some(Answer::Refused));
    berths.record_left();
    assert_eq!(berths.refused_at(ISLAND), Some(10));
    assert_eq!(berths.refused_at(OTHER), None);
}

#[test]
fn a_clue_clears_the_refusal() {
    let mut berths = Berths::new();
    berths.record_moored(ISLAND);
    berths.record_answer(ISLAND, 10, &IslandResponse::Refused);
    berths.record_left();
    berths.record_moored(ISLAND);
    berths.record_answer(ISLAND, 30, &IslandResponse::Respond(weak()));
    assert_eq!(berths.refused_at(ISLAND), None);
}

#[test]
fn an_answer_without_a_moored_event_starts_the_stay() {
    let mut berths = Berths::new();
    berths.record_answer(OTHER, 10, &IslandResponse::Wait(3));
    assert_eq!(berths.moored_at(), Some(OTHER));
    assert_eq!(berths.answer(), Some(Answer::Waiting { ready_at: 13 }));
}

#[test]
fn an_answer_from_another_island_starts_a_new_stay() {
    let mut berths = Berths::new();
    berths.record_moored(ISLAND);
    berths.record_answer(ISLAND, 10, &IslandResponse::Respond(weak()));
    berths.record_answer(OTHER, 20, &IslandResponse::Respond(weak()));
    assert_eq!(berths.moored_at(), Some(OTHER));
    assert_eq!(berths.answer(), Some(Answer::Clue(weak())));
}
