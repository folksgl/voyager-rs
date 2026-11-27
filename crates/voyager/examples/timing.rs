//! D-44's timing protocol: median wall-clock over repeated runs of a command that prints a node
//! count, with the node count checked before any timing claim.
//!
//! ```sh
//! cargo build --release --example perft                 # the stand-in until S4.10's `bench`
//! cargo run --release --example timing -- "target/release/examples/perft --depth 6"
//! cargo run --release --example timing -- --runs 7 "BASE COMMAND" "NEW COMMAND"
//! ```
//!
//! **The rule it implements (D-44, INVARIANT 37).** `bench`'s node count is the engine's
//! functional signature, and the median wall-clock time of the same `bench` is the speed metric.
//! A speedup must leave the node count byte-identical and lower the median. If the count moves,
//! the change is functional and needs an SPRT (D-41), whatever the clock says.
//!
//! **What it does.**
//! - It refuses to start while the 1-minute load average is above `--max-load`. A co-resident
//!   process moves even within-run ratios (`docs/benchmarks.md`, S1.6).
//! - It runs each command `--warmup` times untimed, then `--runs` times timed. With two
//!   commands, the timed runs are interleaved in pairs whose order alternates (ABBA), so a
//!   steady drift lands on both sides equally.
//! - It times each run from outside, as process wall-clock, and reads the single
//!   `Nodes searched: <N>` line the command prints. The perft example prints it, and S4.10's
//!   `bench` must too.
//! - Every run of a command must report the same count; anything else is non-determinism
//!   (INVARIANT 33). With two commands the counts must also match each other, or the verdict
//!   is a functional change.
//! - The verdict is D-44's rule, literally: **faster** when the new median is lower.
//!
//! Commands are split on whitespace and run directly, with no shell. Pin a CPU by making
//! `taskset -c N` part of the command.
//!
//! The exit status is 0 when the measurement completed, 1 when a check failed (busy machine, a
//! failed run, a missing or inconsistent node count, a functional change), and 2 on a usage
//! error. It lives in `examples/` for the reason D-5 gives: a developer tool that links nothing
//! the engine must not.

use std::process::{Command, ExitCode};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const USAGE: &str = "usage: timing [--runs N] [--warmup K] [--max-load L] COMMAND [NEW_COMMAND]

  COMMAND      one string, split on whitespace; must print `Nodes searched: <N>`
  NEW_COMMAND  measured against COMMAND (A/B, interleaved ABBA)
  --runs N     timed runs per command (default 5, at least 3)
  --warmup K   untimed runs per command first (default 1)
  --max-load L refuse to start above this 1-minute load average (default 0.5)";

/// What the command line asked for.
struct Options {
    runs: usize,
    warmup: usize,
    max_load: f64,
    /// One command, or a base and a new one.
    commands: Vec<Vec<String>>,
}

fn parse_args(args: impl Iterator<Item = String>) -> Result<Options, String> {
    let mut options = Options {
        runs: 5,
        warmup: 1,
        max_load: 0.5,
        commands: Vec::new(),
    };
    let mut args = args.peekable();
    while let Some(arg) = args.next() {
        let mut value = |name: &str| args.next().ok_or(format!("{name} needs a value"));
        match arg.as_str() {
            "--runs" => options.runs = number(&value("--runs")?)?,
            "--warmup" => options.warmup = number(&value("--warmup")?)?,
            "--max-load" => {
                let text = value("--max-load")?;
                options.max_load = text
                    .parse()
                    .map_err(|_| format!("`{text}` is not a load average"))?;
            }
            "--help" | "-h" => return Err(String::new()),
            flag if flag.starts_with("--") => return Err(format!("unknown option `{flag}`")),
            command => {
                let words: Vec<String> = command.split_whitespace().map(str::to_owned).collect();
                if words.is_empty() {
                    return Err("a command is empty".to_owned());
                }
                options.commands.push(words);
            }
        }
    }
    if options.commands.is_empty() || options.commands.len() > 2 {
        return Err("give one command, or two to compare".to_owned());
    }
    if options.runs < 3 {
        return Err("--runs must be at least 3: one run is never evidence".to_owned());
    }
    Ok(options)
}

fn number(text: &str) -> Result<usize, String> {
    text.parse().map_err(|_| format!("`{text}` is not a count"))
}

fn main() -> ExitCode {
    let options = match parse_args(std::env::args().skip(1)) {
        Ok(options) => options,
        Err(error) => {
            if !error.is_empty() {
                eprintln!("{error}\n");
            }
            eprintln!("{USAGE}");
            return ExitCode::from(2);
        }
    };
    match measure(&options) {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(error) => {
            eprintln!("error: {error}");
            ExitCode::FAILURE
        }
    }
}

/// Runs the session. `Ok(false)` is a completed measurement whose verdict fails a check.
fn measure(options: &Options) -> Result<bool, String> {
    let start_load = load_average();
    print_header(options, start_load);
    if let Some(load) = start_load
        && load > options.max_load
    {
        return Err(format!(
            "the 1-minute load average is {load:.2}, above --max-load {:.2}; wait for an idle \
             machine",
            options.max_load
        ));
    }

    // Warm-up, which also checks before any timing that each command works and prints a count.
    let mut warm_nodes = Vec::new();
    for command in &options.commands {
        for _ in 0..options.warmup {
            warm_nodes.push((spell(command), run_once(command)?.1));
        }
    }
    if let (Some(first), Some(last)) = (warm_nodes.first(), warm_nodes.last())
        && first.1 != last.1
        && options.commands.len() == 2
    {
        println!();
        println!(
            "{}",
            Verdict::Functional {
                base: first.1,
                new: last.1
            }
        );
        return Ok(false);
    }

    let mut samples: Vec<Vec<Sample>> = vec![Vec::new(); options.commands.len()];
    let order = if options.commands.len() == 2 {
        abba_order(options.runs)
    } else {
        vec![vec![0]; options.runs]
    };
    for pair in order {
        for side in pair {
            samples[side].push(run_once(&options.commands[side])?);
        }
    }

    println!();
    let mut summaries = Vec::new();
    for (side, runs) in samples.iter().enumerate() {
        let label = if side == 0 { "base" } else { "new " };
        let summary = summarize(runs).map_err(|error| format!("{label}: {error}"))?;
        println!("{label}  {summary}");
        summaries.push(summary);
    }
    let passed = if let [base, new] = summaries.as_slice() {
        let won = samples[0]
            .iter()
            .zip(&samples[1])
            .filter(|(b, n)| n.0 < b.0)
            .count();
        println!("new faster in {won} of {} pairs", options.runs);
        let verdict = verdict(base, new);
        println!("{verdict}");
        !matches!(verdict, Verdict::Functional { .. })
    } else {
        true
    };
    println!("load (1 min) at end: {}", show_load(load_average()));
    Ok(passed)
}

fn print_header(options: &Options, load: Option<f64>) {
    println!("timing: D-44 protocol, {} (UTC)", today());
    for (side, command) in options.commands.iter().enumerate() {
        let label = if side == 0 { "base" } else { "new " };
        println!("  {label}  {}", spell(command));
    }
    let interleave = if options.commands.len() == 2 {
        ", ABBA-interleaved"
    } else {
        ""
    };
    println!(
        "  {} timed + {} warm-up run(s) per command{interleave}",
        options.runs, options.warmup
    );
    println!(
        "  load (1 min) at start: {}; cpufreq governor: {}",
        show_load(load),
        governor()
    );
}

/// One timed run: its wall-clock and the node count it printed.
type Sample = (Duration, u64);

fn run_once(command: &[String]) -> Result<Sample, String> {
    let (program, args) = command.split_first().ok_or("an empty command")?;
    let start = Instant::now();
    let output = Command::new(program)
        .args(args)
        .output()
        .map_err(|error| format!("cannot run `{program}`: {error}"))?;
    let elapsed = start.elapsed();
    if !output.status.success() {
        return Err(format!("`{}` failed: {}", spell(command), output.status));
    }
    let nodes = parse_nodes(&String::from_utf8_lossy(&output.stdout))
        .map_err(|error| format!("`{}`: {error}", spell(command)))?;
    Ok((elapsed, nodes))
}

fn spell(command: &[String]) -> String {
    command.join(" ")
}

/// The count from the single `Nodes searched: <N>` line in `stdout`. Whitespace before the
/// colon is accepted, as Stockfish's `Nodes searched  : N` has it.
fn parse_nodes(stdout: &str) -> Result<u64, String> {
    let mut found = None;
    for line in stdout.lines() {
        let Some(rest) = line.trim().strip_prefix("Nodes searched") else {
            continue;
        };
        let Some(count) = rest.trim_start().strip_prefix(':') else {
            continue;
        };
        if found.is_some() {
            return Err("more than one `Nodes searched:` line".to_owned());
        }
        let count = count.trim();
        found = Some(
            count
                .parse()
                .map_err(|_| format!("`{count}` is not a node count"))?,
        );
    }
    found.ok_or_else(|| "no `Nodes searched: <N>` line in its output".to_owned())
}

/// Which side runs first in each timed pair: base first, then new first, alternating.
fn abba_order(pairs: usize) -> Vec<Vec<usize>> {
    (0..pairs)
        .map(|i| if i % 2 == 0 { vec![0, 1] } else { vec![1, 0] })
        .collect()
}

/// The middle value, or the mean of the two middle values for an even count.
fn median(times: &mut [Duration]) -> Duration {
    times.sort_unstable();
    let mid = times.len() / 2;
    if times.len() % 2 == 1 {
        times[mid]
    } else {
        (times[mid - 1] + times[mid]) / 2
    }
}

/// One command's runs, reduced.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Summary {
    nodes: u64,
    median: Duration,
    min: Duration,
    max: Duration,
}

impl std::fmt::Display for Summary {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let spread =
            self.max.saturating_sub(self.min).as_secs_f64() / self.median.as_secs_f64() * 100.0;
        write!(
            f,
            "nodes {}  median {:.3} s  min {:.3} s  max {:.3} s  spread {spread:.1}%",
            self.nodes,
            self.median.as_secs_f64(),
            self.min.as_secs_f64(),
            self.max.as_secs_f64()
        )
    }
}

fn summarize(runs: &[Sample]) -> Result<Summary, String> {
    let (&(_, nodes), _) = runs.split_first().ok_or("no runs")?;
    if let Some(&(_, other)) = runs.iter().find(|run| run.1 != nodes) {
        return Err(format!(
            "non-deterministic node count ({nodes} and {other} across runs of the same command; \
             INVARIANT 33)"
        ));
    }
    let mut times: Vec<Duration> = runs.iter().map(|run| run.0).collect();
    let median = median(&mut times);
    Ok(Summary {
        nodes,
        median,
        min: times[0],
        max: times[times.len() - 1],
    })
}

/// D-44's verdict on an A/B measurement.
#[derive(Debug, PartialEq)]
enum Verdict {
    /// Same node count, lower median. `speedup` is the base median over the new one.
    Faster { speedup: f64 },
    /// Same node count, median not lower.
    NotFaster { speedup: f64 },
    /// The node count moved: no timing result can make this a speedup.
    Functional { base: u64, new: u64 },
}

impl std::fmt::Display for Verdict {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Faster { speedup } => write!(f, "verdict: faster, {speedup:.3}× (median)"),
            Self::NotFaster { speedup } => {
                write!(f, "verdict: not faster, {speedup:.3}× (median)")
            }
            Self::Functional { base, new } => write!(
                f,
                "verdict: functional change: node count {base} → {new}; needs an SPRT \
                 (INVARIANT 37)"
            ),
        }
    }
}

fn verdict(base: &Summary, new: &Summary) -> Verdict {
    if base.nodes != new.nodes {
        return Verdict::Functional {
            base: base.nodes,
            new: new.nodes,
        };
    }
    let speedup = base.median.as_secs_f64() / new.median.as_secs_f64();
    if new.median < base.median {
        Verdict::Faster { speedup }
    } else {
        Verdict::NotFaster { speedup }
    }
}

/// The 1-minute load average, where the platform has `/proc/loadavg`.
fn load_average() -> Option<f64> {
    let text = std::fs::read_to_string("/proc/loadavg").ok()?;
    text.split_whitespace().next()?.parse().ok()
}

fn show_load(load: Option<f64>) -> String {
    load.map_or_else(|| "unavailable".to_owned(), |load| format!("{load:.2}"))
}

/// The CPU frequency governor. WSL2 and most VMs expose none, which D-44's "pinned governor"
/// cannot then be, and the header says so.
fn governor() -> String {
    std::fs::read_to_string("/sys/devices/system/cpu/cpu0/cpufreq/scaling_governor")
        .map_or_else(|_| "unavailable".to_owned(), |text| text.trim().to_owned())
}

fn today() -> String {
    let seconds = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs());
    let (year, month, day) = civil_from_days(i64::try_from(seconds / 86_400).unwrap_or(0));
    format!("{year:04}-{month:02}-{day:02}")
}

/// The proleptic Gregorian date `days` after 1970-01-01 (Howard Hinnant's `civil_from_days`).
fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    (year, month, day)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ms(millis: u64) -> Duration {
        Duration::from_millis(millis)
    }

    #[test]
    fn the_node_line_is_found_or_rejected() {
        let cases: &[(&str, Result<u64, ()>)] = &[
            ("Nodes searched: 119060324\n123.4 Mnps\n", Ok(119_060_324)),
            ("e2e4: 20\nNodes searched: 400\n", Ok(400)),
            ("Nodes searched  : 42\n", Ok(42)),
            ("  Nodes searched: 7  \n", Ok(7)),
            ("", Err(())),
            ("nodes 5\n", Err(())),
            ("Nodes searched: many\n", Err(())),
            ("Nodes searched: -3\n", Err(())),
            ("Nodes searched: 1\nNodes searched: 1\n", Err(())),
        ];
        for (stdout, expected) in cases {
            assert_eq!(parse_nodes(stdout).map_err(|_| ()), *expected, "{stdout:?}");
        }
    }

    #[test]
    fn median_takes_the_middle() {
        let cases: &[(&[u64], u64)] = &[
            (&[5], 5),
            (&[3, 1, 2], 2),
            (&[10, 1, 4, 3], 3), // (3 + 4) / 2 = 3.5 ms
            (&[9, 9, 1, 100, 2], 9),
        ];
        for (input, expected) in cases {
            let mut times: Vec<Duration> = input.iter().map(|&m| ms(m)).collect();
            let want = if input.len() == 4 {
                Duration::from_micros(3500)
            } else {
                ms(*expected)
            };
            assert_eq!(median(&mut times), want, "{input:?}");
        }
    }

    #[test]
    fn pairs_alternate_which_side_runs_first() {
        assert_eq!(
            abba_order(4),
            vec![vec![0, 1], vec![1, 0], vec![0, 1], vec![1, 0]]
        );
        assert_eq!(
            abba_order(3).iter().flatten().filter(|&&s| s == 0).count(),
            3
        );
    }

    #[test]
    fn a_summary_requires_one_node_count() {
        let summary = summarize(&[(ms(30), 9), (ms(10), 9), (ms(20), 9)]).expect("consistent");
        assert_eq!(
            summary,
            Summary {
                nodes: 9,
                median: ms(20),
                min: ms(10),
                max: ms(30),
            }
        );
        assert!(summarize(&[(ms(10), 9), (ms(10), 8), (ms(10), 9)]).is_err());
    }

    #[test]
    fn the_verdict_is_d44s_rule() {
        let side = |nodes, median| Summary {
            nodes,
            median: ms(median),
            min: ms(median),
            max: ms(median),
        };
        let cases = [
            (
                side(100, 200),
                side(100, 100),
                Verdict::Faster { speedup: 2.0 },
            ),
            (
                side(100, 100),
                side(100, 200),
                Verdict::NotFaster { speedup: 0.5 },
            ),
            (
                side(100, 100),
                side(100, 100),
                Verdict::NotFaster { speedup: 1.0 },
            ),
            (
                side(100, 900),
                side(101, 100),
                Verdict::Functional {
                    base: 100,
                    new: 101,
                },
            ),
        ];
        for (base, new, expected) in cases {
            assert_eq!(verdict(&base, &new), expected, "{base:?} vs {new:?}");
        }
    }

    #[test]
    fn dates_are_gregorian() {
        let cases = [
            (0, (1970, 1, 1)),
            (11_016, (2000, 2, 29)),
            (19_723, (2024, 1, 1)),
            (-1, (1969, 12, 31)),
        ];
        for (days, expected) in cases {
            assert_eq!(civil_from_days(days), expected, "{days}");
        }
    }

    #[test]
    fn arguments_are_validated() {
        let parse = |line: &[&str]| parse_args(line.iter().map(|&s| s.to_owned()));
        let options = parse(&["--runs", "7", "a --depth 6", "b"]).expect("valid");
        assert_eq!(options.runs, 7);
        assert_eq!(options.commands, vec![vec!["a", "--depth", "6"], vec!["b"]]);
        for bad in [
            &[][..],
            &["a", "b", "c"],
            &["--runs", "2", "a"],
            &["--runs"],
            &["--frobnicate", "a"],
            &["   "],
        ] {
            assert!(parse(bad).is_err(), "{bad:?}");
        }
    }
}
