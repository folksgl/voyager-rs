//! The `voyager` binary, driven over real pipes the way a GUI drives it.
//!
//! `uci_protocol.rs` checks the library's decisions. This file checks what only the running
//! process can show: the reader, control and writer threads together. That means whole lines
//! on stdout, a prompt exit on `quit` while stdin is still open, a clean exit on EOF with the
//! last `bestmove` drained, and no crash on malformed bytes. It also runs the binary's
//! `genfens` mode as `OpenBench` does.

use std::fmt::Write as _;
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, Command, ExitStatus, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::{Duration, Instant};

use voyager::uci::Response;

/// How long a test waits for something that should happen at once.
const PATIENCE: Duration = Duration::from_secs(10);

/// A running engine, with its stdout read line by line on a helper thread so the test can
/// wait with a deadline.
struct Engine {
    child: Child,
    stdin: Option<ChildStdin>,
    lines: Receiver<String>,
    seen: Vec<String>,
}

impl Engine {
    fn start() -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_voyager"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("the engine starts");
        let stdout = child.stdout.take().unwrap();
        let (tx, lines) = mpsc::channel();
        thread::spawn(move || {
            for line in BufReader::new(stdout).lines() {
                if tx.send(line.unwrap()).is_err() {
                    break;
                }
            }
        });
        let stdin = child.stdin.take();
        Self {
            child,
            stdin,
            lines,
            seen: Vec::new(),
        }
    }

    fn send_bytes(&mut self, bytes: &[u8]) {
        let stdin = self.stdin.as_mut().unwrap();
        stdin.write_all(bytes).unwrap();
        stdin.flush().unwrap();
    }

    fn send(&mut self, line: &str) {
        self.send_bytes(format!("{line}\n").as_bytes());
    }

    /// Waits for a stdout line starting with `prefix`.
    fn wait_for(&mut self, prefix: &str) {
        if self.seen.iter().any(|l| l.starts_with(prefix)) {
            return;
        }
        let deadline = Instant::now() + PATIENCE;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            match self.lines.recv_timeout(left) {
                Ok(line) => {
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

    /// Closes stdin, as a GUI does when it goes away without `quit`.
    fn close_stdin(&mut self) {
        self.stdin = None;
    }

    /// Waits for the process to exit within `limit`, then returns its status and every line
    /// it wrote. stdin stays open unless the test closed it, so this shows the engine does not
    /// wait on its reader.
    fn exit_within(mut self, limit: Duration) -> (ExitStatus, Vec<String>) {
        let deadline = Instant::now() + limit;
        let status = loop {
            if let Some(status) = self.child.try_wait().unwrap() {
                break status;
            }
            if Instant::now() >= deadline {
                let _ = self.child.kill();
                panic!("the engine did not exit; saw {:#?}", self.seen);
            }
            thread::sleep(Duration::from_millis(5));
        };
        // The pipe closes when the process exits, so this ends.
        self.seen.extend(self.lines.iter());
        (status, self.seen)
    }
}

fn count(lines: &[String], prefix: &str) -> usize {
    lines.iter().filter(|l| l.starts_with(prefix)).count()
}

#[test]
fn every_line_of_a_busy_session_is_whole() {
    const ROUNDS: usize = 40;
    let mut engine = Engine::start();
    let mut script = String::from("uci\nisready\n");
    for _ in 0..ROUNDS {
        // Each round asks for four `bestmove`s and one `readyok`.
        script.push_str(
            "position startpos\ngo wtime 100 btime 100\ngo infinite\nisready\nstop\n\
             go ponder\nponderhit\ngo depth 1\n",
        );
    }
    script.push_str("quit\n");
    engine.send_bytes(script.as_bytes());
    let (status, lines) = engine.exit_within(PATIENCE);

    assert!(status.success(), "{status}");
    for line in &lines {
        assert!(
            line.parse::<Response>().is_ok(),
            "a torn or malformed line: {line:?}"
        );
    }
    assert_eq!(count(&lines, "uciok"), 1);
    assert_eq!(count(&lines, "readyok"), 1 + ROUNDS);
    assert_eq!(count(&lines, "bestmove "), 4 * ROUNDS, "{lines:#?}");
}

#[test]
fn a_multithreaded_session_gets_one_legal_bestmove_per_go() {
    // Lazy SMP (D-24): the thread count changes between searches, and every kind of `go`
    // still ends in exactly one `bestmove`, with `isready` answered mid-search.
    const ROUNDS: usize = 10;
    let mut engine = Engine::start();
    let mut script = String::from("uci\nisready\n");
    for round in 0..ROUNDS {
        let threads = [4, 1, 3][round % 3];
        write!(
            script,
            "setoption name Threads value {threads}\nposition startpos moves e2e4\n\
             go movetime 30\ngo infinite\nisready\nstop\ngo ponder\nponderhit\ngo depth 6\n\
             ucinewgame\n"
        )
        .unwrap();
    }
    script.push_str("quit\n");
    engine.send_bytes(script.as_bytes());
    let (status, lines) = engine.exit_within(PATIENCE);

    assert!(status.success(), "{status}");
    assert_eq!(count(&lines, "readyok"), 1 + ROUNDS);
    let bestmoves: Vec<_> = lines
        .iter()
        .filter_map(|l| match l.parse::<Response>() {
            Ok(Response::BestMove { best, .. }) => Some(best),
            _ => None,
        })
        .collect();
    assert_eq!(bestmoves.len(), 4 * ROUNDS, "{lines:#?}");
    let after_e4 =
        voyager::notation::fen::parse("rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq - 0 1")
            .unwrap();
    for best in bestmoves {
        assert!(voyager::uci::resolve(&after_e4, best).is_some(), "{best}");
    }
}

#[test]
fn quit_during_a_multithreaded_search_exits_promptly() {
    let mut engine = Engine::start();
    engine.send("setoption name Threads value 4");
    engine.send("go infinite");
    engine.wait_for("info depth");
    engine.send("quit");
    let (status, lines) = engine.exit_within(Duration::from_secs(2));
    assert!(status.success(), "{status}");
    assert_eq!(count(&lines, "bestmove "), 1, "{lines:#?}");
}

#[test]
fn quit_during_a_search_exits_promptly() {
    let mut engine = Engine::start();
    engine.send("go infinite");
    engine.wait_for("info depth");
    engine.send("quit");
    // stdin is still open: the process must not wait for the reader.
    let (status, lines) = engine.exit_within(Duration::from_secs(2));
    assert!(status.success(), "{status}");
    assert_eq!(count(&lines, "bestmove "), 1, "{lines:#?}");
}

#[test]
fn eof_without_quit_shuts_down_and_drains_the_bestmove() {
    let mut engine = Engine::start();
    engine.send("go infinite");
    engine.wait_for("info depth");
    engine.close_stdin();
    let (status, lines) = engine.exit_within(Duration::from_secs(2));
    assert!(status.success(), "{status}");
    assert_eq!(count(&lines, "bestmove "), 1, "{lines:#?}");
    assert!(lines.last().unwrap().starts_with("bestmove "), "{lines:#?}");
}

#[test]
fn malformed_input_is_never_fatal() {
    let mut engine = Engine::start();
    // Bytes that aren't UTF-8, a lone CR terminator, a bad FEN, an unknown command, and a
    // last line with no terminator at all.
    engine.send_bytes(
        b"\xff\xfe\x00junk\r\nisready\rposition fen not a fen at all\nfrobnicate\n\
          go sideways\ngo depth 1\nisready",
    );
    engine.close_stdin();
    let (status, lines) = engine.exit_within(PATIENCE);
    assert!(status.success(), "{status}");
    assert_eq!(count(&lines, "readyok"), 2, "{lines:#?}");
    assert_eq!(count(&lines, "bestmove "), 1, "{lines:#?}");
    assert_eq!(count(&lines, "info string bad arguments for `position`"), 1);
    assert_eq!(count(&lines, "info string bad arguments for `go`"), 1);
    // §2.5 rule 13: a line with no command keyword is ignored, not reported.
    assert_eq!(count(&lines, "info string unknown"), 0, "{lines:#?}");
}

#[test]
fn genfens_prints_the_requested_openings_and_exits() {
    // OpenBench's DATAGEN client runs exactly this: the request, then a `quit` argument.
    let output = Command::new(env!("CARGO_BIN_EXE_voyager"))
        .args(["genfens 4 seed 1 book None", "quit"])
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert!(output.status.success(), "{:?}", output.status);
    let text = String::from_utf8(output.stdout).unwrap();
    let fens: Vec<&str> = text
        .lines()
        .map(|line| line.strip_prefix("info string genfens ").unwrap())
        .collect();
    assert_eq!(fens.len(), 4, "{text}");
    for fen in fens {
        voyager::notation::fen::parse(fen).unwrap();
    }
}
