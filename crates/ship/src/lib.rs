#![deny(unsafe_code)]
#![deny(clippy::pedantic)]
mod knowledge;
mod logic;
mod messages;
mod wiring;

pub use wiring::InRustWeTrustShip;
