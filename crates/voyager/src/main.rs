//! The Voyager chess engine binary.
//!
//! This binary target is the only place in the workspace that owns I/O: stdin,
//! stdout, and the UCI event loop. Everything it drives lives in the `voyager`
//! library — the codec in `uci`, board state in `board`, position setup in
//! `notation::fen` (INVARIANT 3).

use std::io::{BufRead, Write};

use anyhow::Result;
use voyager::uci::{Command, Response};

const NAME: &str = concat!("Voyager ", env!("CARGO_PKG_VERSION"));
const AUTHOR: &str = "Garrett Folks";

fn main() -> Result<()> {
    // Parsed once, before the first command, so a bad net fails at startup rather than at the
    // first `go`. Shared read-only from here; the search takes `&Network` once it exists.
    let _network = voyager::eval::net::load()?;

    let stdin = std::io::stdin();
    let mut stdout = std::io::stdout().lock();

    for line in stdin.lock().lines() {
        let line = line?;
        match line.parse::<Command>() {
            Ok(Command::Uci) => {
                writeln!(stdout, "{}", Response::IdName(NAME.to_owned()))?;
                writeln!(stdout, "{}", Response::IdAuthor(AUTHOR.to_owned()))?;
                writeln!(stdout, "{}", Response::UciOk)?;
            }
            Ok(Command::IsReady) => writeln!(stdout, "{}", Response::ReadyOk)?,
            Ok(Command::Quit) => break,
            // Accepted but not yet acted on; the engine has no search yet.
            Ok(Command::UciNewGame | Command::Debug(_) | Command::Stop) => {}
            // The protocol requires unknown input be ignored, not fatal.
            Err(error) => writeln!(stdout, "info string {error}")?,
        }
        stdout.flush()?;
    }

    Ok(())
}
