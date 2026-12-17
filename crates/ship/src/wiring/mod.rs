//! The Ship the game runs: plugs the brain into the channel to the Admiralty.
//!
//! The game creates the Ship with [`ShipTrait::new`], giving it its channels, and then calls
//! [`ShipTrait::run`] on the Ship's own thread. `run` plays the whole game through
//! [`drive`]: every message from the Admiralty goes to the [`Brain`], and every decision goes
//! back as a submission.

#[cfg(test)]
mod tests;

use ::messages::harness_prelude::ShipChannelManager;
use geometry::Map;
use shiptrait::ship_trait::ShipTrait;

use crate::logic::decision::brain::Brain;
use crate::messages::{ShipLink, drive};

/// Guarantees:
/// - creating it does no work and sends nothing: the brain starts empty and learns the game
///   from `Welcome`;
/// - [`ShipTrait::run`] returns when the game is over (`GameOver`) or when the Admiralty
///   disconnects, so the Ship's thread ends;
/// - it can be moved to another thread after it is created (it is `Send`).
pub struct InRustWeTrustShip<T: Map + Clone + PartialEq + Send> {
    /// The channel to the Admiralty.
    link: ShipLink<T>,
    /// Chooses the action of each round.
    brain: Brain<T>,
}

impl<T: Map + Clone + PartialEq + Send> ShipTrait<T> for InRustWeTrustShip<T> {
    /// A Ship that will talk to the Admiralty through `channels`.
    fn new(channels: ShipChannelManager<T>) -> Self {
        Self {
            link: ShipLink::new(channels),
            brain: Brain::default(),
        }
    }

    /// Plays the game until `GameOver` or until the Admiralty disconnects.
    ///
    /// Meant to be called once. A second call has nothing left to play: it returns as soon as
    /// the channel reports that the Admiralty is gone, or waits for its next message if the
    /// Admiralty is still connected.
    fn run(&mut self) {
        drive(&mut self.link, &mut self.brain);
    }
}
