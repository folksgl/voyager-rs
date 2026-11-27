//! Perft from the command line: D-40's thin CLI over `voyager::movegen::divide_with`.
//!
//! ```sh
//! cargo run --release --example perft -- --depth 5                      # startpos, bulk, magic
//! cargo run --release --example perft -- --fen "<fen>" --depth 4 --divide
//! cargo run --release --example perft -- --suite --max-depth 5          # every count must match
//! cargo run --release --example perft -- --suite --max-depth 5 --stats  # breakdowns too
//! cargo run --profile perft --example perft -- --suite --mode checked --backend raywalk
//! ```
//!
//! The last line is D-40's **authoritative** run: the `perft` profile is optimized with debug
//! assertions on, so every incremental field is recomputed at every make and unmake; the
//! ray-walk backend keeps every magic table out of it; and `checked` compares the lazy legality
//! filter against making every pseudo-legal move, and the evasion generator against full
//! generation at every in-check node.
//!
//! The program has no logic of its own beyond reading arguments and printing: the counting is
//! the library's, and the expected counts are `voyager::movegen::STANDARD_SUITE`, whose
//! provenance is documented there. It lives in `examples/` for the reason D-40 gives — D-5
//! warrants a package only for dependencies the engine must not link, and `examples/` sits
//! outside the tree INVARIANT 3 greps for `std::io`.
//!
//! The exit status is 0 when every count matched, 1 on any mismatch, and 2 on a usage error.

use std::process::ExitCode;
use std::time::{Duration, Instant};

use voyager::movegen::{
    Magic, PerftMismatch, PerftMode, RayWalk, STANDARD_SUITE, SlidingAttacks, divide_with,
    perft_stats,
};
use voyager::notation::fen;

const USAGE: &str = "usage: perft [--startpos | --fen FEN] [--depth N] [--divide] [--stats]
             [--mode bulk|full|checked] [--backend magic|raywalk]
       perft --suite [--max-depth N] [--stats] [--mode …] [--backend …]";

/// Which sliding-attack backend to count with.
#[derive(Clone, Copy)]
enum Backend {
    Magic,
    RayWalk,
}

/// What the command line asked for.
struct Options {
    fen: Option<String>,
    depth: u8,
    divide: bool,
    stats: bool,
    mode: PerftMode,
    backend: Backend,
    suite: bool,
    max_depth: u8,
}

fn parse_args(args: impl Iterator<Item = String>) -> Result<Options, String> {
    let mut options = Options {
        fen: None,
        depth: 5,
        divide: false,
        stats: false,
        mode: PerftMode::Bulk,
        backend: Backend::Magic,
        suite: false,
        max_depth: 5,
    };
    let mut args = args.peekable();
    while let Some(arg) = args.next() {
        let mut value = |name: &str| args.next().ok_or(format!("{name} needs a value"));
        match arg.as_str() {
            "--startpos" => options.fen = None,
            "--fen" => options.fen = Some(value("--fen")?),
            "--depth" => options.depth = number(&value("--depth")?)?,
            "--max-depth" => options.max_depth = number(&value("--max-depth")?)?,
            "--divide" => options.divide = true,
            "--stats" => options.stats = true,
            "--suite" => options.suite = true,
            "--mode" => {
                options.mode = match value("--mode")?.as_str() {
                    "bulk" => PerftMode::Bulk,
                    "full" => PerftMode::Full,
                    "checked" => PerftMode::Checked,
                    other => return Err(format!("unknown mode `{other}`")),
                }
            }
            "--backend" => {
                options.backend = match value("--backend")?.as_str() {
                    "magic" => Backend::Magic,
                    "raywalk" => Backend::RayWalk,
                    other => return Err(format!("unknown backend `{other}`")),
                }
            }
            other => return Err(format!("unknown argument `{other}`")),
        }
    }
    Ok(options)
}

fn number(text: &str) -> Result<u8, String> {
    text.parse().map_err(|_| format!("`{text}` is not a depth"))
}

fn main() -> ExitCode {
    let options = match parse_args(std::env::args().skip(1)) {
        Ok(options) => options,
        Err(error) => {
            eprintln!("{error}\n\n{USAGE}");
            return ExitCode::from(2);
        }
    };
    let passed = match (options.suite, options.backend) {
        (true, Backend::Magic) => suite::<Magic>(&options),
        (true, Backend::RayWalk) => suite::<RayWalk>(&options),
        (false, Backend::Magic) => single::<Magic>(&options),
        (false, Backend::RayWalk) => single::<RayWalk>(&options),
    };
    if passed {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

/// One position, with divide if asked.
fn single<S: SlidingAttacks>(options: &Options) -> bool {
    let record = options.fen.as_deref().unwrap_or(fen::STARTING_POSITION);
    let mut position = match fen::parse(record) {
        Ok(position) => position,
        Err(error) => {
            eprintln!("not a legal FEN record: {error}");
            return false;
        }
    };
    let start = Instant::now();
    if options.stats {
        let stats = perft_stats::<S>(&mut position, options.depth);
        println!("{stats}");
        println!("{}", speed(stats.nodes, start.elapsed()));
        return true;
    }
    let result = divide_with::<S>(&mut position, options.depth, options.mode, |m, nodes| {
        if options.divide {
            println!("{m}: {nodes}");
        }
    });
    match result {
        Ok(total) => {
            println!("Nodes searched: {total}");
            println!("{}", speed(total, start.elapsed()));
            true
        }
        Err(mismatch) => {
            report(record, &mismatch);
            false
        }
    }
}

/// Every position of the standard suite, at every depth up to `--max-depth` that it has an
/// expected count for.
fn suite<S: SlidingAttacks>(options: &Options) -> bool {
    let mut failures = 0;
    let mut nodes = 0;
    let started = Instant::now();
    for case in STANDARD_SUITE {
        let mut position = match fen::parse(case.fen) {
            Ok(position) => position,
            Err(error) => {
                eprintln!("{}: not a legal FEN record: {error}", case.name);
                failures += 1;
                continue;
            }
        };
        let deepest = u8::try_from(case.nodes.len())
            .unwrap_or(u8::MAX)
            .min(options.max_depth);
        for depth in 1..=deepest {
            let expected = case.nodes[usize::from(depth - 1)];
            let start = Instant::now();
            let (total, problems) = if options.stats {
                let stats = perft_stats::<S>(&mut position, depth);
                let mut problems = Vec::new();
                if stats.nodes != expected {
                    problems.push("nodes");
                }
                if let Some(oracle) = case.stats.get(usize::from(depth - 1)) {
                    problems.extend(oracle.mismatches(&stats));
                }
                println!("{:<22} d{depth}  {stats}", case.name);
                (stats.nodes, problems)
            } else {
                match divide_with::<S>(&mut position, depth, options.mode, |_, _| {}) {
                    Ok(total) => {
                        let problems = if total == expected {
                            vec![]
                        } else {
                            vec!["nodes"]
                        };
                        (total, problems)
                    }
                    Err(mismatch) => {
                        report(case.fen, &mismatch);
                        failures += 1;
                        break;
                    }
                }
            };
            nodes += total;
            let verdict = if problems.is_empty() {
                "ok".to_owned()
            } else {
                failures += 1;
                format!("MISMATCH in {}", problems.join(", "))
            };
            println!(
                "{:<22} d{depth}  {total:>14}  expected {expected:>14}  {verdict}  ({})",
                case.name,
                speed(total, start.elapsed())
            );
        }
    }
    println!(
        "{} mismatch(es); {}",
        failures,
        speed(nodes, started.elapsed())
    );
    failures == 0
}

/// A disagreement found by a checked run, with the command that reproduces it.
fn report(root: &str, mismatch: &PerftMismatch) {
    let (kind, path) = match mismatch {
        PerftMismatch::Legality { path, .. } => ("LEGALITY", path),
        PerftMismatch::Evasions { path, .. } => ("EVASION", path),
    };
    eprintln!("{kind} MISMATCH: {mismatch}");
    let path: Vec<String> = path.iter().map(ToString::to_string).collect();
    eprintln!(
        "reproduce with: position fen {root} moves {}",
        path.join(" ")
    );
}

/// Nodes, time and nodes per second, for a log line.
#[allow(
    clippy::cast_precision_loss,
    reason = "a rate for humans to read; f64's 53 bits are plenty"
)]
fn speed(nodes: u64, elapsed: Duration) -> String {
    let seconds = elapsed.as_secs_f64();
    let mnps = if seconds > 0.0 {
        nodes as f64 / seconds / 1e6
    } else {
        0.0
    };
    format!("{seconds:.3} s, {mnps:.1} Mnps")
}
