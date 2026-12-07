//! Game control: the engine's state between commands, and the lifecycle of its searches.
//!
//! This is the top library layer. It depends on every module below it and is driven only by
//! the binary target. It owns:
//! - the [`Game`] (root, moves and repetition keys)
//! - the [`Options`]
//! - the transposition table and the per-thread state of every search thread
//! - the search (and perft) worker thread
//!
//! It owns no I/O. Commands arrive as typed values on an [`Input`] channel, and every line it
//! emits goes as a typed [`Response`] onto a [`Sink`] channel. `main.rs` owns the far end of both.
//!
//! **Threading (D-37).** Three threads meet here:
//! - the reader in `main.rs` sends [`Input`]s
//! - the control loop, [`Engine::run`], receives them
//! - the writer in `main.rs` is the only receiver of the [`Sink`]
//!
//! `go` spawns a worker with an explicit stack size (INVARIANT 21). The worker is the search's
//! main thread: with `Threads` above 1 it spawns the helpers and joins them before it returns
//! (Lazy SMP, D-24). It sends the `info` lines and exactly one `bestmove` (INVARIANT 32), then
//! hands the [`ThreadSet`] back when joined. The control loop never waits on a search except to stop one, so `stop`,
//! `ponderhit` and `quit` are handled the moment they arrive, however deep the search is.
//! `stop`, `quit`, `ucinewgame`, a closed input channel and dropping the [`Engine`] all raise
//! the shared stop flag and join, so none of them can deadlock against a running search.

mod game;
mod options;

use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender};
use std::thread::{self, JoinHandle};
use std::time::Duration;

pub use game::{Game, GameError};
pub use options::{Changed, OptionError, Options};

use crate::board::Color;
use crate::eval::{Network, score};
use crate::movegen::{self, Move};
use crate::search::strength::{self, Level, Strength};
use crate::search::{
    self, Limits, Report, SEARCH_STACK, Shared, Signals, ThreadSet, TranspositionTable,
    syzygy::Syzygy,
};
use crate::uci::{self, Command, Go, Info, Response, Score, UciParseError};

/// Where the engine's output goes: one [`Response`] per wire line. The control loop and the
/// worker each hold a clone. The one receiver, the writer thread in `main.rs`, writes each
/// value as one whole line, so lines never interleave.
///
/// The channel is unbounded on purpose: a GUI that stops reading must never block the search
/// inside a send, or stopping that search could hang.
pub type Sink = Sender<Response>;

/// One line from the reader: a parsed command, or the reason it didn't parse. The reader
/// drops blank lines and passes everything else on, so the control loop, which knows whether
/// `debug` is on, decides what to report.
pub type Input = Result<Command, UciParseError>;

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
    /// A strength-limited search's table, of the size its levels were fitted at
    /// (`strength::HASH_MB`, D-46), made when the first one runs. The search clears it itself.
    strength_tt: Option<Arc<TranspositionTable>>,
    /// The game's seed for a strength-limited search's draws (D-46). It advances at
    /// `ucinewgame`, so the games vary, and a fresh process replays the same ones.
    game_seed: u64,
    /// The stop and ponder flags, shared with the search thread (D-37).
    signals: Arc<Signals>,
    /// The open Syzygy tables, if `SyzygyPath` names any (D-33). The search borrows them
    /// through this `Arc`; the prober's own handle is never cloned, which keeps its root (DTZ)
    /// probe available.
    syzygy: Option<Arc<Syzygy>>,
    /// Every search thread's private state while no worker runs. A running worker owns it,
    /// and it comes back when the worker is joined.
    threads: Option<ThreadSet>,
    /// The running (or finished but not yet joined) search or perft.
    search: Option<Worker>,
}

/// What the worker thread is doing, which decides what its join owes the GUI.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Work {
    /// A `go`. It owes exactly one `bestmove` (INVARIANT 32).
    Search,
    /// A `go perft`, which owes no `bestmove`.
    Perft,
}

/// The worker thread and what it is doing.
struct Worker {
    /// What it is doing.
    work: Work,
    /// The thread, which hands the [`ThreadSet`] back when joined.
    handle: JoinHandle<ThreadSet>,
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
            strength_tt: None,
            game_seed: 0,
            options,
            debug: false,
            signals: Arc::new(Signals::new()),
            syzygy: None,
            threads: Some(ThreadSet::new(1)),
            search: None,
        }
    }

    /// The control loop: handles each [`Input`] as it arrives, until `quit` or until the
    /// channel closes (the reader saw EOF), which counts as `quit`.
    ///
    /// It consumes the engine. When it returns, any search has been stopped and joined, its
    /// `bestmove` is already on the [`Sink`], and every sender this engine held has been
    /// dropped. The writer can then drain the channel and see it close.
    pub fn run(mut self, incoming: Receiver<Input>) {
        for input in incoming {
            match input {
                Ok(command) => {
                    if self.handle(command) == Flow::Quit {
                        return;
                    }
                }
                Err(error) => self.report(&error),
            }
        }
        self.stop_search();
    }

    /// Handles one command. Returns [`Flow::Quit`] after `quit`.
    pub fn handle(&mut self, command: Command) -> Flow {
        match command {
            Command::Uci => {
                self.emit(Response::IdName(self.identity.name.clone()));
                self.emit(Response::IdAuthor(self.identity.author.clone()));
                for decl in Options::declarations() {
                    self.emit(Response::Option(decl));
                }
                self.emit(Response::UciOk);
            }
            Command::Debug(on) => self.debug = on,
            // Answered at once, even mid-search: a GUI uses it to check the engine is alive.
            Command::IsReady => self.emit(Response::ReadyOk),
            Command::SetOption { name, value } => self.set_option(&name, value.as_deref()),
            // Voyager needs no registration, so there is nothing to check and no
            // `registration` to send.
            Command::Register(_) => self.diagnose("registration is not required; ignored"),
            Command::UciNewGame => {
                self.stop_search();
                // INVARIANT 30: bench reproducibility and SPRT independence rest on this.
                self.tt.clear();
                if let Some(threads) = &mut self.threads {
                    threads.clear();
                }
                self.game = Game::new();
                self.game_seed = self.game_seed.wrapping_add(1);
            }
            Command::Position { root, moves } => {
                if let Err(error) = self.game.set(root, &moves) {
                    self.emit(Response::info_string(error.to_string()));
                }
            }
            Command::Go(go) => self.go(&go),
            Command::Perft(depth) => self.perft(depth),
            // Ignored when nothing is running (`docs/uci.md` §6.9).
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

    /// Whether a search or perft is still running.
    #[must_use]
    pub fn is_searching(&self) -> bool {
        self.search
            .as_ref()
            .is_some_and(|w| !w.handle.is_finished())
    }

    /// Sends one line to the writer. If the writer has gone (stdout closed), there is nobody
    /// to tell, so the line is dropped.
    fn emit(&self, response: Response) {
        let _ = self.out.send(response);
    }

    /// Emits `text` as `info string` only under `debug on`.
    fn diagnose(&self, text: &str) {
        if self.debug {
            self.emit(Response::info_string(text));
        }
    }

    /// Reports a line that did not parse. A line with no command keyword is ignored, as
    /// `docs/uci.md` §2.5 rule 13 says, unless `debug` is on. A recognized command with bad
    /// arguments is always reported, since the GUI meant something by it.
    fn report(&self, error: &UciParseError) {
        match error {
            UciParseError::Empty => {}
            UciParseError::Unknown(_) => self.diagnose(&error.to_string()),
            UciParseError::BadArguments { .. } => {
                self.emit(Response::info_string(error.to_string()));
            }
        }
    }

    /// `setoption`. A new `Hash` takes effect at the next search. A running search keeps the
    /// table it started with. A new `SyzygyPath` stops a running search first: the prober
    /// allows one set of open tables per process, so the old set must close before the new
    /// one opens.
    fn set_option(&mut self, name: &str, value: Option<&str>) {
        match self.options.set(name, value) {
            Ok(Changed::Hash(mb)) => self.tt = Arc::new(TranspositionTable::new(mb)),
            Ok(Changed::SyzygyPath) => self.open_syzygy(),
            Ok(
                Changed::Threads
                | Changed::MoveOverhead
                | Changed::Ponder
                | Changed::LimitStrength
                | Changed::Elo
                | Changed::Param,
            ) => {}
            Err(error) => self.emit(Response::info_string(error.to_string())),
        }
    }

    /// Closes any open tables and opens `SyzygyPath`'s, reporting what was found (D-33).
    fn open_syzygy(&mut self) {
        self.stop_search();
        // The worker is joined, so this is the last reference: the old tables close here.
        self.syzygy = None;
        let path = self.options.syzygy_path().to_owned();
        if path.is_empty() {
            return;
        }
        match Syzygy::open(&path) {
            Ok(tables) => {
                self.emit(Response::info_string(format!(
                    "Syzygy: {}-piece tables from {path}",
                    tables.max_pieces()
                )));
                self.syzygy = Some(Arc::new(tables));
            }
            Err(error) => self.emit(Response::info_string(format!("{error} in {path}"))),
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
            self.emit(Response::info_string(format!("limits {limits:?}")));
            if let Some(strength) = limits.strength {
                let settings = strength.level.settings();
                self.emit(Response::info_string(format!(
                    "strength: {} nodes, temperature {} millionths, book {:?}",
                    settings.nodes, settings.temperature, settings.book
                )));
            }
        }

        let root = self.game.position().clone();
        let history = self.game.history().to_vec();
        self.signals.reset(go.ponder);
        let signals = Arc::clone(&self.signals);
        let tt = if limits.strength.is_some() {
            Arc::clone(
                self.strength_tt
                    .get_or_insert_with(|| Arc::new(TranspositionTable::new(strength::HASH_MB))),
            )
        } else {
            Arc::clone(&self.tt)
        };
        let net = Arc::clone(&self.net);
        let syzygy = self.syzygy.clone();
        let out = self.out.clone();
        let params = self.options.params();
        let count = self.options.threads();

        let spawned = self.spawn_worker(Work::Search, move |threads| {
            // On the worker, so that allocating new threads' state never holds up the
            // control loop.
            threads.resize(count);
            threads.set_params(params);
            let shared = Shared {
                signals: &signals,
                tt: &tt,
                net: &net,
                syzygy: syzygy.as_deref(),
            };
            let result = search::search_threads(&root, &history, &limits, shared, threads, |r| {
                let _ = out.send(Response::Info(info(r)));
            });
            let _ = out.send(Response::BestMove {
                best: result.best,
                ponder: result.ponder,
            });
        });
        if let Err(error) = spawned {
            // Still exactly one `bestmove` for this `go` (INVARIANT 32).
            self.emit(Response::info_string(format!(
                "could not start the search thread: {error}"
            )));
            self.emit(Response::BestMove {
                best: Move::NONE,
                ponder: None,
            });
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
                None => self.emit(Response::info_string(format!(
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
            strength: self.options.limit_strength().then(|| Strength {
                level: Level::Elo(self.options.elo()),
                seed: self.game_seed,
            }),
        }
    }

    /// `go perft <depth>`: divide output and a total, with no `bestmove` (INVARIANT 32's
    /// carve-out). It runs on the worker, like a search, so `isready` is still answered while
    /// it counts. A running search is stopped first, as for `go`.
    ///
    /// `stop`, `quit` and a new `go` raise the stop flag, which the count polls, so none of
    /// them waits on a deep perft (D-37). An abandoned count has no total to report, so it
    /// says so in an `info string` instead.
    fn perft(&mut self, depth: u8) {
        self.stop_search();
        let mut position = self.game.position().clone();
        self.signals.reset(false);
        let signals = Arc::clone(&self.signals);
        let out = self.out.clone();
        let spawned = self.spawn_worker(Work::Perft, move |_| {
            let total = movegen::divide(
                &mut position,
                depth,
                || signals.is_stopped(),
                |mv, nodes| {
                    let _ = out.send(Response::PerftDivide { mv, nodes });
                },
            );
            let _ = out.send(match total {
                Some(total) => Response::PerftTotal(total),
                None => Response::info_string("perft stopped before it finished".to_owned()),
            });
        });
        if let Err(error) = spawned {
            self.emit(Response::info_string(format!(
                "could not start the perft thread: {error}"
            )));
        }
    }

    /// Spawns the worker with its explicit stack size (INVARIANT 21), lending it the
    /// [`ThreadSet`] until it is joined. There must be no worker running.
    fn spawn_worker(
        &mut self,
        work: Work,
        job: impl FnOnce(&mut ThreadSet) + Send + 'static,
    ) -> Result<(), String> {
        debug_assert!(self.search.is_none(), "a worker is already running");
        let mut threads = self.threads.take().unwrap_or_else(|| ThreadSet::new(1));
        let spawned = thread::Builder::new()
            .name("search".to_owned())
            .stack_size(SEARCH_STACK)
            .spawn(move || {
                job(&mut threads);
                threads
            });
        match spawned {
            Ok(handle) => {
                self.search = Some(Worker { work, handle });
                Ok(())
            }
            Err(error) => {
                self.threads = Some(ThreadSet::new(1));
                Err(error.to_string())
            }
        }
    }

    /// Raises the stop flag and joins the worker, if one is running. A search emits its own
    /// `bestmove` on the way out.
    fn stop_search(&mut self) {
        if self.search.is_some() {
            self.signals.stop();
            self.join();
        }
    }

    /// Joins the worker and takes the [`ThreadSet`] back.
    ///
    /// A search that panicked never sent its `bestmove`, so it is sent here instead: the GUI
    /// is owed exactly one for its `go` (INVARIANT 32), and without it the GUI waits forever.
    fn join(&mut self) {
        if let Some(Worker { work, handle }) = self.search.take() {
            self.threads = Some(handle.join().unwrap_or_else(|_| {
                self.emit(Response::info_string("the search thread panicked"));
                if work == Work::Search {
                    self.emit(Response::BestMove {
                        best: Move::NONE,
                        ponder: None,
                    });
                }
                ThreadSet::new(1)
            }));
        }
    }
}

impl Drop for Engine {
    /// Never leaves a worker running past the engine.
    fn drop(&mut self) {
        self.stop_search();
    }
}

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
        tbhits: (report.tbhits > 0).then_some(report.tbhits),
        time: Some(millis),
        pv: report.pv.to_vec(),
        ..Info::default()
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
    use std::sync::LazyLock;
    use std::sync::mpsc::{self, RecvTimeoutError};
    use std::time::Instant;

    use super::*;
    use crate::board::Position;
    use crate::movegen::MoveFlag;

    static NET: LazyLock<Arc<Network>> =
        LazyLock::new(|| Arc::new(crate::eval::net::load().unwrap()));

    /// How long a test waits for something that should happen at once.
    const PATIENCE: Duration = Duration::from_secs(5);

    fn identity() -> Identity {
        Identity {
            name: "Voyager test".to_owned(),
            author: "nobody".to_owned(),
        }
    }

    /// The wire lines an engine has sent, collected from its sink.
    struct Lines {
        rx: Receiver<Response>,
        seen: Vec<String>,
    }

    impl Lines {
        /// Collects everything sent so far.
        fn drain(&mut self) -> &[String] {
            self.seen.extend(self.rx.try_iter().map(|r| r.to_string()));
            &self.seen
        }

        fn count(&mut self, prefix: &str) -> usize {
            self.drain()
                .iter()
                .filter(|l| l.starts_with(prefix))
                .count()
        }

        /// Waits for a line starting with `prefix`, panicking after [`PATIENCE`].
        fn wait_for(&mut self, prefix: &str) {
            let deadline = Instant::now() + PATIENCE;
            if self.seen.iter().any(|l| l.starts_with(prefix)) {
                return;
            }
            loop {
                let left = deadline.saturating_duration_since(Instant::now());
                match self.rx.recv_timeout(left) {
                    Ok(r) => {
                        let line = r.to_string();
                        let found = line.starts_with(prefix);
                        self.seen.push(line);
                        if found {
                            return;
                        }
                    }
                    Err(e) => panic!("no `{prefix}` line ({e:?}); saw {:#?}", self.seen),
                }
            }
        }

        /// Collects every line until the sink closes, which proves every sender is gone.
        fn until_closed(&mut self) -> &[String] {
            loop {
                match self.rx.recv_timeout(PATIENCE) {
                    Ok(r) => self.seen.push(r.to_string()),
                    Err(RecvTimeoutError::Disconnected) => return &self.seen,
                    Err(RecvTimeoutError::Timeout) => panic!("the sink never closed"),
                }
            }
        }
    }

    /// An engine driven directly through `handle`.
    fn engine() -> (Engine, Lines) {
        let (tx, rx) = mpsc::channel();
        let lines = Lines {
            rx,
            seen: Vec::new(),
        };
        (Engine::new(identity(), Arc::clone(&NET), tx), lines)
    }

    fn send(engine: &mut Engine, line: &str) -> Flow {
        engine.handle(line.parse().unwrap())
    }

    /// An engine running its own control loop on a thread, fed through a channel the way the
    /// reader in `main.rs` feeds it.
    struct Running {
        input: Option<Sender<Input>>,
        lines: Lines,
        control: Option<JoinHandle<()>>,
    }

    impl Running {
        fn start() -> Self {
            let (input, incoming) = mpsc::channel();
            let (engine, lines) = engine();
            let control = thread::spawn(move || engine.run(incoming));
            Self {
                input: Some(input),
                lines,
                control: Some(control),
            }
        }

        fn send(&self, line: &str) {
            self.input.as_ref().unwrap().send(line.parse()).unwrap();
        }

        /// Closes the input channel, as the reader does at EOF.
        fn close_input(&mut self) {
            self.input = None;
        }

        /// Asserts the control loop finishes within `limit`.
        fn finishes_within(&mut self, limit: Duration) {
            let control = self.control.take().unwrap();
            let deadline = Instant::now() + limit;
            while !control.is_finished() {
                assert!(Instant::now() < deadline, "the control loop did not finish");
                thread::sleep(Duration::from_millis(1));
            }
            control.join().unwrap();
        }
    }

    #[test]
    fn syzygy_path_opens_reports_and_closes_tables() {
        // The prober's one-instance lock, for the whole test.
        let _guard = crate::search::syzygy::tests::lock();
        let (mut engine, mut lines) = engine();
        send(
            &mut engine,
            "setoption name SyzygyPath value /no/such/syzygy/dir",
        );
        assert_eq!(
            lines.drain().last().unwrap(),
            "info string no Syzygy tables found in /no/such/syzygy/dir"
        );
        assert!(engine.syzygy.is_none());
        let Ok(path) = std::env::var("VOYAGER_SYZYGY") else {
            eprintln!("VOYAGER_SYZYGY unset: the rest skipped");
            return;
        };
        send(
            &mut engine,
            &format!("setoption name SyzygyPath value {path}"),
        );
        assert_eq!(
            lines.drain().last().unwrap(),
            &format!("info string Syzygy: 5-piece tables from {path}")
        );
        // A tablebase root is answered from the tables at once, with `tbhits`.
        send(&mut engine, "position fen 7k/8/6K1/8/8/8/8/1Q6 w - - 0 1");
        send(&mut engine, "go depth 20");
        lines.wait_for("bestmove");
        let out = lines.drain();
        assert!(out.iter().any(|l| l.contains(" tbhits 1 ")), "{out:?}");
        assert_eq!(out.last().unwrap(), "bestmove b1b8");
        send(&mut engine, "setoption name SyzygyPath value <empty>");
        assert!(engine.syzygy.is_none());
    }

    #[test]
    fn the_handshake_lists_identity_options_then_uciok() {
        let (mut engine, mut lines) = engine();
        send(&mut engine, "uci");
        let lines = lines.drain();
        assert_eq!(lines.first().unwrap(), "id name Voyager test");
        assert_eq!(lines[1], "id author nobody");
        // The seven D-36 options, plus the registry in a `tune` build (INVARIANT 31).
        let options = 7 + crate::search::REGISTRY.len();
        assert_eq!(
            lines.iter().filter(|l| l.starts_with("option ")).count(),
            options
        );
        assert_eq!(lines.last().unwrap(), "uciok");
    }

    #[test]
    fn every_go_gets_exactly_one_bestmove() {
        let (mut engine, mut lines) = engine();
        send(&mut engine, "position startpos");
        send(&mut engine, "go wtime 1000 btime 1000");
        send(&mut engine, "stop");
        // A second stop after the search has finished emits nothing.
        send(&mut engine, "stop");
        send(&mut engine, "go depth 3");
        assert_eq!(send(&mut engine, "quit"), Flow::Quit);
        assert_eq!(lines.count("bestmove "), 2);
        // Every `bestmove` names a legal move of the starting position, never `0000`. A search
        // that finished depth 2 before the stop also names a `ponder` move after it.
        for line in lines.drain().iter().filter(|l| l.starts_with("bestmove ")) {
            let token: Move = line.split_whitespace().nth(1).unwrap().parse().unwrap();
            assert!(
                uci::resolve(&Position::startpos(), token).is_some(),
                "{line}"
            );
        }
        assert!(lines.count("info depth") >= 2);
    }

    #[test]
    fn an_infinite_search_answers_isready_and_waits_for_stop() {
        let (mut engine, mut lines) = engine();
        send(&mut engine, "go infinite");
        thread::sleep(Duration::from_millis(20));
        assert!(engine.is_searching());
        assert_eq!(lines.count("bestmove"), 0);
        send(&mut engine, "isready");
        assert_eq!(lines.count("readyok"), 1);
        // A new `go` mid-search stops the old one, which answers for itself.
        send(&mut engine, "go infinite");
        assert_eq!(lines.count("bestmove"), 1);
        assert!(engine.is_searching());
        send(&mut engine, "stop");
        assert!(!engine.is_searching());
        assert_eq!(lines.count("bestmove"), 2);
    }

    #[test]
    fn quit_stops_a_running_search() {
        let (mut engine, mut lines) = engine();
        send(&mut engine, "go ponder");
        assert_eq!(send(&mut engine, "quit"), Flow::Quit);
        assert!(!engine.is_searching());
        assert_eq!(lines.count("bestmove"), 1);
    }

    #[test]
    fn ponderhit_releases_a_ponder_search() {
        let (mut engine, mut lines) = engine();
        send(&mut engine, "go ponder wtime 1000 btime 1000");
        thread::sleep(Duration::from_millis(20));
        assert_eq!(lines.count("bestmove"), 0);
        send(&mut engine, "ponderhit");
        // The search finishes on its own after the ponderhit. Joining it here must not need a
        // stop.
        let deadline = Instant::now() + PATIENCE;
        while engine.is_searching() && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(1));
        }
        assert!(!engine.is_searching());
        assert_eq!(lines.count("bestmove"), 1);
    }

    #[test]
    fn an_unresolved_move_is_reported_and_not_played() {
        let (mut engine, mut lines) = engine();
        send(&mut engine, "position startpos moves e2e5");
        assert_eq!(lines.count("info string move 0 (`e2e5`)"), 1);
        assert_eq!(engine.game().position(), &Position::startpos());
    }

    #[test]
    fn position_moves_are_resolved_and_played() {
        // D-38: tokens resolve by generation, so the flags come from the generator. This line
        // has a double push, a capture, en passant and a king-side castle.
        let (mut engine, mut lines) = engine();
        send(
            &mut engine,
            "position startpos moves e2e4 g8f6 e4e5 d7d5 e5d6 e7d6 g1f3 f8e7 f1c4 e8g8 e1g1",
        );
        assert_eq!(lines.count("info string"), 0, "{:#?}", lines.drain());
        let game = engine.game();
        assert_eq!(game.moves().len(), 11);
        let flags: Vec<MoveFlag> = game.moves().iter().map(|m| m.flag()).collect();
        assert_eq!(flags[0], MoveFlag::DoublePawnPush);
        assert_eq!(flags[4], MoveFlag::EnPassant);
        assert_eq!(flags[5], MoveFlag::Capture);
        assert_eq!(flags[9], MoveFlag::KingCastle);
        assert_eq!(flags[10], MoveFlag::KingCastle);
        assert_eq!(
            crate::notation::fen::serialize(game.position()),
            "rnbq1rk1/ppp1bppp/3p1n2/8/2B5/5N2/PPPP1PPP/RNBQ1RK1 b - - 5 6"
        );
    }

    #[test]
    fn searchmoves_restricts_the_root_to_the_legal_tokens() {
        let (mut engine, mut lines) = engine();
        send(&mut engine, "position startpos");
        send(&mut engine, "go depth 1 searchmoves g1f3 e2e5");
        send(&mut engine, "stop");
        // The illegal token is reported and ignored; the legal one is all the root searches.
        assert_eq!(lines.count("info string searchmoves: `e2e5`"), 1);
        lines.wait_for("bestmove ");
        assert!(
            lines.drain().contains(&"bestmove g1f3".to_owned()),
            "{:#?}",
            lines.drain()
        );
    }

    #[test]
    fn ucinewgame_clears_the_table_and_the_game() {
        let (mut engine, _lines) = engine();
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
        let (mut engine, mut lines) = engine();
        send(&mut engine, "setoption name Hash value 64");
        assert_eq!(engine.tt.megabytes(), 64);
        assert_eq!(engine.options().hash(), 64);
        send(&mut engine, "setoption name Threads value 8");
        assert_eq!(engine.options().threads(), 8);
        send(&mut engine, "setoption name Threads value 1025");
        assert_eq!(engine.options().threads(), 8);
        send(&mut engine, "setoption name Nullmove value true");
        assert_eq!(lines.count("info string option `Threads`"), 1);
        assert_eq!(lines.count("info string no such option"), 1);
    }

    #[test]
    fn a_limited_strength_plays_its_level_and_varies_by_game() {
        let (mut engine, mut lines) = engine();
        send(&mut engine, "setoption name UCI_LimitStrength value true");
        send(&mut engine, "setoption name UCI_Elo value 1500");
        assert!(engine.options().limit_strength());
        // Out of the book, so the level searches its node budget.
        let middlegame =
            "position fen r3k2r/p1ppqpb1/bn2pnp1/3PN3/1p2P3/2N2Q1p/PPPBBPPP/R3K2R w KQkq - 0 1";
        let play = |engine: &mut Engine, lines: &mut Lines| {
            send(engine, middlegame);
            send(engine, "go wtime 600000 btime 600000");
            lines.wait_for("bestmove ");
            let bestmove = lines
                .drain()
                .iter()
                .rev()
                .find(|l| l.starts_with("bestmove "))
                .unwrap()
                .clone();
            lines.seen.clear();
            bestmove
        };
        let first = play(&mut engine, &mut lines);
        assert_eq!(play(&mut engine, &mut lines), first, "same game, same move");
        // The searches used the strength table, not `Hash`'s.
        assert_eq!(engine.tt.age(), 0);
        assert!(engine.strength_tt.is_some());
        let mut moves = std::collections::HashSet::from([first]);
        for _ in 0..8 {
            send(&mut engine, "ucinewgame");
            moves.insert(play(&mut engine, &mut lines));
        }
        assert!(moves.len() > 1, "new games draw other moves: {moves:?}");
    }

    #[test]
    fn perft_reports_a_total_and_no_bestmove() {
        let (mut engine, mut lines) = engine();
        send(&mut engine, "go perft 2");
        // Perft runs on the worker. Dropping the engine joins it.
        drop(engine);
        let seen = lines.until_closed();
        // Twenty root moves with twenty replies each, then the total; no `bestmove`.
        assert_eq!(seen.len(), 21, "{seen:#?}");
        assert!(seen[..20].iter().all(|l| l.ends_with(": 20")), "{seen:#?}");
        assert_eq!(seen[20], "Nodes searched: 400");
        assert!(seen.iter().all(|l| !l.starts_with("bestmove")));
    }

    #[test]
    fn stop_and_quit_end_a_deep_perft_promptly() {
        // Depth 10 from the start is about 70 trillion nodes: only the stop flag ends it.
        let (mut engine, mut lines) = engine();
        send(&mut engine, "go perft 10");
        thread::sleep(Duration::from_millis(20));
        assert!(engine.is_searching());
        send(&mut engine, "stop");
        assert!(!engine.is_searching());
        assert_eq!(lines.count("info string perft stopped"), 1);
        assert_eq!(lines.count("Nodes searched"), 0);

        send(&mut engine, "go perft 10");
        assert_eq!(send(&mut engine, "quit"), Flow::Quit);
        assert!(!engine.is_searching());
        assert_eq!(lines.count("info string perft stopped"), 2);
        assert_eq!(lines.count("bestmove"), 0);
    }

    #[test]
    fn a_panicking_search_still_answers_with_one_bestmove() {
        let (mut engine, mut lines) = engine();
        engine
            .spawn_worker(Work::Search, |_| panic!("a search bug"))
            .unwrap();
        send(&mut engine, "stop");
        assert_eq!(
            lines.drain(),
            ["info string the search thread panicked", "bestmove 0000"]
        );
        // A panicking perft owes no `bestmove`, and the engine keeps working afterwards.
        engine
            .spawn_worker(Work::Perft, |_| panic!("a perft bug"))
            .unwrap();
        send(&mut engine, "go depth 1");
        send(&mut engine, "quit");
        assert_eq!(lines.count("info string the search thread panicked"), 2);
        assert_eq!(lines.count("bestmove "), 2);
    }

    #[test]
    fn parse_errors_are_reported_by_kind() {
        let mut running = Running::start();
        running.send("go sideways");
        running.send("isready");
        running.lines.wait_for("readyok");
        assert_eq!(running.lines.count("info string bad arguments for `go`"), 1);
        // No keyword at all: ignored (§2.5 rule 13), unless `debug` is on.
        running
            .input
            .as_ref()
            .unwrap()
            .send("joho".parse())
            .unwrap();
        running.send("register later");
        running.send("debug on");
        running
            .input
            .as_ref()
            .unwrap()
            .send("lala".parse())
            .unwrap();
        running.send("register later");
        running.send("quit");
        running.finishes_within(PATIENCE);
        let lines = running.lines.until_closed();
        let strings: Vec<_> = lines
            .iter()
            .filter(|l| l.starts_with("info string"))
            .collect();
        assert_eq!(
            strings,
            [
                "info string bad arguments for `go`: unknown parameter `sideways`",
                "info string unknown command: lala",
                "info string registration is not required; ignored",
            ]
        );
    }

    #[test]
    fn stop_mid_search_yields_exactly_one_bestmove() {
        let mut running = Running::start();
        running.send("go infinite");
        // The search has started once its first `info` is out.
        running.lines.wait_for("info depth");
        assert_eq!(running.lines.count("bestmove"), 0);
        running.send("stop");
        running.lines.wait_for("bestmove");
        // A late `stop` and a `ponderhit` with nothing running change nothing.
        running.send("stop");
        running.send("ponderhit");
        running.send("isready");
        running.lines.wait_for("readyok");
        running.send("quit");
        running.finishes_within(PATIENCE);
        let lines = running.lines.until_closed();
        assert_eq!(
            lines.iter().filter(|l| l.starts_with("bestmove")).count(),
            1
        );
    }

    #[test]
    fn quit_during_a_search_returns_promptly() {
        let mut running = Running::start();
        running.send("go infinite");
        running.lines.wait_for("info depth");
        running.send("quit");
        running.finishes_within(Duration::from_secs(1));
        let lines = running.lines.until_closed();
        assert_eq!(
            lines.iter().filter(|l| l.starts_with("bestmove")).count(),
            1
        );
        assert!(lines.last().unwrap().starts_with("bestmove"), "{lines:#?}");
    }

    #[test]
    fn a_closed_input_acts_as_quit_and_drains_the_bestmove() {
        let mut running = Running::start();
        running.send("go ponder");
        running.lines.wait_for("info depth");
        running.close_input();
        running.finishes_within(Duration::from_secs(1));
        // The sink closes only after the search's `bestmove`: nothing is lost.
        let lines = running.lines.until_closed();
        assert_eq!(
            lines.iter().filter(|l| l.starts_with("bestmove")).count(),
            1
        );
        assert!(lines.last().unwrap().starts_with("bestmove"), "{lines:#?}");
    }

    #[test]
    fn go_ponder_then_ponderhit_finishes_without_stop() {
        let mut running = Running::start();
        running.send("go ponder wtime 1000 btime 1000");
        running.lines.wait_for("info depth");
        // While pondering, no `bestmove` may come before `ponderhit` or `stop`.
        running.send("isready");
        running.lines.wait_for("readyok");
        assert_eq!(running.lines.count("bestmove"), 0);
        running.send("ponderhit");
        running.lines.wait_for("bestmove");
        running.send("quit");
        running.finishes_within(PATIENCE);
        let lines = running.lines.until_closed();
        assert_eq!(
            lines.iter().filter(|l| l.starts_with("bestmove")).count(),
            1
        );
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
