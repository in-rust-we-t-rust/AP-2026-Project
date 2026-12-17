//! Tests for the Ship as the game sees it: created from its channels, then run on its own
//! thread against a fake Admiralty that holds the other end of the channels.
use std::collections::BTreeSet;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use ::messages::harness_prelude::{
    AdmiraltyToShip, AdmiraltyToShipChannel, ChannelGenerationInterface, ChannelGenerator, EndReason, ShipToAdmiralty,
};
use geometry::{Cell, DefaultMap, Terrain};
use shared::{Params, Round, ShipId, TurnToken};
use views::{KeyedSource, ShipStatus, ShipView};

use super::*;

type M = DefaultMap;
const ME: ShipId = ShipId(0);
const LONG: Duration = Duration::from_secs(5);

#[derive(Debug)]
struct NoShips;

impl KeyedSource for NoShips {
    type Key = ShipId;
    type Value = Option<Cell>;

    fn iter(&self) -> Box<dyn Iterator<Item = (ShipId, &Option<Cell>)> + '_> {
        Box::new(std::iter::empty())
    }

    fn get(&self, _key: ShipId) -> &Option<Cell> {
        &None
    }
}

fn sea() -> M {
    let origin = Cell { q: 0, r: 0 };
    DefaultMap::try_new(3, origin.disc(3).map(|c| (c, Terrain::Clear))).expect("valid map")
}

fn welcome() -> AdmiraltyToShip<M> {
    AdmiraltyToShip::Welcome {
        ship: ME,
        roster: ShipId::ALL.to_vec(),
        params: Params::default(),
        map: sea(),
        weather_seed: 7,
    }
}

fn round_open(round: Round) -> AdmiraltyToShip<M> {
    AdmiraltyToShip::RoundOpen {
        round,
        deadline_ms: 1_000,
        view: ShipView {
            ship_position: Box::new(NoShips),
            ship_status: ShipStatus::Afloat {
                position: Cell { q: 0, r: 0 },
                hull: 3,
                moored: false,
                ally: None,
                owned_clues: BTreeSet::new(),
            },
        },
        token: TurnToken::new(500 + u64::from(round)),
    }
}

fn game_over(round: Round) -> AdmiraltyToShip<M> {
    AdmiraltyToShip::GameOver {
        round,
        reason: EndReason::RoundCap,
        outcome: None,
    }
}

/// Creates the Ship as the game does and runs it on its own thread. Returns the Admiralty's
/// end of the channels and the Ship's thread.
fn launch() -> (AdmiraltyToShipChannel<M>, JoinHandle<()>) {
    let mut generator = ChannelGenerator::<M>::generate_channels(std::iter::once(ME), 4);
    let mut admiralty = generator.get_admiralty_endpoints();
    let mut ship = InRustWeTrustShip::new(ShipChannelManager::new(&mut generator, ME));
    // The ship is created here and run on another thread, as a game may do.
    let handle = thread::spawn(move || ship.run());
    (admiralty.ships.remove(&ME).expect("endpoint for ME"), handle)
}

/// Fails unless the Ship's thread ends within `LONG` without panicking.
fn assert_returns(handle: JoinHandle<()>) {
    let stop = Instant::now() + LONG;
    while !handle.is_finished() {
        assert!(Instant::now() < stop, "run did not return");
        thread::sleep(Duration::from_millis(5));
    }
    handle.join().expect("run does not panic");
}

#[test]
fn the_ship_can_be_moved_to_another_thread() {
    fn is_send<S: Send>() {}
    is_send::<InRustWeTrustShip<M>>();
}

#[test]
fn run_returns_when_the_admiralty_is_gone_before_welcome() {
    let (admiralty, handle) = launch();
    drop(admiralty);
    assert_returns(handle);
}

#[test]
fn run_returns_on_game_over() {
    let (admiralty, handle) = launch();
    admiralty.tx.send(welcome()).unwrap();
    admiralty.tx.send(game_over(0)).unwrap();
    assert_returns(handle);
    assert!(
        admiralty.rx.try_recv().is_err(),
        "nothing is submitted without a RoundOpen"
    );
}

#[test]
#[ignore = "enable once `Brain::decide` is written: today it ends in `todo!()`"]
fn every_round_gets_one_submission_with_its_token() {
    let (admiralty, handle) = launch();
    admiralty.tx.send(welcome()).unwrap();
    for round in 1..=3 {
        admiralty.tx.send(round_open(round)).unwrap();
        let ShipToAdmiralty::Submit { round: got, token, .. } = admiralty
            .rx
            .recv_timeout(LONG)
            .expect("a submission for every round")
            .into_message();
        assert_eq!((got, token), (round, TurnToken::new(500 + u64::from(round))));
    }
    admiralty.tx.send(game_over(3)).unwrap();
    assert_returns(handle);
}
