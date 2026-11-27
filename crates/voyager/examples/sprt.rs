//! D-41's SPRT loop: a thin driver over `fastchess` that fixes D-41's settings, so a test
//! cannot be run with the wrong ones.
//!
//! ```sh
//! cargo build --release -p voyager                       # the new engine
//! cargo run --release --example sprt -- BASE_ENGINE target/release/voyager
//! cargo run --release --example sprt -- --bounds nonreg BASE_ENGINE NEW_ENGINE
//! cargo run --release --example sprt -- --dry-run BASE_ENGINE NEW_ENGINE   # print the command
//! ```
//!
//! **What is fixed (D-41, CONSTANTS).**
//! - Time control 8 s + 0.08 s, one thread and 16 MiB hash for each engine.
//! - The harness supplies the 8-move balanced book `8moves_v3.pgn`, in random order and played
//!   in colour-reversed pairs. The engine never has a book (D-32).
//! - SPRT in logistic Elo with alpha = beta = 0.05:
//!   - `gain` bounds [0, 10], for a patch claiming strength (the default);
//!   - `nonreg` bounds [-10, 0], for a patch that only has to do no harm.
//! - Adjudication on:
//!   - a draw after move 40, once 8 consecutive moves score within 10 cp;
//!   - a resignation once 3 consecutive moves score 600 cp or more, as seen by both engines.
//! - The tightened bounds for the top 200 and the top 30 apply much later. `--bounds` grows
//!   with them.
//!
//! **What varies:** the two engine binaries, `--concurrency` (default: half the hardware
//! threads, about one game per physical core), `--seed` for the opening order (default:
//! from the clock, printed so a run can be repeated), and `--rounds`, the cap on game pairs
//! before the test is called inconclusive.
//!
//! **The book** comes from `$VOYAGER_SPRT_BOOK`, else `../books/8moves_v3.pgn` relative to the
//! working directory (the workspace's `books/` beside `voyager-rs/`). It is never committed:
//! harness data, not engine data. `docs/sprt.md` records its source and hash.
//!
//! **Output.** Each test runs in its own directory, `target/sprt/<seed>/`. fastchess writes its
//! `config.json` (resume state) there, and this driver writes the games as `games.pgn`.
//! fastchess's report streams through unchanged.
//!
//! The exit status is 0 when H1 was accepted (the patch passes), 1 when H0 was accepted, the
//! test ended inconclusive or fastchess failed, and 2 on a usage error. It lives in
//! `examples/` for the reason D-5 gives: a developer tool that links nothing the engine must
//! not.

use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};
use std::time::{SystemTime, UNIX_EPOCH};

const USAGE: &str = "usage: sprt [--bounds gain|nonreg] [--concurrency N] [--seed N] [--rounds N]
            [--book PATH] [--fastchess PATH] [--dry-run] BASE_ENGINE NEW_ENGINE";

/// D-41's short time control, in fastchess's `seconds+increment` form.
const TIME_CONTROL: &str = "8+0.08";
/// SPRT error rates: false positive (alpha) and false negative (beta).
const ALPHA: &str = "0.05";
const BETA: &str = "0.05";
/// Where the book is looked for when `$VOYAGER_SPRT_BOOK` is unset.
const DEFAULT_BOOK: &str = "../books/8moves_v3.pgn";
const BOOK_ENV: &str = "VOYAGER_SPRT_BOOK";
/// The cap on game pairs: 40,000 games.
const DEFAULT_ROUNDS: u32 = 20_000;

/// Which of D-41's SPRT hypotheses pairs is being tested.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Bounds {
    /// [0, 10]: the patch gains strength.
    Gain,
    /// [-10, 0]: the patch loses none.
    NonRegression,
}

impl Bounds {
    /// `(elo0, elo1)` in logistic Elo.
    fn elo(self) -> (&'static str, &'static str) {
        match self {
            Self::Gain => ("0", "10"),
            Self::NonRegression => ("-10", "0"),
        }
    }
}

/// What the command line asked for.
#[derive(Debug)]
struct Options {
    bounds: Bounds,
    concurrency: usize,
    seed: u64,
    rounds: u32,
    book: PathBuf,
    fastchess: String,
    dry_run: bool,
    base: PathBuf,
    new: PathBuf,
}

fn parse_args(
    args: impl Iterator<Item = String>,
    book_env: Option<String>,
    threads: usize,
    clock_seed: u64,
) -> Result<Options, String> {
    let mut bounds = Bounds::Gain;
    let mut concurrency = (threads / 2).max(1);
    let mut seed = clock_seed;
    let mut rounds = DEFAULT_ROUNDS;
    let mut book = PathBuf::from(book_env.unwrap_or_else(|| DEFAULT_BOOK.to_owned()));
    let mut fastchess = "fastchess".to_owned();
    let mut dry_run = false;
    let mut engines = Vec::new();

    let mut args = args.peekable();
    while let Some(arg) = args.next() {
        let mut value = |name: &str| args.next().ok_or(format!("{name} needs a value"));
        match arg.as_str() {
            "--bounds" => {
                bounds = match value("--bounds")?.as_str() {
                    "gain" => Bounds::Gain,
                    "nonreg" => Bounds::NonRegression,
                    other => return Err(format!("unknown bounds `{other}`: gain or nonreg")),
                };
            }
            "--concurrency" => concurrency = number(&value("--concurrency")?)?,
            "--seed" => seed = number(&value("--seed")?)?,
            "--rounds" => rounds = number(&value("--rounds")?)?,
            "--book" => book = PathBuf::from(value("--book")?),
            "--fastchess" => fastchess = value("--fastchess")?,
            "--dry-run" => dry_run = true,
            "--help" | "-h" => return Err(String::new()),
            flag if flag.starts_with("--") => return Err(format!("unknown option `{flag}`")),
            engine => engines.push(PathBuf::from(engine)),
        }
    }
    let [base, new] = <[PathBuf; 2]>::try_from(engines)
        .map_err(|_| "give exactly two engines: BASE_ENGINE NEW_ENGINE".to_owned())?;
    if concurrency == 0 || rounds == 0 {
        return Err("--concurrency and --rounds must be at least 1".to_owned());
    }
    Ok(Options {
        bounds,
        concurrency,
        seed,
        rounds,
        book,
        fastchess,
        dry_run,
        base,
        new,
    })
}

fn number<T: std::str::FromStr>(text: &str) -> Result<T, String> {
    text.parse()
        .map_err(|_| format!("`{text}` is not a number"))
}

/// fastchess's arguments for this test. The new engine goes first, so the reported Elo and
/// the LLR are the new engine's.
fn fastchess_args(options: &Options, new: &Path, base: &Path, book: &Path) -> Vec<String> {
    let (elo0, elo1) = options.bounds.elo();
    let words = [
        "-engine".to_owned(),
        format!("cmd={}", new.display()),
        "name=new".to_owned(),
        "-engine".to_owned(),
        format!("cmd={}", base.display()),
        "name=base".to_owned(),
        "-each".to_owned(),
        format!("tc={TIME_CONTROL}"),
        "proto=uci".to_owned(),
        "option.Threads=1".to_owned(),
        "option.Hash=16".to_owned(),
        "-openings".to_owned(),
        format!("file={}", book.display()),
        "format=pgn".to_owned(),
        "order=random".to_owned(),
        "-srand".to_owned(),
        options.seed.to_string(),
        "-rounds".to_owned(),
        options.rounds.to_string(),
        "-repeat".to_owned(),
        "-concurrency".to_owned(),
        options.concurrency.to_string(),
        "-sprt".to_owned(),
        format!("elo0={elo0}"),
        format!("elo1={elo1}"),
        format!("alpha={ALPHA}"),
        format!("beta={BETA}"),
        "model=logistic".to_owned(),
        "-draw".to_owned(),
        "movenumber=40".to_owned(),
        "movecount=8".to_owned(),
        "score=10".to_owned(),
        "-resign".to_owned(),
        "movecount=3".to_owned(),
        "score=600".to_owned(),
        "twosided=true".to_owned(),
        "-recover".to_owned(),
        "-pgnout".to_owned(),
        "file=games.pgn".to_owned(),
        "notation=uci".to_owned(),
    ];
    words.to_vec()
}

/// The SPRT outcome fastchess announces when a test stops early.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Hypothesis {
    /// The patch fails the test.
    H0,
    /// The patch passes.
    H1,
}

/// Reads fastchess's `SPRT ([0.00, 10.00]) completed - H1 was accepted` line.
fn parse_verdict(line: &str) -> Option<Hypothesis> {
    if !line.contains("SPRT (") || !line.contains("completed") {
        return None;
    }
    if line.ends_with("H1 was accepted") {
        Some(Hypothesis::H1)
    } else if line.ends_with("H0 was accepted") {
        Some(Hypothesis::H0)
    } else {
        None
    }
}

fn main() -> ExitCode {
    let threads = std::thread::available_parallelism().map_or(2, std::num::NonZero::get);
    let clock_seed = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(1, |since| u64::from(since.subsec_nanos()) ^ since.as_secs());
    let options = match parse_args(
        std::env::args().skip(1),
        std::env::var(BOOK_ENV).ok(),
        threads,
        clock_seed,
    ) {
        Ok(options) => options,
        Err(error) => {
            if !error.is_empty() {
                eprintln!("{error}\n");
            }
            eprintln!("{USAGE}");
            return ExitCode::from(2);
        }
    };
    match run(&options) {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(error) => {
            eprintln!("error: {error}");
            ExitCode::FAILURE
        }
    }
}

/// Runs the test. `Ok(true)` is H1 accepted.
fn run(options: &Options) -> Result<bool, String> {
    // fastchess runs in the output directory, so every path it gets must be absolute.
    let absolute = |path: &Path, what: &str| {
        path.canonicalize()
            .map_err(|error| format!("{what} `{}`: {error}", path.display()))
    };
    let new = absolute(&options.new, "new engine")?;
    let base = absolute(&options.base, "base engine")?;
    let book = absolute(&options.book, &format!("book (set ${BOOK_ENV} or --book)"))?;
    let out_dir = PathBuf::from("target/sprt").join(options.seed.to_string());
    let args = fastchess_args(options, &new, &base, &book);

    let (elo0, elo1) = options.bounds.elo();
    println!(
        "sprt: D-41, [{elo0}, {elo1}] logistic Elo, alpha {ALPHA}, beta {BETA}, tc {TIME_CONTROL}"
    );
    println!("  new   {}", new.display());
    println!("  base  {}", base.display());
    println!("  book  {}", book.display());
    println!(
        "  seed {}, concurrency {}, at most {} games",
        options.seed,
        options.concurrency,
        u64::from(options.rounds) * 2
    );
    println!("  output {}", out_dir.display());
    if options.dry_run {
        println!("{} {}", options.fastchess, args.join(" "));
        return Ok(true);
    }

    std::fs::create_dir_all(&out_dir)
        .map_err(|error| format!("cannot create `{}`: {error}", out_dir.display()))?;
    let mut child = Command::new(&options.fastchess)
        .args(&args)
        .current_dir(&out_dir)
        .stdout(Stdio::piped())
        .spawn()
        .map_err(|error| format!("cannot run `{}`: {error}", options.fastchess))?;
    let stdout = child.stdout.take().ok_or("fastchess has no stdout")?;
    let mut verdict = None;
    for line in BufReader::new(stdout).lines() {
        let line = line.map_err(|error| format!("reading fastchess output: {error}"))?;
        println!("{line}");
        verdict = verdict.or_else(|| parse_verdict(line.trim_end()));
    }
    let status = child
        .wait()
        .map_err(|error| format!("waiting for fastchess: {error}"))?;
    if !status.success() {
        return Err(format!("fastchess failed: {status}"));
    }
    Ok(match verdict {
        Some(Hypothesis::H1) => {
            println!("sprt: PASS (H1 accepted)");
            true
        }
        Some(Hypothesis::H0) => {
            println!("sprt: FAIL (H0 accepted)");
            false
        }
        None => {
            println!("sprt: INCONCLUSIVE (the --rounds cap ended the test before the SPRT did)");
            false
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(line: &[&str]) -> Result<Options, String> {
        parse_args(line.iter().map(|&s| s.to_owned()), None, 12, 99)
    }

    #[test]
    fn defaults_follow_d41() {
        let options = parse(&["base", "new"]).expect("valid");
        assert_eq!(options.bounds, Bounds::Gain);
        assert_eq!(options.concurrency, 6);
        assert_eq!(options.seed, 99);
        assert_eq!(options.rounds, DEFAULT_ROUNDS);
        assert_eq!(options.book, PathBuf::from(DEFAULT_BOOK));
        assert_eq!(
            (options.base, options.new),
            (PathBuf::from("base"), PathBuf::from("new"))
        );
    }

    #[test]
    fn arguments_are_validated() {
        let options = parse(&[
            "--bounds", "nonreg", "--seed", "7", "--rounds", "3", "a", "b",
        ])
        .expect("valid");
        assert_eq!(options.bounds, Bounds::NonRegression);
        assert_eq!((options.seed, options.rounds), (7, 3));
        for bad in [
            &["only-one"][..],
            &["a", "b", "c"],
            &["--bounds", "huge", "a", "b"],
            &["--concurrency", "0", "a", "b"],
            &["--rounds", "x", "a", "b"],
            &["--frobnicate", "a", "b"],
        ] {
            assert!(parse(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn the_environment_names_the_book() {
        let options = parse_args(
            ["a", "b"].iter().map(|&s| s.to_owned()),
            Some("/books/x.pgn".to_owned()),
            1,
            0,
        )
        .expect("valid");
        assert_eq!(options.book, PathBuf::from("/books/x.pgn"));
        assert_eq!(options.concurrency, 1);
    }

    #[test]
    fn the_command_carries_d41s_settings() {
        for (bounds, flag, elo0, elo1) in [
            ("gain", "gain", "elo0=0", "elo1=10"),
            ("nonreg", "nonreg", "elo0=-10", "elo1=0"),
        ] {
            let options = parse(&["--bounds", flag, "b", "n"]).expect("valid");
            let args = fastchess_args(
                &options,
                Path::new("/n"),
                Path::new("/b"),
                Path::new("/book.pgn"),
            );
            let line = args.join(" ");
            for expected in [
                "-engine cmd=/n name=new -engine cmd=/b name=base",
                "tc=8+0.08",
                "option.Threads=1 option.Hash=16",
                "-openings file=/book.pgn format=pgn order=random",
                "-srand 99",
                "-repeat",
                elo0,
                elo1,
                "alpha=0.05 beta=0.05 model=logistic",
                "-draw movenumber=40 movecount=8 score=10",
                "-resign movecount=3 score=600 twosided=true",
                "-pgnout file=games.pgn",
            ] {
                assert!(
                    line.contains(expected),
                    "{bounds}: {expected:?} missing in {line}"
                );
            }
        }
    }

    #[test]
    fn the_verdict_line_is_read() {
        let cases = [
            (
                "SPRT ([0.00, 10.00]) completed - H1 was accepted",
                Some(Hypothesis::H1),
            ),
            (
                "SPRT ([-10.00, 0.00]) completed - H0 was accepted",
                Some(Hypothesis::H0),
            ),
            ("LLR: -0.11 (-3.8%) (-2.94, 2.94) [0.00, 10.00]", None),
            ("Finished match", None),
            ("", None),
        ];
        for (line, expected) in cases {
            assert_eq!(parse_verdict(line), expected, "{line:?}");
        }
    }
}
