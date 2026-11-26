//! The Voyager chess engine binary.
//!
//! This binary target is the only place in the workspace that owns I/O: stdin, stdout, and
//! the read loop. Everything it drives lives in the `voyager` library:
//! - the codec in `uci`
//! - game state, options and the search lifecycle in `control` (INVARIANT 3)
//!
//! This thread is D-37's dedicated reader. Searches run on their own thread, and both threads
//! write through one sink that emits each line whole and flushes it.

use std::io::{BufRead, Write};
use std::sync::Arc;

use anyhow::Result;
use voyager::control::{Engine, Flow, Identity, Sink};
use voyager::uci::{Command, Response};

const NAME: &str = concat!("Voyager ", env!("CARGO_PKG_VERSION"));
const AUTHOR: &str = "Garrett Folks";

fn main() -> Result<()> {
    // Parsed once, before the first command, so a bad net fails at startup rather than at
    // the first `go`.
    let net = Arc::new(voyager::eval::net::load()?);

    // Locking per line keeps the reader's and the search thread's lines from interleaving.
    // A write error (the GUI closed the pipe) has nowhere to be reported, so it is dropped.
    let out: Sink = Arc::new(|response: &Response| {
        let mut stdout = std::io::stdout().lock();
        let _ = writeln!(stdout, "{response}").and_then(|()| stdout.flush());
    });

    let identity = Identity {
        name: NAME.to_owned(),
        author: AUTHOR.to_owned(),
    };
    let mut engine = Engine::new(identity, net, Arc::clone(&out));

    for line in std::io::stdin().lock().lines() {
        match line?.parse::<Command>() {
            Ok(command) => {
                if engine.handle(command) == Flow::Quit {
                    break;
                }
            }
            // An empty line carries no meaning (`docs/uci.md` §2.1 rule 4).
            Err(voyager::uci::UciParseError::Empty) => {}
            // The protocol requires unknown input be ignored, not fatal.
            Err(error) => out(&Response::InfoString(error.to_string())),
        }
    }
    // Dropping the engine stops and joins any search still running, for example when stdin
    // closes without a `quit`.
    Ok(())
}
