//! Game control: the engine's state between commands, and the lifecycle of its searches.
//!
//! This is the top library layer. It depends on every module below it and is driven only by
//! the binary target. It owns:
//! - the [`Game`] (root, moves and repetition keys)
//! - the [`Options`]
//! - the transposition table and the per-thread state
//! - the search thread
//!
//! It owns no I/O: every line it emits goes to a [`Sink`] that `main.rs` supplies.
//!
//! **Threading (D-37).** The caller's thread is the dedicated reader. `go` spawns a search
//! thread with an explicit stack size (INVARIANT 21). That thread emits the `info` lines and
//! exactly one `bestmove` (INVARIANT 32), then hands its [`ThreadData`] back when joined.
//! These commands raise the shared stop flag and join, so none of them can deadlock against a
//! running search: `stop`, `quit`, `ucinewgame` and dropping the [`Engine`].

mod game;
mod options;

use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::Duration;

pub use game::{Game, GameError};
pub use options::{Changed, OptionError, Options};

use crate::board::Color;
use crate::eval::{Network, score};
use crate::movegen;
use crate::search::{self, Limits, Report, Shared, Signals, ThreadData, TranspositionTable};
use crate::uci::{self, Command, Go, Info, Response, Score};

/// Where the engine's output goes: one call per wire line. It is called from the reader
/// thread and from the search thread, so it must be thread-safe and must write each line
/// atomically.
pub type Sink = Arc<dyn Fn(&Response) + Send + Sync>;

/// The search thread's stack: 8 MiB rather than Rust's 2 MiB default (D-24, CONSTANTS).
const SEARCH_STACK: usize = 8 * 1024 * 1024;

/// What `id` reports.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Identity {
    /// `id name`.
    pub name: String,
    /// `id author`.
    pub author: String,
}

/// Whether the command loop should keep reading.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Flow {
    /// Read the next command.
    Continue,
    /// `quit` was received. The search, if any, has been stopped and joined.
    Quit,
}

/// The engine: everything that persists between UCI commands.
pub struct Engine {
    /// What `id` reports.
    identity: Identity,
    /// The embedded net, shared read-only with the search thread.
    net: Arc<Network>,
    /// Where output goes.
    out: Sink,
    /// The current game.
    game: Game,
    /// The current option values.
    options: Options,
    /// `debug on`: emit extra `info string` diagnostics.
    debug: bool,
    /// The transposition table, shared with the search thread (INVARIANT 19).
    tt: Arc<TranspositionTable>,
    /// The stop and ponder flags, shared with the search thread (D-37).
    signals: Arc<Signals>,
    /// The search thread's private state while no search runs. A running search owns it,
    /// and it comes back when the search is joined.
    td: Option<Box<ThreadData>>,
    /// The running (or finished but not yet joined) search.
    search: Option<JoinHandle<Box<ThreadData>>>,
}

impl Engine {
    /// A new engine at the starting position, with default options.
    #[must_use]
    pub fn new(identity: Identity, net: Arc<Network>, out: Sink) -> Self {
        let options = Options::new();
        Self {
            identity,
            net,
            out,
            game: Game::new(),
            tt: Arc::new(TranspositionTable::new(options.hash())),
            options,
            debug: false,
            signals: Arc::new(Signals::new()),
            td: Some(ThreadData::new()),
            search: None,
        }
    }

    /// Handles one command. Returns [`Flow::Quit`] after `quit`.
    pub fn handle(&mut self, command: Command) -> Flow {
        match command {
            Command::Uci => {
                self.emit(&Response::IdName(self.identity.name.clone()));
                self.emit(&Response::IdAuthor(self.identity.author.clone()));
                for decl in Options::declarations() {
                    self.emit(&Response::Option(decl));
                }
                self.emit(&Response::UciOk);
            }
            Command::Debug(on) => self.debug = on,
            // Answered at once, even mid-search: a GUI uses it to check the engine is alive.
            Command::IsReady => self.emit(&Response::ReadyOk),
            Command::SetOption { name, value } => self.set_option(&name, value.as_deref()),
            Command::UciNewGame => {
                self.stop_search();
                // INVARIANT 30: bench reproducibility and SPRT independence rest on this.
                self.tt.clear();
                if let Some(td) = &mut self.td {
                    td.clear();
                }
                self.game = Game::new();
            }
            Command::Position { root, moves } => {
                if let Err(error) = self.game.set(root, &moves) {
                    self.emit(&Response::InfoString(error.to_string()));
                }
            }
            Command::Go(go) => self.go(&go),
            Command::Perft(depth) => self.perft(depth),
            Command::Stop => self.stop_search(),
            Command::PonderHit => self.signals.ponder_hit(),
            Command::Quit => {
                self.stop_search();
                return Flow::Quit;
            }
        }
        Flow::Continue
    }

    /// The current game.
    #[must_use]
    pub const fn game(&self) -> &Game {
        &self.game
    }

    /// The current option values.
    #[must_use]
    pub const fn options(&self) -> &Options {
        &self.options
    }

    /// Whether a search is still running.
    #[must_use]
    pub fn is_searching(&self) -> bool {
        self.search.as_ref().is_some_and(|h| !h.is_finished())
    }

    /// Sends one line to the sink.
    fn emit(&self, response: &Response) {
        (self.out)(response);
    }

    /// `setoption`. A new `Hash` takes effect at the next search. A running search keeps the
    /// table it started with.
    fn set_option(&mut self, name: &str, value: Option<&str>) {
        match self.options.set(name, value) {
            Ok(Changed::Hash(mb)) => self.tt = Arc::new(TranspositionTable::new(mb)),
            Ok(Changed::Threads | Changed::MoveOverhead | Changed::Ponder) => {}
            Err(error) => self.emit(&Response::InfoString(error.to_string())),
        }
    }

    /// `go`: spawns the search thread.
    ///
    /// A search still running from an earlier `go` is stopped and joined first, and it emits
    /// its own `bestmove`. A GUI shouldn't send `go` before that `bestmove`, but a pipe
    /// delivers commands faster than a search finishes. Ignoring the new `go` would leave it
    /// without the one `bestmove` INVARIANT 32 promises.
    fn go(&mut self, go: &Go) {
        self.stop_search();
        let limits = self.limits(go);
        if self.debug {
            self.emit(&Response::InfoString(format!("limits {limits:?}")));
        }

        let mut td = self.td.take().unwrap_or_else(ThreadData::new);
        let root = self.game.position().clone();
        let history = self.game.history().to_vec();
        self.signals.reset(go.ponder);
        let signals = Arc::clone(&self.signals);
        let tt = Arc::clone(&self.tt);
        let net = Arc::clone(&self.net);
        let out = Arc::clone(&self.out);

        let spawned = thread::Builder::new()
            .name("search".to_owned())
            .stack_size(SEARCH_STACK)
            .spawn(move || {
                let shared = Shared {
                    signals: &signals,
                    tt: &tt,
                    net: &net,
                };
                let result = search::search(&root, &history, &limits, shared, &mut td, |r| {
                    out(&Response::Info(info(r)));
                });
                out(&Response::BestMove {
                    best: result.best,
                    ponder: result.ponder,
                });
                td
            });
        match spawned {
            Ok(handle) => self.search = Some(handle),
            Err(error) => {
                // Still exactly one `bestmove` for this `go` (INVARIANT 32).
                self.emit(&Response::InfoString(format!(
                    "could not start the search thread: {error}"
                )));
                self.emit(&Response::BestMove {
                    best: Move::NONE,
                    ponder: None,
                });
                self.td = Some(ThreadData::new());
            }
        }
    }

    /// Translates `go` into the search's [`Limits`] for the side to move.
    fn limits(&self, go: &Go) -> Limits {
        let position = self.game.position();
        let (time, increment) = match position.side_to_move() {
            Color::White => (go.wtime, go.winc),
            Color::Black => (go.btime, go.binc),
        };
        let mut searchmoves = Vec::with_capacity(go.searchmoves.len());
        for &token in &go.searchmoves {
            match uci::resolve(position, token) {
                Some(m) => searchmoves.push(m),
                None => self.emit(&Response::InfoString(format!(
                    "searchmoves: `{token}` is not legal here; ignored"
                ))),
            }
        }
        Limits {
            time: time.map(Duration::from_millis),
            increment: Duration::from_millis(increment.unwrap_or(0)),
            moves_to_go: go.movestogo,
            move_time: go.movetime.map(Duration::from_millis),
            depth: go.depth.map(|d| u32::try_from(d).unwrap_or(u32::MAX)),
            nodes: go.nodes,
            infinite: go.infinite,
            ponder: go.ponder,
            move_overhead: Duration::from_millis(self.options.move_overhead()),
            searchmoves,
        }
    }

    /// `go perft <depth>`: divide output and a total, on this thread, with no `bestmove`
    /// (INVARIANT 32's carve-out). A running search is stopped first, as for `go`.
    fn perft(&mut self, depth: u8) {
        self.stop_search();
        let mut position = self.game.position().clone();
        let total = movegen::divide(&mut position, depth, |mv, nodes| {
            self.emit(&Response::PerftDivide { mv, nodes });
        });
        self.emit(&Response::PerftTotal(total));
    }

    /// Raises the stop flag and joins the search, if one is running. The search thread emits
    /// its own `bestmove` on the way out.
    fn stop_search(&mut self) {
        if self.search.is_some() {
            self.signals.stop();
            self.join();
        }
    }

    /// Joins the search thread and takes its [`ThreadData`] back.
    fn join(&mut self) {
        if let Some(handle) = self.search.take() {
            self.td = Some(handle.join().unwrap_or_else(|_| {
                (self.out)(&Response::InfoString(
                    "the search thread panicked".to_owned(),
                ));
                ThreadData::new()
            }));
        }
    }
}

impl Drop for Engine {
    /// Never leaves a search thread running past the engine, for example when stdin closes
    /// without a `quit`.
    fn drop(&mut self) {
        self.stop_search();
    }
}

use crate::movegen::Move;

/// Renders one search [`Report`] as an `info` line.
fn info(report: &Report<'_>) -> Info {
    let millis = u64::try_from(report.elapsed.as_millis()).unwrap_or(u64::MAX);
    let nps = (millis > 0).then(|| report.nodes.saturating_mul(1000) / millis);
    Info {
        depth: Some(report.depth),
        seldepth: Some(report.seldepth),
        score: Some(uci_score(report.score)),
        nodes: Some(report.nodes),
        nps,
        hashfull: Some(report.hashfull),
        time: Some(millis),
        pv: report.pv.to_vec(),
    }
}

/// A D-26 score as `info score` reports it: mate scores become a signed move count, and
/// everything else is centipawns.
fn uci_score(value: i32) -> Score {
    if value.abs() >= score::MATE_IN_MAX_PLY {
        let plies = score::MATE - value.abs();
        let moves = (plies + 1) / 2;
        Score::Mate(if value > 0 { moves } else { -moves })
    } else {
        Score::Cp(value)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{LazyLock, Mutex};

    use super::*;
    use crate::board::Position;

    static NET: LazyLock<Arc<Network>> =
        LazyLock::new(|| Arc::new(crate::eval::net::load().unwrap()));

    /// An engine whose output is collected as wire lines.
    fn engine() -> (Engine, Arc<Mutex<Vec<String>>>) {
        let lines = Arc::new(Mutex::new(Vec::new()));
        let sink_lines = Arc::clone(&lines);
        let sink: Sink = Arc::new(move |r: &Response| {
            sink_lines.lock().unwrap().push(r.to_string());
        });
        let identity = Identity {
            name: "Voyager test".to_owned(),
            author: "nobody".to_owned(),
        };
        (Engine::new(identity, Arc::clone(&NET), sink), lines)
    }

    fn send(engine: &mut Engine, line: &str) -> Flow {
        engine.handle(line.parse().unwrap())
    }

    fn count(lines: &Mutex<Vec<String>>, prefix: &str) -> usize {
        lines
            .lock()
            .unwrap()
            .iter()
            .filter(|l| l.starts_with(prefix))
            .count()
    }

    #[test]
    fn the_handshake_lists_identity_options_then_uciok() {
        let (mut engine, lines) = engine();
        send(&mut engine, "uci");
        let lines = lines.lock().unwrap();
        assert_eq!(lines.first().unwrap(), "id name Voyager test");
        assert_eq!(lines[1], "id author nobody");
        assert_eq!(lines.iter().filter(|l| l.starts_with("option ")).count(), 4);
        assert_eq!(lines.last().unwrap(), "uciok");
    }

    #[test]
    fn every_go_gets_exactly_one_bestmove() {
        let (mut engine, lines) = engine();
        send(&mut engine, "position startpos");
        send(&mut engine, "go wtime 1000 btime 1000");
        send(&mut engine, "stop");
        // A second stop after the search has finished emits nothing.
        send(&mut engine, "stop");
        send(&mut engine, "go depth 3");
        assert_eq!(send(&mut engine, "quit"), Flow::Quit);
        assert_eq!(count(&lines, "bestmove "), 2);
        // STUB(S1.8, S4.5): a real search returns a real move.
        assert!(lines.lock().unwrap().contains(&"bestmove 0000".to_owned()));
        assert!(count(&lines, "info depth") >= 2);
    }

    #[test]
    fn an_infinite_search_answers_isready_and_waits_for_stop() {
        let (mut engine, lines) = engine();
        send(&mut engine, "go infinite");
        thread::sleep(Duration::from_millis(20));
        assert!(engine.is_searching());
        assert_eq!(count(&lines, "bestmove"), 0);
        send(&mut engine, "isready");
        assert_eq!(count(&lines, "readyok"), 1);
        // A new `go` mid-search stops the old one, which answers for itself.
        send(&mut engine, "go infinite");
        assert_eq!(count(&lines, "bestmove"), 1);
        assert!(engine.is_searching());
        send(&mut engine, "stop");
        assert!(!engine.is_searching());
        assert_eq!(count(&lines, "bestmove"), 2);
    }

    #[test]
    fn quit_stops_a_running_search() {
        let (mut engine, lines) = engine();
        send(&mut engine, "go ponder");
        assert_eq!(send(&mut engine, "quit"), Flow::Quit);
        assert!(!engine.is_searching());
        assert_eq!(count(&lines, "bestmove"), 1);
    }

    #[test]
    fn ponderhit_releases_a_ponder_search() {
        let (mut engine, lines) = engine();
        send(&mut engine, "go ponder wtime 1000 btime 1000");
        thread::sleep(Duration::from_millis(20));
        assert_eq!(count(&lines, "bestmove"), 0);
        send(&mut engine, "ponderhit");
        // The search finishes on its own after the ponderhit. Joining it here must not need a
        // stop.
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while engine.is_searching() && std::time::Instant::now() < deadline {
            thread::sleep(Duration::from_millis(1));
        }
        assert!(!engine.is_searching());
        assert_eq!(count(&lines, "bestmove"), 1);
    }

    #[test]
    fn an_unresolved_move_is_reported_and_not_played() {
        let (mut engine, lines) = engine();
        send(&mut engine, "position startpos moves e2e4");
        assert_eq!(count(&lines, "info string move 0 (`e2e4`)"), 1);
        assert_eq!(engine.game().position(), &Position::startpos());
    }

    #[test]
    fn ucinewgame_clears_the_table_and_the_game() {
        let (mut engine, _) = engine();
        send(&mut engine, "position fen 8/8/8/4k3/8/8/4K3/8 w - - 0 1");
        send(&mut engine, "go");
        send(&mut engine, "stop");
        assert_eq!(engine.tt.age(), 1);
        send(&mut engine, "ucinewgame");
        assert_eq!(engine.tt.age(), 0);
        assert_eq!(engine.game().position(), &Position::startpos());
    }

    #[test]
    fn setoption_applies_or_reports() {
        let (mut engine, lines) = engine();
        send(&mut engine, "setoption name Hash value 64");
        assert_eq!(engine.tt.megabytes(), 64);
        assert_eq!(engine.options().hash(), 64);
        send(&mut engine, "setoption name Threads value 8");
        send(&mut engine, "setoption name Nullmove value true");
        assert_eq!(count(&lines, "info string option `Threads`"), 1);
        assert_eq!(count(&lines, "info string no such option"), 1);
    }

    #[test]
    fn perft_reports_a_total_and_no_bestmove() {
        let (mut engine, lines) = engine();
        send(&mut engine, "go perft 2");
        // STUB(S1.8): startpos at depth 2 is 400 once generation exists.
        assert_eq!(*lines.lock().unwrap(), ["Nodes searched: 0"]);
    }

    #[test]
    fn mate_scores_become_move_counts() {
        let cases = [
            (score::MATE - 1, Score::Mate(1)),
            (score::MATE - 3, Score::Mate(2)),
            (-(score::MATE - 2), Score::Mate(-1)),
            (35, Score::Cp(35)),
            (-score::TB_WIN, Score::Cp(-score::TB_WIN)),
        ];
        for (value, expected) in cases {
            assert_eq!(uci_score(value), expected, "{value}");
        }
    }
}
