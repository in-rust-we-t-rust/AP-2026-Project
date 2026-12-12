//! Lato Ship dei messaggi, costruito sopra `ShipChannelManager<T>`.

use ::messages::harness_prelude::{
    Action, AdmiraltyToShip, CommsOutcome, EndReason, ShipChannelManager, ShipMessageManager,
    ShipToAdmiralty,
};
use geometry::Map;
use logging::{Dir, Fields, LogContext, Source, info, trace, warn};
use shared::{Round, ShipId, TurnToken};
use std::time::Duration;
use views::{Rejection, ShipView};

use super::api::{Strategy, Decision, GameEnd, Outbox, ResolvedRound, WelcomeInfo};

/// Un messaggio dell'Admiralty, pronto per la logica della Ship.
#[derive(Debug)]
enum Incoming<T: Map + Clone + PartialEq + Send> {
    Welcome(WelcomeInfo<T>),
    RoundOpen(OpenRound),
    RoundResult(ResolvedRound),
    GameOver(GameEnd),
}

#[derive(Debug)]
struct OpenRound {
    round: Round,
    deadline_ms: u32,
    view: ShipView,
    turn: Turn,
}

impl OpenRound {
    fn deadline(&self) -> Duration {
        Duration::from_millis(u64::from(self.deadline_ms))
    }
}

#[derive(Debug)]
struct Turn {
    round: Round,
    token: TurnToken,
}

/// Errori del canale verso l'Admiralty.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkError {
    Disconnected,
    SubmitDropped,
    Unexpected,
}

/// Livello di log scelto per un evento.
#[derive(Debug, Clone, Copy)]
enum Level {
    Trace,
    Info,
    Warn,
}

fn action_name(action: &Action) -> &'static str {
    match action {
        Action::Move { .. } => "move",
        Action::Moor { .. } => "moor",
        Action::AskClue => "ask_clue",
        Action::Bombard { .. } => "bombard",
        Action::ProposeAlliance { .. } => "propose_alliance",
        Action::AcceptAlliance { .. } => "accept_alliance",
        Action::BreakAlliance => "break_alliance",
        Action::Declare => "declare",
        Action::Hold => "hold",
        _ => "unknown",
    }
}

fn rejection_name(rejection: &Rejection) -> &'static str {
    match rejection {
        Rejection::NotANeighbour => "not_a_neighbour",
        Rejection::OutsideArchipelago => "outside_archipelago",
        Rejection::CellIsLand => "cell_is_land",
        Rejection::CellOccupied => "cell_occupied",
        Rejection::AgainstTheWind => "against_the_wind",
        Rejection::NotMoored => "not_moored",
        Rejection::OutOfRange => "out_of_range",
        Rejection::NotVisible => "not_visible",
        Rejection::AlreadyAllied { .. } => "already_allied",
        Rejection::NotAllied => "not_allied",
        Rejection::TargetHasSunk => "target_has_sunk",
        Rejection::NoBerth => "no_berth",
        Rejection::NoSuchProposal => "no_such_proposal",
        Rejection::IslandRefused => "island_refused",
        Rejection::MailRefused => "mail_refused",
        Rejection::RoundError => "round_error",
    }
}


fn end_reason_name(reason: EndReason) -> &'static str {
    match reason {
        EndReason::Sunk => "sunk",
        EndReason::Declared => "declared",
        EndReason::RoundCap => "round_cap",
    }
}

pub struct ShipLink<T: Map + Clone + PartialEq + Send> {
    channels: ShipChannelManager<T>,
   
    ship: Option<ShipId>,
}

impl<T: Map + Clone + PartialEq + Send> ShipLink<T> {
    /// Crea il link a partire dal manager consegnato a `ShipTrait::new`.
    #[must_use]
    pub fn new(channels: ShipChannelManager<T>) -> Self {
        Self {
            channels,
            ship: None,
        }
    }

    /// Registra un evento sul target `ship::<id>`, se l'identità è nota.
    fn log(&self, level: Level, round: Option<Round>, dir: Dir, fields: Fields, what: &str) {
        let Some(id) = self.ship else {
            return;
        };
        let mut ctx = LogContext::new(Source::Ship(id));
        ctx.round = round;
        ctx.dir = Some(dir);
        ctx.ship = Some(id);
        match level {
            Level::Trace => trace(ctx, fields, what),
            Level::Info => info(ctx, fields, what),
            Level::Warn => warn(ctx, fields, what),
        }
    }

    fn log_incoming(&self, incoming: &Incoming<T>) {
        match incoming {
            Incoming::Welcome(_) => self.log(
                Level::Info,
                None,
                Dir::Recv,
                Fields::default(),
                "Welcome received",
            ),
            Incoming::RoundOpen(open) => self.log(
                Level::Trace,
                Some(open.round),
                Dir::Recv,
                Fields::default(),
                "RoundOpen received",
            ),
            Incoming::RoundResult(result) => match &result.rejected {
                Some(rejection) => self.log(
                    Level::Warn,
                    Some(result.round),
                    Dir::Recv,
                    Fields {
                        rejection: Some(rejection_name(rejection)),
                        ..Fields::default()
                    },
                    "RoundResult: submission rejected",
                ),
                None => self.log(
                    Level::Trace,
                    Some(result.round),
                    Dir::Recv,
                    Fields::default(),
                    "RoundResult received",
                ),
            },
            Incoming::GameOver(end) => self.log(
                Level::Info,
                Some(end.round),
                Dir::Recv,
                Fields {
                    reason: Some(end_reason_name(end.reason)),
                    ..Fields::default()
                },
                "GameOver received",
            ),
        }
    }

    fn recv(&mut self) -> Result<Incoming<T>, LinkError> {
        let msg = match self.channels.receive_from_admiralty() {
            CommsOutcome::Success(Some(msg)) => msg,
            CommsOutcome::NonExistent => {
                self.log(
                    Level::Warn,
                    None,
                    Dir::Recv,
                    Fields::default(),
                    "Admiralty disconnected",
                );
                return Err(LinkError::Disconnected);
            }
            CommsOutcome::Success(None) | CommsOutcome::Full | CommsOutcome::TimeOut => {
                self.log(
                    Level::Warn,
                    None,
                    Dir::Recv,
                    Fields::default(),
                    "unexpected receive outcome",
                );
                return Err(LinkError::Unexpected);
            }
        };
        let incoming = Self::classify(msg);
        if let Incoming::Welcome(info) = &incoming {
            self.ship = Some(info.ship);
        }
        self.log_incoming(&incoming);
        Ok(incoming)
    }

    fn classify(msg: AdmiraltyToShip<T>) -> Incoming<T> {
        match msg {
            AdmiraltyToShip::Welcome {
                ship,
                roster,
                params,
                map,
                weather_seed,
            } => Incoming::Welcome(WelcomeInfo {
                ship,
                roster,
                params,
                map,
                weather_seed,
            }),
            AdmiraltyToShip::RoundOpen {
                round,
                deadline_ms,
                view,
                token,
            } => Incoming::RoundOpen(OpenRound {
                round,
                deadline_ms,
                view,
                turn: Turn { round, token },
            }),
            AdmiraltyToShip::RoundResult {
                round,
                events,
                inbox,
                rejected,
            } => Incoming::RoundResult(ResolvedRound {
                round,
                events,
                inbox,
                rejected,
            }),
            AdmiraltyToShip::GameOver {
                round,
                reason,
                outcome,
            } => Incoming::GameOver(GameEnd {
                round,
                reason,
                outcome,
            }),
        }
    }

    fn submit(&self, turn: Turn, action: Action, outbox: Outbox) -> Result<(), LinkError> {
        let round = turn.round;
        let fields = Fields {
            action: Some(action_name(&action)),
            ..Fields::default()
        };
        let msg = ShipToAdmiralty::Submit {
            round,
            token: turn.token,
            action,
            outbox: outbox.into_letters(),
        };
        match self.channels.send_to_admiralty(msg) {
            CommsOutcome::Success(_) => {
                self.log(Level::Trace, Some(round), Dir::Send, fields, "Submit sent");
                Ok(())
            }
            CommsOutcome::Full => {
                self.log(
                    Level::Warn,
                    Some(round),
                    Dir::Send,
                    fields,
                    "Submit dropped: channel full",
                );
                Err(LinkError::SubmitDropped)
            }
            CommsOutcome::NonExistent => {
                self.log(
                    Level::Warn,
                    Some(round),
                    Dir::Send,
                    fields,
                    "Submit failed: Admiralty disconnected",
                );
                Err(LinkError::Disconnected)
            }
            CommsOutcome::TimeOut => {
                self.log(
                    Level::Warn,
                    Some(round),
                    Dir::Send,
                    fields,
                    "Submit failed: unexpected outcome",
                );
                Err(LinkError::Unexpected)
            }
        }
    }
}

/// Ciclo principale della Ship: da chiamare dal `run` di `ShipTrait`.

pub fn drive<T, B>(link: &mut ShipLink<T>, brain: &mut B)
where
    T: Map + Clone + PartialEq + Send,
    B: Strategy<T>,
{
    loop {
        let Ok(incoming) = link.recv() else {
            return;
        };
        match incoming {
            Incoming::Welcome(i) => {
                brain.on_welcome(i.ship, i.roster, i.params, i.map, i.weather_seed);
            }
            Incoming::RoundResult(r) => {
                brain.on_result(r.round, r.events, r.inbox, r.rejected);
            }
            Incoming::RoundOpen(open) => {
                let (action, outbox) = brain.decide(open.round, &open.view, open.deadline());
                match link.submit(open.turn, action, outbox) {
                    Ok(()) | Err(LinkError::SubmitDropped | LinkError::Unexpected) => {}
                    Err(LinkError::Disconnected) => return,
                }
            }
            Incoming::GameOver(e) => {
                brain.on_game_over(e.round, e.reason, e.outcome);
                return;
            }
        }
    }
}