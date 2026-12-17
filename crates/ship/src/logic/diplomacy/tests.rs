//! Tests of the diplomacy module.

use super::*;
use geometry::{DefaultMap, Terrain};
use islandtrait::island::IslandResponse;
use shared::IslandId;
use std::collections::BTreeMap;
use views::{EntityId, KeyedSource};

const ME: ShipId = ShipId(0);

fn cell(q: i32, r: i32) -> Cell {
    Cell { q, r }
}

/// Radius-6 sea of clear water, with `cliffs` as land.
fn sea(cliffs: &[Cell]) -> DefaultMap {
    let terrain = cell(0, 0)
        .disc(6)
        .map(|c| {
            (
                c,
                if cliffs.contains(&c) {
                    Terrain::Cliff
                } else {
                    Terrain::Clear
                },
            )
        })
        .collect::<Vec<_>>();
    DefaultMap::try_new(6, terrain).expect("valid map")
}

fn sight(ally: Option<ShipId>, ships: &[(u8, i32, i32)]) -> Sight {
    Sight {
        position: cell(0, 0),
        hull: 3,
        ally,
        ships: ships.iter().map(|&(id, q, r)| (ShipId(id), cell(q, r))).collect(),
    }
}

fn diplo() -> Diplomacy {
    let mut d = Diplomacy::new(ME, &Params::default());
    d.set_alliances(true);
    d
}

/// A book where `liars` have sent a Clue that is provably false.
fn book_with_liars(map: &DefaultMap, liars: &[u8]) -> ClueBook {
    let mut book = ClueBook::new(map, [IslandId(0)]);
    // The Treasure is further than 2 from the origin: "within 1 of the origin" is a lie.
    let island = Clue::Beyond {
        centre: cell(0, 0),
        radius: 2,
    };
    book.record_island(IslandId(0), &IslandResponse::Respond(island));
    let lie = Clue::Within {
        centre: cell(0, 0),
        radius: 1,
    };
    for &id in liars {
        book.record_letter(ShipId(id), 1, [lie]);
    }
    assert_eq!(book.liars().len(), liars.len());
    book
}

fn plain_book(map: &DefaultMap) -> ClueBook {
    ClueBook::new(map, [IslandId(0)])
}

fn betrayed_by(by: u8) -> Event {
    Event::AllianceBroken {
        by: ShipId(by),
        with: ME,
    }
}

fn fired_at_me(by: u8) -> Event {
    Event::Fired {
        by: ShipId(by),
        target: ME,
    }
}

fn wind() -> WindTable {
    WindTable::new(7, 200)
}

fn decide(d: &mut Diplomacy, map: &DefaultMap, round: Round, sight: &Sight, book: &ClueBook) -> Decision {
    d.decide(map, &wind(), round, sight, book)
}

// ---- alliances and letters -------------------------------------------------

#[test]
fn blacklisted_ally_is_broken() {
    let map = sea(&[]);
    let book = book_with_liars(&map, &[3]);
    let out = decide(&mut diplo(), &map, 1, &sight(Some(ShipId(3)), &[]), &book);
    assert_eq!(out.action, Some(Action::BreakAlliance));
}

#[test]
fn accepts_proposer_from_tag_and_forgets_it_on_rejection() {
    let map = sea(&[]);
    let book = plain_book(&map);
    let s = sight(None, &[]);
    let mut d = diplo();
    let tagged = Delivered {
        round: 1,
        from: ShipId(2),
        clues: vec![],
        text: format!("{ALLIANCE_TAG} let's ally"),
    };
    d.observe(1, &[], &[tagged], None);
    assert_eq!(
        decide(&mut d, &map, 2, &s, &book).action,
        Some(Action::AcceptAlliance { proposer: ShipId(2) })
    );
    d.observe(2, &[], &[], Some(Rejection::NoSuchProposal));
    let next = decide(&mut d, &map, 3, &s, &book).action;
    assert!(!matches!(next, Some(Action::AcceptAlliance { .. })));
}

#[test]
fn never_accepts_a_liar_s_proposal() {
    let map = sea(&[]);
    let book = book_with_liars(&map, &[2]);
    let mut d = diplo();
    let tagged = Delivered {
        round: 1,
        from: ShipId(2),
        clues: vec![],
        text: ALLIANCE_TAG.to_string(),
    };
    d.observe(1, &[], &[tagged], None);
    assert_eq!(decide(&mut d, &map, 2, &sight(None, &[]), &book).action, None);
}

#[test]
fn outbox_respects_limits_and_skips_liars() {
    let map = sea(&[]);
    let book = book_with_liars(&map, &[4]);
    let clue = Clue::Within {
        centre: cell(5, 0),
        radius: 2,
    };
    let mut d = diplo();
    d.say(ME, vec![clue], "to myself");
    d.say(ShipId(4), vec![clue], "to a liar");
    for _ in 0..5 {
        d.say(ShipId(1), vec![clue; 9], &"x".repeat(999));
    }
    let out = decide(&mut d, &map, 1, &sight(None, &[]), &book).outbox;
    assert_eq!(out.letters().len(), MAX_LETTERS - 1);
    assert!(out.letters().iter().all(|l| l.to == ShipId(1)));
    assert!(out.letters().iter().all(|l| l.clues.len() <= MAX_CLUES_PER_LETTER));
    assert!(
        out.letters()
            .iter()
            .all(|l| l.text.chars().count() <= MAX_CHARS_PER_LETTER)
    );
}

#[test]
fn letters_are_added_to_the_brain_outbox_until_it_is_full() {
    let map = sea(&[]);
    let book = plain_book(&map);
    let mut d = diplo();
    for to in 1..=3 {
        d.say(ShipId(to), vec![], "hi");
    }
    let decision = decide(&mut d, &map, 1, &sight(None, &[]), &book);
    let mut brain = Outbox::new();
    brain.push(ShipId(5), vec![], "mine".to_string()).expect("room");
    decision.add_letters_to(&mut brain);
    assert_eq!(brain.letters().len(), MAX_LETTERS);
    assert_eq!(brain.letters()[0].to, ShipId(5));
}

// ---- bombardment -------------------------------------------------------------

#[test]
fn neutral_ship_is_left_alone_unless_aggressive() {
    let map = sea(&[]);
    let book = plain_book(&map);
    let s = sight(None, &[(1, 1, 0)]);
    let mut d = diplo();
    assert_eq!(decide(&mut d, &map, 1, &s, &book).action, None);
    d.set_posture(Posture::Aggressive);
    assert_eq!(
        decide(&mut d, &map, 2, &s, &book).action,
        Some(Action::Bombard { target: ShipId(1) })
    );
}

#[test]
fn peaceful_fires_only_at_aggressors() {
    let map = sea(&[]);
    let mut d = diplo();
    d.set_posture(Posture::Peaceful);
    let betrayal = Event::AllianceBroken {
        by: ShipId(1),
        with: ME,
    };
    d.observe(1, &[betrayal], &[], None);
    assert_eq!(
        decide(&mut d, &map, 2, &sight(None, &[(1, 1, 0)]), &plain_book(&map)).action,
        None
    );
}

#[test]
fn bombards_who_broke_an_alliance_with_us() {
    let map = sea(&[]);
    let mut d = diplo();
    let betrayal = Event::AllianceBroken {
        by: ShipId(1),
        with: ME,
    };
    d.observe(1, &[betrayal], &[], None);
    let out = decide(&mut d, &map, 2, &sight(None, &[(1, 1, 0)]), &plain_book(&map));
    assert_eq!(out.action, Some(Action::Bombard { target: ShipId(1) }));
}

#[test]
fn bombards_a_liar_of_the_clue_book_in_range() {
    let map = sea(&[]);
    let book = book_with_liars(&map, &[1]);
    let out = decide(&mut diplo(), &map, 2, &sight(None, &[(1, 1, 0)]), &book);
    assert_eq!(out.action, Some(Action::Bombard { target: ShipId(1) }));
}

#[test]
fn never_bombards_the_ally() {
    let map = sea(&[]);
    let mut d = diplo();
    d.set_posture(Posture::Aggressive);
    let s = sight(Some(ShipId(1)), &[(1, 1, 0), (2, 0, 1)]);
    let out = decide(&mut d, &map, 1, &s, &plain_book(&map));
    assert_eq!(out.action, Some(Action::Bombard { target: ShipId(2) }));
}

#[test]
fn a_new_alliance_forgives_the_past() {
    let map = sea(&[]);
    let book = plain_book(&map);
    let mut d = diplo();
    d.observe(1, &[fired_at_me(1)], &[], None);
    let out = decide(&mut d, &map, 2, &sight(Some(ShipId(1)), &[(1, 1, 0)]), &book);
    assert_eq!(out.action, None);
}

#[test]
fn at_the_edge_of_range_it_fires_only_at_a_ship_that_stayed_put() {
    let map = sea(&[]);
    let book = plain_book(&map);
    let s = sight(None, &[(1, 2, 0)]);
    let mut d = diplo();
    d.observe(1, &[betrayed_by(1)], &[], None);
    // Distance 2 = bombard range: it could step out of range before the shot.
    assert_eq!(decide(&mut d, &map, 1, &s, &book).action, None);
    // Same cell as last round: it is moored or cornered.
    assert_eq!(
        decide(&mut d, &map, 2, &s, &book).action,
        Some(Action::Bombard { target: ShipId(1) })
    );
    // It moved: the previous observation no longer says anything.
    let moved = sight(None, &[(1, 0, 2)]);
    assert_eq!(decide(&mut d, &map, 3, &moved, &book).action, None);
}

#[test]
fn out_of_range_and_hidden_targets_are_ignored() {
    let map = sea(&[]);
    let mut d = diplo();
    d.observe(1, &[betrayed_by(1)], &[], None);
    let far = sight(None, &[(1, 3, 0)]);
    assert_eq!(decide(&mut d, &map, 1, &far, &plain_book(&map)).action, None);

    // Range 3, but a cliff sits between us and the target.
    let params = Params::default().with_bombard_range(3);
    let mut d = Diplomacy::new(ME, &params);
    d.observe(1, &[betrayed_by(1)], &[], None);
    let cliff = sea(&[cell(1, 0)]);
    let hidden = sight(None, &[(1, 2, 0)]);
    assert_eq!(decide(&mut d, &cliff, 1, &hidden, &plain_book(&cliff)).action, None);
}

#[test]
fn finishing_a_wounded_ship_comes_first() {
    let map = sea(&[]);
    let mut d = diplo();
    let events = [
        fired_at_me(1),
        fired_at_me(2),
        Event::Hit {
            target: ShipId(2),
            hull_left: 1,
        },
    ];
    d.observe(1, &events, &[], None);
    let out = decide(
        &mut d,
        &map,
        2,
        &sight(None, &[(1, 1, 0), (2, 0, 1)]),
        &plain_book(&map),
    );
    assert_eq!(out.action, Some(Action::Bombard { target: ShipId(2) }));
}

#[test]
fn an_old_hull_reading_is_not_trusted() {
    let map = sea(&[]);
    let mut d = diplo();
    let events = [
        betrayed_by(1),
        betrayed_by(2),
        Event::Hit {
            target: ShipId(2),
            hull_left: 1,
        },
    ];
    d.observe(1, &events, &[], None);
    // Ten rounds later the wound may have been repaired: ties go to the lowest id.
    let out = decide(
        &mut d,
        &map,
        11,
        &sight(None, &[(1, 1, 0), (2, 0, 1)]),
        &plain_book(&map),
    );
    assert_eq!(out.action, Some(Action::Bombard { target: ShipId(1) }));
}

#[test]
fn sunk_ships_are_not_targets() {
    let map = sea(&[]);
    let mut d = diplo();
    let events = [
        betrayed_by(1),
        Event::Sunk {
            ship: ShipId(1),
            by: None,
        },
    ];
    d.observe(1, &events, &[], None);
    let out = decide(&mut d, &map, 2, &sight(None, &[(1, 1, 0)]), &plain_book(&map));
    assert_eq!(out.action, None);
}

#[test]
fn target_has_sunk_rejection_stops_the_shots() {
    let map = sea(&[]);
    let book = plain_book(&map);
    let s = sight(None, &[(1, 1, 0)]);
    let mut d = diplo();
    d.observe(1, &[betrayed_by(1)], &[], None);
    assert!(decide(&mut d, &map, 2, &s, &book).action.is_some());
    d.observe(2, &[], &[], Some(Rejection::TargetHasSunk));
    assert_eq!(decide(&mut d, &map, 3, &s, &book).action, None);
}

// ---- reading the view ------------------------------------------------------

#[derive(Debug)]
struct Positions([Option<Cell>; 6]);

impl KeyedSource for Positions {
    type Key = ShipId;
    type Value = Option<Cell>;

    fn iter(&self) -> Box<dyn Iterator<Item = (ShipId, &Option<Cell>)> + '_> {
        Box::new(self.0.iter().enumerate().map(|(i, c)| (ShipId::from_index(i), c)))
    }

    fn get(&self, key: ShipId) -> &Option<Cell> {
        &self.0[key.index()]
    }
}

#[test]
fn sight_is_read_from_the_view() {
    let mut positions = [None; 6];
    positions[1] = Some(cell(1, 0));
    let view = ShipView {
        ship_position: Box::new(Positions(positions)),
        ship_status: ShipStatus::Afloat {
            position: cell(0, 0),
            hull: 2,
            moored: false,
            ally: Some(ShipId(4)),
            owned_clues: BTreeSet::new(),
        },
    };
    let s = Sight::from_view(&view).expect("afloat");
    assert_eq!(s.hull, 2);
    assert_eq!(s.ally, Some(ShipId(4)));
    assert_eq!(s.ships, BTreeMap::from([(ShipId(1), cell(1, 0))]));

    let sunk = ShipView {
        ship_position: Box::new(Positions([None; 6])),
        ship_status: ShipStatus::Sunk {
            sunk_round: 3,
            full_strength_clues_at_sinking: 0,
        },
    };
    assert!(Sight::from_view(&sunk).is_none());
}

// ---- proposing an alliance ---------------------------------------------------

fn hello_from(from: u8) -> Delivered {
    Delivered {
        round: 1,
        from: ShipId(from),
        clues: vec![],
        text: "hello".to_string(),
    }
}

#[test]
fn proposes_to_a_ship_that_wrote_to_us_and_writes_the_tag() {
    let map = sea(&[]);
    let mut d = diplo();
    d.observe(1, &[], &[hello_from(2)], None);
    let out = decide(&mut d, &map, 2, &sight(None, &[]), &plain_book(&map));
    assert_eq!(out.action, Some(Action::ProposeAlliance { to: ShipId(2) }));
    let letters = out.outbox.letters();
    assert_eq!(letters.len(), 1);
    assert_eq!(letters[0].to, ShipId(2));
    assert_eq!(letters[0].text, ALLIANCE_TAG);
}

#[test]
fn does_not_propose_to_somebody_who_never_wrote() {
    let map = sea(&[]);
    let out = decide(&mut diplo(), &map, 2, &sight(None, &[(1, 1, 0)]), &plain_book(&map));
    assert_eq!(out.action, None);
}

#[test]
fn does_not_propose_to_a_liar_an_aggressor_or_a_betrayer() {
    let map = sea(&[]);
    let s = sight(None, &[]);
    let liar_book = book_with_liars(&map, &[2]);
    let mut d = diplo();
    d.observe(1, &[], &[hello_from(2)], None);
    assert_eq!(decide(&mut d, &map, 2, &s, &liar_book).action, None);

    let mut d = diplo();
    d.observe(1, &[fired_at_me(3)], &[hello_from(3)], None);
    assert_eq!(decide(&mut d, &map, 2, &s, &plain_book(&map)).action, None);

    let mut d = diplo();
    let betrayal = Event::AllianceBroken {
        by: ShipId(4),
        with: ME,
    };
    d.observe(1, &[betrayal], &[hello_from(4)], None);
    assert_eq!(decide(&mut d, &map, 2, &s, &plain_book(&map)).action, None);
}

#[test]
fn stale_contact_is_not_enough() {
    let map = sea(&[]);
    let mut d = diplo();
    d.observe(1, &[], &[hello_from(2)], None);
    let out = decide(
        &mut d,
        &map,
        1 + FRIENDLY_ROUNDS + 1,
        &sight(None, &[]),
        &plain_book(&map),
    );
    assert_eq!(out.action, None);
}

#[test]
fn proposals_are_spaced_out_and_not_repeated_to_the_same_ship() {
    let map = sea(&[]);
    let book = plain_book(&map);
    let s = sight(None, &[]);
    let mut d = diplo();
    d.observe(1, &[], &[hello_from(2)], None);
    assert_eq!(
        decide(&mut d, &map, 2, &s, &book).action,
        Some(Action::ProposeAlliance { to: ShipId(2) })
    );
    // Somebody else writes right after: wait for the cooldown.
    d.observe(2, &[], &[hello_from(2), hello_from(3)], None);
    assert_eq!(decide(&mut d, &map, 3, &s, &book).action, None);
    // Cooldown over: ship 3 has not been asked yet, ship 2 has.
    d.observe(6, &[], &[hello_from(2), hello_from(3)], None);
    assert_eq!(
        decide(&mut d, &map, 2 + PROPOSAL_COOLDOWN, &s, &book).action,
        Some(Action::ProposeAlliance { to: ShipId(3) })
    );
    // Both asked: nobody to ask until REPROPOSE_AFTER has passed.
    d.observe(12, &[], &[hello_from(2), hello_from(3)], None);
    assert_eq!(decide(&mut d, &map, 13, &s, &book).action, None);
    d.observe(30, &[], &[hello_from(2), hello_from(3)], None);
    assert!(matches!(
        decide(&mut d, &map, 31, &s, &book).action,
        Some(Action::ProposeAlliance { .. })
    ));
}

#[test]
fn accepting_comes_before_proposing() {
    let map = sea(&[]);
    let mut d = diplo();
    let tagged = Delivered {
        round: 1,
        from: ShipId(3),
        clues: vec![],
        text: ALLIANCE_TAG.to_string(),
    };
    d.observe(1, &[], &[hello_from(2), tagged], None);
    let out = decide(&mut d, &map, 2, &sight(None, &[]), &plain_book(&map));
    assert_eq!(out.action, Some(Action::AcceptAlliance { proposer: ShipId(3) }));
}

#[test]
fn no_proposal_while_allied() {
    let map = sea(&[]);
    let mut d = diplo();
    d.observe(1, &[], &[hello_from(2)], None);
    let out = decide(&mut d, &map, 2, &sight(Some(ShipId(4)), &[]), &plain_book(&map));
    assert_eq!(out.action, None);
}

#[test]
fn the_tag_letter_survives_a_full_outbox() {
    let map = sea(&[]);
    let mut d = diplo();
    d.observe(1, &[], &[hello_from(2)], None);
    for to in 3..=5 {
        d.say(ShipId(to), vec![], "hi");
    }
    let out = decide(&mut d, &map, 2, &sight(None, &[]), &plain_book(&map));
    let letters = out.outbox.letters();
    assert_eq!(letters.len(), MAX_LETTERS);
    assert_eq!(letters[0].to, ShipId(2));
    assert_eq!(letters[0].text, ALLIANCE_TAG);
}

#[test]
fn a_proposal_to_a_sunk_ship_is_not_repeated() {
    let map = sea(&[]);
    let book = plain_book(&map);
    let s = sight(None, &[]);
    let mut d = diplo();
    d.observe(1, &[], &[hello_from(2)], None);
    assert!(decide(&mut d, &map, 2, &s, &book).action.is_some());
    d.observe(2, &[], &[hello_from(2)], Some(Rejection::TargetHasSunk));
    assert_eq!(decide(&mut d, &map, 2 + REPROPOSE_AFTER, &s, &book).action, None);
}

#[test]
fn alliances_are_off_by_default() {
    let map = sea(&[]);
    let book = plain_book(&map);
    let s = sight(None, &[]);
    let mut d = Diplomacy::new(ME, &Params::default());
    let tagged = Delivered {
        round: 1,
        from: ShipId(3),
        clues: vec![],
        text: ALLIANCE_TAG.to_string(),
    };
    d.observe(1, &[], &[hello_from(2), tagged], None);
    let out = decide(&mut d, &map, 2, &s, &book);
    assert_eq!(out.action, None);
    assert_eq!(out.outbox.letters().len(), 0);
}

#[test]
fn war_and_liars_work_with_alliances_off() {
    let map = sea(&[]);
    let mut d = Diplomacy::new(ME, &Params::default());
    d.observe(1, &[betrayed_by(1)], &[], None);
    let out = decide(&mut d, &map, 2, &sight(None, &[(1, 1, 0)]), &plain_book(&map));
    assert_eq!(out.action, Some(Action::Bombard { target: ShipId(1) }));
    let book = book_with_liars(&map, &[3]);
    let out = decide(&mut d, &map, 3, &sight(Some(ShipId(3)), &[]), &book);
    assert_eq!(out.action, Some(Action::BreakAlliance));
}

// ---- running away ------------------------------------------------------------

/// The cell the Ship moved to, if it moved
fn moved_to(action: Option<Action>) -> Option<Cell> {
    match action {
        Some(Action::Move { to }) => Some(to),
        _ => None,
    }
}

#[test]
fn runs_away_from_who_fired_at_us() {
    let map = sea(&[]);
    let mut d = diplo();
    d.observe(1, &[fired_at_me(1)], &[], None);
    let out = decide(&mut d, &map, 2, &sight(None, &[(1, 1, 0)]), &plain_book(&map));
    let to = moved_to(out.action).expect("it runs");
    // Whatever course the wind shuts, the other two courses away from (1, 0) end 2 cells from it.
    assert_eq!(to.distance(cell(1, 0)), 2);
    assert!(cell(0, 0).neighbours().contains(&to));
}

#[test]
fn runs_from_the_nearest_of_several_attackers() {
    let map = sea(&[]);
    let mut d = diplo();
    d.observe(1, &[fired_at_me(1), fired_at_me(2)], &[], None);
    let out = decide(
        &mut d,
        &map,
        2,
        &sight(None, &[(1, 1, 0), (2, 0, 2)]),
        &plain_book(&map),
    );
    let to = moved_to(out.action).expect("it runs");
    let nearest = |c: Cell| c.distance(cell(1, 0)).min(c.distance(cell(0, 2)));
    assert!(nearest(to) >= nearest(cell(0, 0)));
}

#[test]
fn never_runs_into_an_occupied_cell_or_land() {
    let map = sea(&[cell(-1, 1)]);
    let mut d = diplo();
    d.observe(1, &[fired_at_me(1)], &[], None);
    // The attacker is east; west is taken by a Ship and south-west is a cliff.
    let s = sight(None, &[(1, 1, 0), (2, -1, 0)]);
    let out = decide(&mut d, &map, 2, &s, &plain_book(&map));
    let to = moved_to(out.action).expect("it runs");
    assert_ne!(to, cell(-1, 0));
    assert_ne!(to, cell(-1, 1));
    assert_ne!(to, cell(1, 0));
}

#[test]
fn holds_when_it_cannot_move_at_all() {
    let cliffs: Vec<Cell> = cell(0, 0).neighbours().to_vec();
    let map = sea(&cliffs);
    let mut d = diplo();
    d.observe(1, &[fired_at_me(1)], &[], None);
    let out = decide(&mut d, &map, 2, &sight(None, &[(1, 2, 0)]), &plain_book(&map));
    assert_eq!(out.action, Some(Action::Hold));
}

#[test]
fn does_not_run_from_an_attacker_it_cannot_see() {
    let map = sea(&[]);
    let mut d = diplo();
    d.observe(1, &[fired_at_me(4)], &[], None);
    let out = decide(&mut d, &map, 2, &sight(None, &[(1, 1, 0)]), &plain_book(&map));
    assert_eq!(out.action, None);
}

#[test]
fn does_not_run_without_an_attack() {
    let map = sea(&[]);
    let mut d = diplo();
    d.observe(1, &[betrayed_by(1)], &[], None);
    let out = decide(&mut d, &map, 2, &sight(None, &[(1, 1, 0)]), &plain_book(&map));
    assert_eq!(out.action, Some(Action::Bombard { target: ShipId(1) }));
}

#[test]
fn a_finishing_shot_beats_running() {
    let map = sea(&[]);
    let mut d = diplo();
    let hit = Event::Hit {
        target: ShipId(1),
        hull_left: 1,
    };
    d.observe(1, &[fired_at_me(1), hit], &[], None);
    let out = decide(&mut d, &map, 2, &sight(None, &[(1, 1, 0)]), &plain_book(&map));
    assert_eq!(out.action, Some(Action::Bombard { target: ShipId(1) }));
}

#[test]
fn an_aggressive_ship_stays_and_fights() {
    let map = sea(&[]);
    let mut d = diplo();
    d.set_posture(Posture::Aggressive);
    d.observe(1, &[fired_at_me(1)], &[], None);
    let out = decide(&mut d, &map, 2, &sight(None, &[(1, 1, 0)]), &plain_book(&map));
    assert_eq!(out.action, Some(Action::Bombard { target: ShipId(1) }));
}

#[test]
fn runs_again_when_the_attacker_comes_back_into_sight() {
    let map = sea(&[]);
    let book = plain_book(&map);
    let mut d = diplo();
    d.observe(1, &[fired_at_me(1)], &[], None);
    assert_eq!(decide(&mut d, &map, 2, &sight(None, &[]), &book).action, None);
    assert!(moved_to(decide(&mut d, &map, 30, &sight(None, &[(1, 2, 0)]), &book).action).is_some());
}

#[test]
fn never_shoots_back_at_an_attacker_it_can_run_from() {
    let map = sea(&[]);
    let mut d = diplo();
    d.observe(1, &[fired_at_me(1)], &[], None);
    let out = decide(&mut d, &map, 2, &sight(None, &[(1, 1, 0)]), &plain_book(&map));
    assert!(matches!(out.action, Some(Action::Move { .. })));
}

#[test]
fn breaks_alliance_at_once_with_an_ally_that_fires_at_us() {
    let map = sea(&[]);
    let book = plain_book(&map);
    let s = sight(Some(ShipId(1)), &[(1, 1, 0)]);
    let mut d = diplo();
    // The alliance existed before: no forgiveness for a fresh shot.
    let _ = decide(&mut d, &map, 1, &s, &book);
    d.observe(1, &[fired_at_me(1)], &[], None);
    assert_eq!(decide(&mut d, &map, 2, &s, &book).action, Some(Action::BreakAlliance));
    // Alliance over: now it is an attacker like any other.
    let out = decide(&mut d, &map, 3, &sight(None, &[(1, 1, 0)]), &book);
    assert!(moved_to(out.action).is_some());
}

#[test]
fn keeps_running_as_long_as_the_attacker_is_in_bombard_range() {
    let map = sea(&[]);
    let book = plain_book(&map);
    let s = sight(None, &[(1, 2, 0)]);
    let mut d = diplo();
    d.observe(1, &[fired_at_me(1)], &[], None);
    for round in [2, 5, 40, 150] {
        assert!(moved_to(decide(&mut d, &map, round, &s, &book).action).is_some());
    }
}

#[test]
fn stops_running_once_the_attacker_is_out_of_range() {
    let map = sea(&[]);
    let book = plain_book(&map);
    let mut d = diplo();
    d.observe(1, &[fired_at_me(1)], &[], None);
    // At range 2 it runs, at 3 it cannot hit us any more.
    assert!(moved_to(decide(&mut d, &map, 2, &sight(None, &[(1, 2, 0)]), &book).action).is_some());
    assert_eq!(decide(&mut d, &map, 3, &sight(None, &[(1, 3, 0)]), &book).action, None);
}

#[test]
fn stops_running_when_the_attacker_is_out_of_sight() {
    let map = sea(&[]);
    let book = plain_book(&map);
    let mut d = diplo();
    d.observe(1, &[fired_at_me(1)], &[], None);
    assert!(moved_to(decide(&mut d, &map, 2, &sight(None, &[(1, 1, 0)]), &book).action).is_some());
    assert_eq!(decide(&mut d, &map, 3, &sight(None, &[]), &book).action, None);
}

#[test]
fn runs_from_the_attacker_in_range_and_ignores_the_one_far_away() {
    let map = sea(&[]);
    let mut d = diplo();
    d.observe(1, &[fired_at_me(1), fired_at_me(2)], &[], None);
    let s = sight(None, &[(1, 1, 0), (2, -4, 0)]);
    let to = moved_to(decide(&mut d, &map, 2, &s, &plain_book(&map)).action).expect("it runs");
    assert_eq!(to.distance(cell(1, 0)), 2);
}
