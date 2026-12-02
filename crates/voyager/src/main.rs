//! The Voyager chess engine binary.
//!
//! This binary target is the only place in the workspace that owns I/O (INVARIANT 3).
//! Everything it drives lives in the `voyager` library:
//! - the codec in `uci`
//! - game state, options and the search lifecycle in `control`
//!
//! **Modes.** `voyager bench` runs D-39's functional signature (`voyager::bench`), prints
//! one line per position and then the totals, and exits. `voyager bench <MiB>` runs it in a
//! table of that size instead, for speed measurements; its count is not the signature. `voyager "genfens N seed S book None"`
//! is `OpenBench`'s data-generation hook (`voyager::genfens`): it prints `N` lines of
//! `info string genfens <FEN>` and exits, ignoring the `quit` argument `OpenBench` adds. Any
//! other invocation speaks UCI on stdin and stdout.
//!
//! **Threads.** Three threads, joined by two channels of typed values:
//! - The **reader** (`uci-reader`) is D-37's dedicated stdin reader. It parses each line into a
//!   [`Command`] and sends it to the control loop. At EOF it drops its sender, which closes the
//!   channel. It holds no output sender, so a reader still blocked on stdin never keeps the
//!   writer alive.
//! - The **control loop** ([`Engine::run`], on the main thread) handles each command. Searches
//!   run on their own worker thread, so no command ever waits behind one.
//! - The **writer** (`uci-writer`) is stdout's only owner. It renders each [`Response`] as one
//!   whole line and flushes it at once.
//!
//! **Shutdown.** `quit`, or EOF, ends the control loop. Ending it stops and joins any search,
//! whose `bestmove` is already queued, and drops the last output sender. The writer drains the
//! queue, sees it close and exits. The main thread joins the writer and returns. The reader,
//! perhaps still blocked in `read`, ends with the process.

use std::io::{BufRead, ErrorKind, Write};
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;

use anyhow::{Result, anyhow};
use voyager::control::{Engine, Identity, Input};
use voyager::uci::{Command, Response, UciParseError};

const NAME: &str = concat!("Voyager ", env!("CARGO_PKG_VERSION"));
const AUTHOR: &str = "Garrett Folks";

fn main() -> Result<()> {
    // Parsed once, before the first command, so a bad net fails at startup rather than at
    // the first `go`.
    let net = Arc::new(voyager::eval::net::load()?);
    let mode = std::env::args().nth(1);
    if mode.as_deref() == Some("bench") {
        let hash_mb = match std::env::args().nth(2) {
            None => voyager::bench::HASH_MB,
            Some(text) => text
                .parse()
                .ok()
                .filter(|&mb| mb > 0)
                .ok_or_else(|| anyhow!("bench: `{text}` is not a table size in MiB"))?,
        };
        return bench(&net, hash_mb);
    }
    if let Some(request) = mode.as_deref().filter(|m| m.starts_with("genfens ")) {
        return genfens(&net, request);
    }

    let (commands, incoming) = mpsc::channel::<Input>();
    let (out, outgoing) = mpsc::channel::<Response>();

    let writer = thread::Builder::new()
        .name("uci-writer".to_owned())
        .spawn(move || write_responses(outgoing, std::io::stdout().lock()))?;
    // Detached: it may be blocked in `read` when the engine quits, and is never joined.
    thread::Builder::new()
        .name("uci-reader".to_owned())
        .spawn(move || read_commands(std::io::stdin().lock(), &commands))?;

    let identity = Identity {
        name: NAME.to_owned(),
        author: AUTHOR.to_owned(),
    };
    Engine::new(identity, net, out).run(incoming);

    // Every sender is gone now, so the writer drains what is queued and returns.
    writer
        .join()
        .map_err(|_| anyhow!("the writer thread panicked"))?;
    Ok(())
}

/// `voyager bench [MiB]`: the per-position counts, then the totals in the form `OpenBench`
/// reads. `examples/timing.rs` needs the single `Nodes searched` line.
fn bench(net: &voyager::eval::Network, hash_mb: usize) -> Result<()> {
    let total = voyager::bench::POSITIONS.len();
    // `run` calls back on its worker thread, which a lock can't be sent to; `Stdout` can.
    let mut out = std::io::stdout();
    let summary = voyager::bench::run(net, voyager::bench::DEPTH, hash_mb, |index, nodes| {
        // A closed stdout is not worth failing the count over: the totals still print.
        let _ = writeln!(out, "position {}/{total}: {nodes} nodes", index + 1);
    })?;
    let mut out = out.lock();
    let millis = summary.elapsed.as_millis().max(1);
    let nps = u128::from(summary.nodes) * 1000 / millis;
    writeln!(out, "Total time (ms): {millis}")?;
    writeln!(out, "Nodes searched: {}", summary.nodes)?;
    writeln!(out, "Nodes/second: {nps}")?;
    out.flush()?;
    // A `stats` build's counters (D-39, INVARIANT 40) go to stderr: stdout stays the signature's.
    #[cfg(feature = "stats")]
    write!(std::io::stderr().lock(), "{}", summary.stats)?;
    Ok(())
}

/// `voyager "genfens N seed S book None"`: one `info string genfens <FEN>` line per opening.
/// `Rust`'s stdout flushes at each newline, so `OpenBench`'s client sees every line as it comes.
fn genfens(net: &voyager::eval::Network, text: &str) -> Result<()> {
    let request = voyager::genfens::parse_request(text)?;
    let options = voyager::genfens::Options::default();
    let mut out = std::io::stdout();
    let mut failed = None;
    voyager::genfens::generate(net, &request, &options, |fen| {
        if failed.is_none() {
            failed = writeln!(out, "info string genfens {fen}").err();
        }
    })?;
    failed.map_or(Ok(()), |e| Err(e.into()))
}

/// The reader: splits `input` into lines, parses each, and sends the result on.
///
/// Lines end at `LF`, `CR LF` or a lone `CR` (`docs/uci.md` §2.1 rule 2), and a last line
/// with no terminator still counts (rule 3). Bytes that aren't UTF-8 are replaced rather than
/// treated as fatal, so a garbled line becomes an unknown command. Blank lines are dropped
/// (rule 4). Returns at EOF, on a read error, or when the control loop has gone, and in every
/// case drops `commands`, which closes the channel.
fn read_commands(mut input: impl BufRead, commands: &Sender<Input>) {
    let mut line = Vec::new();
    // Sends one finished line. False once the control loop has stopped listening.
    let dispatch = |line: &[u8]| match String::from_utf8_lossy(line).parse::<Command>() {
        Err(UciParseError::Empty) => true,
        parsed => commands.send(parsed).is_ok(),
    };
    loop {
        let chunk = match input.fill_buf() {
            Ok([]) => break,
            Ok(chunk) => chunk,
            Err(e) if e.kind() == ErrorKind::Interrupted => continue,
            Err(_) => break,
        };
        let used = chunk.len();
        for &byte in chunk {
            if byte == b'\n' || byte == b'\r' {
                if !dispatch(&line) {
                    return;
                }
                line.clear();
            } else {
                line.push(byte);
            }
        }
        input.consume(used);
    }
    dispatch(&line);
}

/// The writer: renders each response as one line and flushes it immediately, until every
/// sender has gone and the queue is empty.
///
/// A write error means the GUI closed the pipe. There is nobody left to tell, so the writer
/// stops. Dropping the receiver makes later sends fail, and the senders ignore that.
fn write_responses(outgoing: Receiver<Response>, mut out: impl Write) {
    for response in outgoing {
        if writeln!(out, "{response}")
            .and_then(|()| out.flush())
            .is_err()
        {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use voyager::movegen::Move;
    use voyager::uci::{Info, Score};

    #[test]
    fn the_reader_accepts_every_terminator_and_survives_garbage() {
        let bytes: &[u8] = b"isready\r\nuci\rquit\n\n  \r\n\xff\xfe bad\ngo depth\nstop";
        let (tx, rx) = mpsc::channel();
        read_commands(bytes, &tx);
        drop(tx);
        let got: Vec<Input> = rx.iter().collect();
        assert_eq!(got.len(), 6, "{got:?}");
        assert_eq!(got[0], Ok(Command::IsReady));
        assert_eq!(got[1], Ok(Command::Uci));
        assert_eq!(got[2], Ok(Command::Quit));
        assert!(matches!(got[3], Err(UciParseError::Unknown(_))));
        assert!(matches!(got[4], Err(UciParseError::BadArguments { .. })));
        // The unterminated last line still counts (§2.1 rule 3).
        assert_eq!(got[5], Ok(Command::Stop));
    }

    #[test]
    fn the_reader_stops_when_the_control_loop_has_gone() {
        let (tx, rx) = mpsc::channel();
        drop(rx);
        // Returns rather than spinning or panicking.
        read_commands(&b"isready\nisready\n"[..], &tx);
    }

    #[test]
    fn concurrent_senders_never_interleave_lines() {
        const SENDERS: u32 = 8;
        const EACH: u32 = 1000;
        let (tx, rx) = mpsc::channel();
        let mut threads = Vec::new();
        for sender in 0..SENDERS {
            let tx = tx.clone();
            threads.push(thread::spawn(move || {
                for i in 0..EACH {
                    // A long `info` line next to a short `bestmove`, the case that tears when
                    // two threads share a stream.
                    let info = Info {
                        depth: Some(sender),
                        score: Some(Score::Cp(i32::try_from(i).unwrap())),
                        nodes: Some(u64::from(i)),
                        pv: vec!["e2e4".parse().unwrap(); 64],
                        ..Info::default()
                    };
                    tx.send(Response::Info(info)).unwrap();
                    tx.send(Response::BestMove {
                        best: Move::NONE,
                        ponder: None,
                    })
                    .unwrap();
                }
            }));
        }
        drop(tx);
        let mut written = Vec::new();
        write_responses(rx, &mut written);
        for t in threads {
            t.join().unwrap();
        }

        let text = String::from_utf8(written).unwrap();
        let mut next = vec![0u64; SENDERS as usize];
        let mut bestmoves = 0;
        for line in text.lines() {
            match line.parse::<Response>() {
                Ok(Response::Info(info)) => {
                    // Each sender's lines arrive in the order it sent them.
                    let sender = info.depth.unwrap() as usize;
                    assert_eq!(info.nodes, Some(next[sender]), "{line}");
                    assert_eq!(info.pv.len(), 64, "{line}");
                    next[sender] += 1;
                }
                Ok(Response::BestMove { .. }) => bestmoves += 1,
                other => panic!("torn or unexpected line {line:?}: {other:?}"),
            }
        }
        assert!(next.iter().all(|&n| n == u64::from(EACH)));
        assert_eq!(bestmoves, SENDERS * EACH);
        assert!(text.ends_with('\n'));
    }
}
