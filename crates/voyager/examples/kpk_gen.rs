//! Writes D-33's KPK bitbase, `crates/voyager/src/search/kpk.bin`, from
//! `voyager::search::kpk::generate`.
//!
//! ```sh
//! cargo run --release --example kpk_gen              # regenerate kpk.bin
//! cargo run --release --example kpk_gen -- --probe   # read FENs on stdin, print win/draw/-
//! ```
//!
//! The table is committed so the engine embeds it with `include_bytes!` and never builds it at
//! startup. The generator is committed beside it so the file can be regenerated and diffed
//! rather than trusted (D-33, D-7's pattern), and a unit test in `search::kpk` does exactly
//! that. Rerun this after any change to the generator; never edit the file by hand.
//!
//! `--probe` prints one word per FEN line: `win` when the pawn's side wins, `draw`, or `-` for
//! a position that isn't king and pawn against king. It exists to compare the table with an
//! outside engine.

use std::io::{BufRead, Write};
use std::path::Path;

use voyager::notation::fen;
use voyager::search::kpk;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    if std::env::args().nth(1).as_deref() == Some("--probe") {
        let stdout = std::io::stdout();
        let mut out = stdout.lock();
        for line in std::io::stdin().lock().lines() {
            let line = line?;
            let line = line.trim();
            if line.is_empty() {
                continue;
            }
            let answer = match fen::parse(line) {
                Ok(position) => match kpk::probe(&position) {
                    Some(true) => "win",
                    Some(false) => "draw",
                    None => "-",
                },
                Err(error) => return Err(format!("{line}: {error}").into()),
            };
            writeln!(out, "{answer}")?;
        }
        return Ok(());
    }
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/search/kpk.bin");
    let table = kpk::generate();
    let wins: u32 = table.iter().map(|byte| byte.count_ones()).sum();
    std::fs::write(&path, &table)?;
    println!(
        "wrote {} ({} bytes): {wins} winning positions of {}",
        path.display(),
        table.len(),
        kpk::POSITIONS
    );
    Ok(())
}
