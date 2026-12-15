//! The Ship's side of the Ship <-> Admiralty channel: receive, log, submit.

use ::messages::harness_prelude::{
    Action, AdmiraltyToShip, CommsOutcome, EndReason, Letter, ShipChannelManager,
    ShipMessageManager, ShipToAdmiralty,
};
use geometry::Map;
use logging::{Dir, Fields, LogContext, Loggable, ShipRound, Source, info, trace, warn};
use shared::{Round, ShipId, TurnToken};
use std::fmt;
use std::time::{Duration, Instant};
use views::{Event, Rejection, ShipView};

use super::api::{GameEnd, Outbox, ResolvedRound, Strategy, WelcomeInfo};

const MAX_UNEXPECTED: u8 = 3;

/// Minimum time kept back for channel latency and for sending the submission.
const MIN_SAFETY_MARGIN: Duration = Duration::from_millis(10);
/// Share of the deadline kept back as safety margin.
const SAFETY_MARGIN_PERCENT: u32 = 10;

/// Time the brain may really use: the deadline minus the safety margin.
fn brain_budget(deadline: Duration) -> Duration {
    let margin = (deadline / 100 * SAFETY_MARGIN_PERCENT).max(MIN_SAFETY_MARGIN);
    deadline.saturating_sub(margin)
}

/// message from the Admiralty
enum Incoming<T: Map + Clone + PartialEq + Send> {
    Welcome(WelcomeInfo<T>),
    RoundOpen(OpenRound),
    RoundResult(ResolvedRound),
    GameOver(GameEnd),
}

impl<T: Map + Clone + PartialEq + Send> Incoming<T> {
    fn round(&self) -> Option<Round> {
        match self {
            Self::Welcome(_) => None,
            Self::RoundOpen(open) => Some(open.round()),
            Self::RoundResult(result) => Some(result.round),
            Self::GameOver(end) => Some(end.round),
        }
    }
}

impl<T: Map + Clone + PartialEq + Send> fmt::Debug for Incoming<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Welcome(w) => f
                .debug_struct("Welcome")
                .field("ship", &w.ship)
                .field("roster", &w.roster)
                .field("params", &w.params)
                .finish_non_exhaustive(),
            Self::RoundOpen(o) => f
                .debug_struct("RoundOpen")
                .field("round", &o.round())
                .field("deadline_ms", &o.deadline_ms)
                .field("view", &o.view)
                .finish_non_exhaustive(),
            Self::RoundResult(r) => f.debug_tuple("RoundResult").field(r).finish(),
            Self::GameOver(e) => f.debug_tuple("GameOver").field(e).finish(),
        }
    }
}

impl<T: Map + Clone + PartialEq + Send> Loggable for Incoming<T> {
    fn kind(&self) -> &'static str {
        match self {
            Self::Welcome(_) => "Welcome",
            Self::RoundOpen(_) => "RoundOpen",
            Self::RoundResult(_) => "RoundResult",
            Self::GameOver(_) => "GameOver",
        }
    }

    fn fields(&self) -> Fields {
        match self {
            Self::RoundResult(r) => Fields {
                rejection: r.rejected.map(rejection_name),
                ..Fields::default()
            },
            Self::GameOver(e) => Fields {
                reason: Some(end_reason_name(e.reason)),
                ..Fields::default()
            },
            Self::Welcome(_) | Self::RoundOpen(_) => Fields::default(),
        }
    }
}

/// What the Ship sent
struct SubmitLog<'a> {
    round: Round,
    action: &'a Action,
    letters: &'a [Letter],
}

impl fmt::Debug for SubmitLog<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Submit")
            .field("round", &self.round)
            .field("action", self.action)
            .field("outbox", &self.letters)
            .finish()
    }
}

impl Loggable for SubmitLog<'_> {
    fn kind(&self) -> &'static str {
        "Submit"
    }

    fn fields(&self) -> Fields {
        action_fields(self.action)
    }
}

struct OpenRound {
    deadline_ms: u32,
    view: ShipView,
    turn: Turn,
    /// Taken right after the channel returned the message.
    received_at: Instant,
}

impl OpenRound {
    const fn round(&self) -> Round {
        self.turn.round
    }

    fn deadline(&self) -> Duration {
        Duration::from_millis(u64::from(self.deadline_ms))
    }

    /// Past this instant the Admiralty has already played Hold.
    fn hard_deadline(&self) -> Instant {
        self.received_at + self.deadline()
    }

    /// Instant by which the brain must answer, safety margin included.
    fn brain_deadline(&self) -> Instant {
        self.received_at + brain_budget(self.deadline())
    }
}

/// Round number and token
struct Turn {
    round: Round,
    token: TurnToken,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LinkError {
    /// The Admiralty is gone: stop playing.
    Disconnected,
    /// The channel was full: the submission was lost.
    SubmitDropped,
    /// An outcome the API says should not happen.
    Unexpected,
}

/// Log level chosen for an event.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Level {
    Trace,
    Info,
    Warn,
}

impl Level {
    #[inline]
    fn emit(self, ctx: LogContext, fields: Fields, what: impl fmt::Display) {
        match self {
            Self::Trace => trace(ctx, fields, what),
            Self::Info => info(ctx, fields, what),
            Self::Warn => warn(ctx, fields, what),
        }
    }
}

/// Game-level events (sinkings, alliances, declarations) are INFO, the rest TRACE.
const fn event_level(event: &Event) -> Level {
    match event {
        Event::Sunk { .. }
        | Event::AllianceFormed { .. }
        | Event::AllianceBroken { .. }
        | Event::Declared { .. } => Level::Info,
        _ => Level::Trace,
    }
}

const fn action_name(action: &Action) -> &'static str {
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
        // `Action` is non-exhaustive.
        _ => "unknown",
    }
}

/// Searchable log fields describing an action
fn action_fields(action: &Action) -> Fields {
    let mut fields = Fields {
        action: Some(action_name(action)),
        ..Fields::default()
    };
    match *action {
        Action::Move { to } => fields.cell = Some((to.q, to.r)),
        Action::Moor { island } => fields.island = Some(island.0),
        Action::Bombard { target }
        | Action::ProposeAlliance { to: target }
        | Action::AcceptAlliance { proposer: target } => fields.other_ship = Some(target.0),
        _ => {}
    }
    fields
}

const fn event_name(event: &Event) -> &'static str {
    match event {
        Event::Fired { .. } => "fired",
        Event::Hit { .. } => "hit",
        Event::Missed { .. } => "missed",
        Event::StruckRock { .. } => "struck_rock",
        Event::Sunk { .. } => "sunk",
        Event::Inherited { .. } => "inherited",
        Event::Moored { .. } => "moored",
        Event::Repaired { .. } => "repaired",
        Event::Visitors { .. } => "visitors",
        Event::Answered { .. } => "answered",
        Event::AllianceFormed { .. } => "alliance_formed",
        Event::AllianceBroken { .. } => "alliance_broken",
        Event::Declared { .. } => "declared",
    }
}

/// Searchable log fields describing an event.
fn event_fields(event: &Event) -> Fields {
    let mut fields = Fields {
        action: Some(event_name(event)),
        ..Fields::default()
    };
    match event {
        Event::Fired { target, .. } | Event::Hit { target, .. } | Event::Missed { target } => {
            fields.other_ship = Some(target.0);
        }
        Event::StruckRock { ship } | Event::Sunk { ship, .. } => {
            fields.other_ship = Some(ship.0);
        }
        Event::Inherited { from, .. } => fields.other_ship = Some(from.0),
        Event::Moored { island }
        | Event::Repaired { island, .. }
        | Event::Visitors { island, .. }
        | Event::Answered { island, .. } => fields.island = Some(island.0),
        Event::AllianceFormed { proposer, .. } => fields.other_ship = Some(proposer.0),
        Event::AllianceBroken { by, .. } => fields.other_ship = Some(by.0),
        Event::Declared { ship, cell } => {
            fields.other_ship = Some(ship.0);
            fields.cell = Some((cell.q, cell.r));
        }
    }
    fields
}

const fn rejection_name(rejection: Rejection) -> &'static str {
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

const fn end_reason_name(reason: EndReason) -> &'static str {
    match reason {
        EndReason::Sunk => "sunk",
        EndReason::Declared => "declared",
        EndReason::RoundCap => "round_cap",
    }
}

/// The Ship's endpoint towards the Admiralty.
pub struct ShipLink<T: Map + Clone + PartialEq + Send> {
    channels: ShipChannelManager<T>,
    /// Known only after `Welcome`; used to tag the logs.
    pub (super) ship: Option<ShipId>,
}

impl<T: Map + Clone + PartialEq + Send> ShipLink<T> {
    #[must_use]
    pub const fn new(channels: ShipChannelManager<T>) -> Self {
        Self { channels, ship: None }
    }

    /// Context for the logs of this Ship
    fn context(&self, round: Option<Round>, dir: Dir) -> Option<LogContext> {
        let id = self.ship?;
        Some(LogContext {
            round,
            dir: Some(dir),
            ship: Some(id),
            ..LogContext::new(Source::Ship(id))
        })
    }

    /// Logs on the `ship::<id>` target.
    fn log(&self, level: Level, round: Option<Round>, dir: Dir, fields: Fields, what: &str) {
        if let Some(ctx) = self.context(round, dir) {
            level.emit(ctx, fields, what);
        }
    }

    fn log_warn(&self, round: Option<Round>, dir: Dir, fields: Fields, what: &str) {
        self.log(Level::Warn, round, dir, fields, what);
    }

    /// A protocol message, written at DEBUG by `Loggable::log`.
    fn log_message(&self, message: &impl Loggable, round: Option<Round>, dir: Dir) {
        if let Some(ctx) = self.context(round, dir) {
            message.log(ctx);
        }
    }

    /// Makes the logs written by the Strategy carry the round number.
    fn enter_round(&self, round: Round) -> Option<ShipRound> {
        self.ship.map(|id| ShipRound::enter(id, round))
    }

    pub (self) fn log_incoming(&self, incoming: &Incoming<T>) {
        let round = incoming.round();
        self.log_message(incoming, round, Dir::Recv);
        match incoming {
            Incoming::RoundResult(result) => {
                if let Some(rejection) = result.rejected {
                    let fields = Fields {
                        rejection: Some(rejection_name(rejection)),
                        ..Fields::default()
                    };
                    self.log_warn(round, Dir::Recv, fields, "submission rejected");
                }
                for event in &result.events {
                    self.log(
                        event_level(event),
                        round,
                        Dir::Recv,
                        event_fields(event),
                        &format!("{event:?}"),
                    );
                }
            }
            Incoming::GameOver(end) => {
                let fields = Fields {
                    reason: Some(end_reason_name(end.reason)),
                    ..Fields::default()
                };
                self.log(Level::Info, round, Dir::Recv, fields, "game over");
            }
            Incoming::Welcome(_) | Incoming::RoundOpen(_) => {}
        }
    }

    /// Blocks until the next message arrives.
    fn recv(&mut self) -> Result<Incoming<T>, LinkError> {
        let msg = match self.channels.receive_from_admiralty() {
            CommsOutcome::Success(Some(msg)) => msg,
            CommsOutcome::NonExistent => {
                self.log_warn(None, Dir::Recv, Fields::default(), "Admiralty disconnected");
                return Err(LinkError::Disconnected);
            }
            CommsOutcome::Success(None) | CommsOutcome::Full | CommsOutcome::TimeOut => {
                self.log_warn(None, Dir::Recv, Fields::default(), "unexpected receive outcome");
                return Err(LinkError::Unexpected);
            }
        };
        // Taken before classifying and logging, so that work is not given to the brain.
        let received_at = Instant::now();
        let incoming = Self::classify(msg, received_at);

        if let Incoming::Welcome(info) = &incoming {
            self.ship = Some(info.ship);
        }
        self.log_incoming(&incoming);
        Ok(incoming)
    }

    /// Converts a wire message into the Ship's own types.
    fn classify(msg: AdmiraltyToShip<T>, received_at: Instant) -> Incoming<T> {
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
                deadline_ms,
                view,
                turn: Turn { round, token },
                received_at,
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
            AdmiraltyToShip::GameOver { round, reason, outcome } => {
                Incoming::GameOver(GameEnd { round, reason, outcome })
            }
        }
    }

    /// Sends the action and the letters for the round; never blocks.
    pub (self) fn submit(&self, turn: Turn, action: Action, outbox: Outbox) -> Result<(), LinkError> {
        let round = turn.round;
        let letters = outbox.into_letters();
        let msg = ShipToAdmiralty::Submit {
            round,
            token: turn.token,
            action,
            outbox: letters.clone(),
        };
        let (err, what) = match self.channels.send_to_admiralty(msg) {
            CommsOutcome::Success(_) => {
                let sent = SubmitLog {
                    round,
                    action: &action,
                    letters: &letters,
                };
                self.log_message(&sent, Some(round), Dir::Send);
                return Ok(());
            }
            CommsOutcome::Full => (LinkError::SubmitDropped, "Submit dropped: channel full"),
            CommsOutcome::NonExistent => {
                (LinkError::Disconnected, "Submit failed: Admiralty disconnected")
            }
            CommsOutcome::TimeOut => (LinkError::Unexpected, "Submit failed: unexpected outcome"),
        };
        self.log_warn(Some(round), Dir::Send, action_fields(&action), what);
        Err(err)
    }
}

/// Main loop of the Ship: to be called from `ShipTrait::run`.
pub fn drive<T, B>(link: &mut ShipLink<T>, brain: &mut B)
where
    T: Map + Clone + PartialEq + Send,
    B: Strategy<T>,
{
    // Consecutive odd receive outcomes: a few are tolerated, then we stop.
    let mut unexpected: u8 = 0;
    loop {
        let incoming = match link.recv() {
            Ok(incoming) => {
                unexpected = 0;
                incoming
            }
            Err(LinkError::Unexpected) if unexpected < MAX_UNEXPECTED => {
                unexpected += 1;
                continue;
            }
            Err(_) => return,
        };
        match incoming {
            Incoming::Welcome(i) => {
                brain.on_welcome(i.ship, i.roster, i.params, i.map, i.weather_seed);
            }
            Incoming::RoundResult(r) => {
                let _scope = link.enter_round(r.round);
                brain.on_result(r.round, r.events, r.inbox, r.rejected);
            }
            Incoming::RoundOpen(open) => {
                let round = open.round();
                let _scope = link.enter_round(round);
                let (action, outbox) = brain.decide(round, &open.view, open.brain_deadline());
                if Instant::now() > open.hard_deadline() {
                    // Too late: the Admiralty already played Hold for this round.
                    link.log_warn(
                        Some(round),
                        Dir::Send,
                        Fields::default(),
                        &format!(
                            "decision took {} ms, deadline {} ms: submission skipped",
                            open.received_at.elapsed().as_millis(),
                            open.deadline_ms
                        ),
                    );
                    continue;
                }
                // A lost submission only costs this round (Hold)
                match link.submit(open.turn, action, outbox) {
                    Ok(()) | Err(LinkError::SubmitDropped | LinkError::Unexpected) => {}
                    Err(LinkError::Disconnected) => return,
                }
            }
            Incoming::GameOver(e) => {
                let _scope = link.enter_round(e.round);
                brain.on_game_over(e.round, e.reason, e.outcome);
                return;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    #[test]
    fn brain_budget_applies_percentage_and_minimum_margin() {
        assert_eq!(
            brain_budget(Duration::from_millis(1000)),
            Duration::from_millis(900)
        );
        assert_eq!(
            brain_budget(Duration::from_millis(50)),
            Duration::from_millis(40)
        );
        assert_eq!(brain_budget(Duration::from_millis(5)), Duration::ZERO);
    }

    #[derive(Debug)]
    struct DummyShipPositions;

    impl views::KeyedSource for DummyShipPositions {
        type Key = ShipId;
        type Value = Option<geometry::Cell>;

        fn iter(&self) -> Box<dyn Iterator<Item = (Self::Key, &Self::Value)> + '_> {
            Box::new(std::iter::empty())
        }

        fn get(&self, _key: Self::Key) -> &Self::Value {
            static NONE: Option<geometry::Cell> = None;
            &NONE
        }
    }

    #[test]
    fn open_round_computes_expected_deadlines() {
        let received_at = Instant::now();
        let view = ShipView {
            ship_position: Box::new(DummyShipPositions),
            ship_status: views::ShipStatus::Afloat {
                position: geometry::Cell { q: 0, r: 0 },
                hull: 3,
                moored: false,
                ally: None,
                owned_clues: std::collections::BTreeSet::new(),
            },
        };
        let open = OpenRound {
            deadline_ms: 200,
            view,
            turn: Turn {
                round: 2,
                token: TurnToken::new(42),
            },
            received_at,
        };

        assert_eq!(open.round(), 2);
        assert_eq!(open.deadline(), Duration::from_millis(200));
        assert_eq!(
            open.hard_deadline() - open.received_at,
            Duration::from_millis(200)
        );
        assert_eq!(
            open.brain_deadline() - open.received_at,
            Duration::from_millis(180)
        );
    }
    

    #[test]
    fn event_level_classifies_events_according_to_protocol() {
        assert_eq!(
            event_level(&Event::Sunk {
                ship: ShipId(2),
                by: Some(ShipId(1)),
            }),
            Level::Info
        );
        assert_eq!(
            event_level(&Event::AllianceFormed {
                proposer: ShipId(0),
                accepter: ShipId(1),
            }),
            Level::Info
        );
        assert_eq!(
            event_level(&Event::AllianceBroken {
                by: ShipId(0),
                with: ShipId(1),
            }),
            Level::Info
        );
        assert_eq!(
            event_level(&Event::Declared {
                ship: ShipId(0),
                cell: geometry::Cell { q: 0, r: 0 },
            }),
            Level::Info
        );
        assert_eq!(
            event_level(&Event::Missed { target: ShipId(2) }),
            Level::Trace
        );
    }

    #[test]
    fn action_fields_and_names_match_variants() {
        let f_move = action_fields(&Action::Move {
            to: geometry::Cell { q: 1, r: -1 },
        });
        assert_eq!(f_move.action, Some("move"));
        assert_eq!(f_move.cell, Some((1, -1)));

        let f_bombard = action_fields(&Action::Bombard { target: ShipId(3) });
        assert_eq!(f_bombard.action, Some("bombard"));
        assert_eq!(f_bombard.other_ship, Some(3));

        assert_eq!(rejection_name(Rejection::CellOccupied), "cell_occupied");
        assert_eq!(rejection_name(Rejection::RoundError), "round_error");
        assert_eq!(end_reason_name(EndReason::RoundCap), "round_cap");
    }

    struct MockStrategy {
        decided_rounds: RefCell<Vec<Round>>,
        ended_reasons: RefCell<Vec<EndReason>>,
        action: Action,
    }

    impl<T: Map + Clone + PartialEq + Send> Strategy<T> for MockStrategy {
        fn on_welcome(
            &mut self,
            _ship: ShipId,
            _roster: Vec<ShipId>,
            _params: shared::Params,
            _map: T,
            _weather_seed: shared::Seed,
        ) {
        }

        fn on_result(
            &mut self,
            _round: Round,
            _events: Vec<Event>,
            _inbox: Vec<::messages::harness_prelude::Delivered>,
            _rejected: Option<Rejection>,
        ) {
        }

        fn decide(
            &mut self,
            round: Round,
            _view: &ShipView,
            _deadline: Instant,
        ) -> (Action, Outbox) {
            self.decided_rounds.borrow_mut().push(round);
            (self.action, Outbox::new())
        }

        fn on_game_over(
            &mut self,
            _round: Round,
            reason: EndReason,
            _outcome: Option<::messages::harness_prelude::Outcome>,
        ) {
            self.ended_reasons.borrow_mut().push(reason);
        }
    }
}