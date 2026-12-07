//! D-46's calibration log: Voyager's strength search over many positions, recording every
//! completed iteration's root scores, for `tools/strength/fit.py`.
//!
//! ```sh
//! cargo run --release --example strength_log -- POSITIONS.tsv OUT.jsonl [--nodes N] [--threads T]
//! ```
//!
//! **Why one search per position is enough.** A strength search's move depends only on the last
//! iteration it completed below its node budget, or its static depth 0 (D-46's replay rule,
//! INVARIANT 41). So one search at the largest budget, keeping each completed iteration's root
//! scores and cumulative node count, gives the scores any smaller budget would play from. The fit
//! replays every budget from this log without searching again.
//!
//! **Input.** A TSV with a header row naming `id` and `fen` columns: `tools/strength/sample.py`'s
//! output, or `assemble.py`'s.
//!
//! **Output.** JSON lines. The first describes the run:
//! `{"voyager":"1.1.0","bench":6485777,"nodes":524288,"hash_mb":16,"kappa":0.05,...}`.
//! Each other line is one position:
//! `{"id":"abcdefgh:23","moves":["e2e4",...],"iterations":[[0,20,[12,-3,...]],...]}`.
//! `moves` holds the root's legal moves in generation order. Each iteration is its depth, the
//! search's cumulative node count when it completed, and every move's score in `moves`' order:
//! D-26 centipawns, or a tablebase or mate score. Depth 0 is the static iteration.
//!
//! Beside it, `OUT.utility.tsv` tabulates `strength::utility` for every score the search can
//! return. The fit reads the engine's own utility from it, never a copy of the formula.
//!
//! Every search gets its own table of `strength::HASH_MB` and its own thread data, as a strength
//! search requires; it clears both itself. Searches run on `--threads` threads (all of them by
//! default). The run resumes: a position already in OUT is skipped, provided the first line
//! matches this run's.
//!
//! The exit status is 0 when every position was logged, 1 on a failure, and 2 on a usage error.
//! It lives in `examples/` for the reason D-5 gives: a developer tool that links nothing the
//! engine must not.

use std::collections::HashSet;
use std::fmt::Write as _;
use std::fs::{File, OpenOptions};
use std::io::{BufRead, BufReader, BufWriter, Write};
use std::path::Path;
use std::process::ExitCode;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;
use std::thread;
use std::time::Instant;

use voyager::bench;
use voyager::eval::{Network, score};
use voyager::notation::fen;
use voyager::search::strength::{self, Level, Settings, Strength};
use voyager::search::{self, Limits, Shared, Signals, ThreadData, TranspositionTable};

const USAGE: &str =
    "usage: strength_log POSITIONS.tsv OUT.jsonl [--nodes N] [--threads T]  (default N = 2^19)";

/// A search thread's stack, as the engine's own search threads get (D-24, CONSTANTS).
const SEARCH_STACK: usize = 8 * 1024 * 1024;

/// One position to search.
struct Task {
    id: String,
    fen: String,
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut paths = Vec::new();
    let mut nodes: u64 = 1 << 19;
    let mut threads = thread::available_parallelism().map_or(1, usize::from);
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        let value = match arg.as_str() {
            "--nodes" | "--threads" => it.next().and_then(|v| v.parse::<u64>().ok()),
            _ => {
                paths.push(arg.clone());
                continue;
            }
        };
        match (arg.as_str(), value) {
            ("--nodes", Some(v)) if v > 0 => nodes = v,
            ("--threads", Some(v)) if v > 0 => threads = usize::try_from(v).unwrap_or(1),
            _ => {
                eprintln!("{USAGE}");
                return ExitCode::from(2);
            }
        }
    }
    let [positions, out] = paths.as_slice() else {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    };
    match run(Path::new(positions), Path::new(out), nodes, threads) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("strength_log: {error}");
            ExitCode::FAILURE
        }
    }
}

type Error = Box<dyn std::error::Error>;

fn run(positions: &Path, out: &Path, nodes: u64, threads: usize) -> Result<(), Error> {
    let net = voyager::eval::net::load()?;
    let signature = bench::run(&net, bench::DEPTH, bench::HASH_MB, |_, _| {})?.nodes;
    let header = format!(
        "{{\"voyager\":\"{}\",\"bench\":{signature},\"nodes\":{nodes},\"hash_mb\":{},\
         \"temperature\":0,\"cp_scale\":{},\"kappa\":{},\"progress_scale\":{}}}",
        env!("CARGO_PKG_VERSION"),
        strength::HASH_MB,
        strength::CP_SCALE,
        strength::KAPPA,
        strength::PROGRESS_SCALE,
    );
    let done = logged(out, &header)?;
    let tasks: Vec<Task> = read_tasks(positions)?
        .into_iter()
        .filter(|task| !done.contains(&task.id))
        .collect();
    write_utility_table(&utility_path(out))?;
    eprintln!(
        "strength_log: {} done, {} to go, {threads} threads, {nodes} nodes each, bench {signature}",
        done.len(),
        tasks.len()
    );

    let file = OpenOptions::new().create(true).append(true).open(out)?;
    let mut writer = BufWriter::new(file);
    if done.is_empty() {
        writeln!(writer, "{header}")?;
    }
    let cursor = AtomicUsize::new(0);
    let (send, receive) = mpsc::channel::<Result<String, String>>();
    let start = Instant::now();
    thread::scope(|scope| -> Result<(), Error> {
        for index in 0..threads {
            let send = send.clone();
            let (tasks, cursor, net) = (&tasks, &cursor, &net);
            thread::Builder::new()
                .name(format!("strength-log-{index}"))
                .stack_size(SEARCH_STACK)
                .spawn_scoped(scope, move || worker(tasks, cursor, net, nodes, &send))?;
        }
        drop(send);
        for (count, line) in receive.iter().enumerate() {
            writeln!(writer, "{}", line?)?;
            writer.flush()?;
            let count = count + 1;
            if count % 1000 == 0 || count == tasks.len() {
                let rate = approx(count) / start.elapsed().as_secs_f64();
                let left = approx(tasks.len() - count) / rate / 3600.0;
                eprintln!(
                    "strength_log: {count}/{}, {rate:.1}/s, {left:.1} h left",
                    tasks.len()
                );
            }
        }
        Ok(())
    })
}

/// A count as an `f64`, for the progress line only: exact below 2^32.
fn approx(count: usize) -> f64 {
    f64::from(u32::try_from(count).unwrap_or(u32::MAX))
}

/// Searches tasks until none is left, sending each position's line.
fn worker(
    tasks: &[Task],
    cursor: &AtomicUsize,
    net: &Network,
    nodes: u64,
    send: &mpsc::Sender<Result<String, String>>,
) {
    let tt = TranspositionTable::new(strength::HASH_MB);
    let signals = Signals::new();
    let shared = Shared {
        signals: &signals,
        tt: &tt,
        net,
        syzygy: None,
    };
    let mut td = ThreadData::new();
    let limits = Limits {
        strength: Some(Strength {
            level: Level::Fixed(Settings {
                nodes,
                temperature: 0,
                book: None,
            }),
            seed: 0,
        }),
        ..Limits::default()
    };
    loop {
        let index = cursor.fetch_add(1, Ordering::Relaxed);
        let Some(task) = tasks.get(index) else {
            return;
        };
        let line = log_position(task, &limits, shared, &mut td);
        if send.send(line).is_err() {
            return;
        }
    }
}

/// One position's line: its root moves and every completed iteration's scores.
fn log_position(
    task: &Task,
    limits: &Limits,
    shared: Shared<'_>,
    td: &mut ThreadData,
) -> Result<String, String> {
    let root = fen::parse(&task.fen).map_err(|e| format!("{}: {e}", task.id))?;
    let mut moves: Option<Vec<String>> = None;
    let mut iterations = String::new();
    let mut mismatch = false;
    search::search(&root, &[], limits, shared, td, |report| {
        // Only a completed iteration's report carries root scores.
        if report.root_scores.is_empty() {
            return;
        }
        let these: Vec<String> = report
            .root_scores
            .iter()
            .map(|s| s.mv.to_string())
            .collect();
        match &moves {
            None => moves = Some(these),
            Some(first) => mismatch |= *first != these,
        }
        if !iterations.is_empty() {
            iterations.push(',');
        }
        let _ = write!(iterations, "[{},{},[", report.depth, report.nodes);
        for (i, s) in report.root_scores.iter().enumerate() {
            let _ = write!(iterations, "{}{}", if i > 0 { "," } else { "" }, s.score);
        }
        iterations.push_str("]]");
    });
    let Some(moves) = moves else {
        return Err(format!(
            "{}: no completed iteration (no legal move?)",
            task.id
        ));
    };
    if mismatch {
        return Err(format!(
            "{}: iterations listed different root moves",
            task.id
        ));
    }
    let moves = moves
        .iter()
        .map(|m| format!("\"{m}\""))
        .collect::<Vec<_>>()
        .join(",");
    Ok(format!(
        "{{\"id\":\"{}\",\"moves\":[{moves}],\"iterations\":[{iterations}]}}",
        task.id
    ))
}

/// The ids already in `out`, after checking its first line is `header`.
fn logged(out: &Path, header: &str) -> Result<HashSet<String>, Error> {
    let mut done = HashSet::new();
    let Ok(file) = File::open(out) else {
        return Ok(done);
    };
    let mut lines = BufReader::new(file).lines();
    match lines.next().transpose()? {
        None => return Ok(done),
        Some(first) if first == header => {}
        Some(first) => {
            return Err(format!("{} was started by another run: {first}", out.display()).into());
        }
    }
    for line in lines {
        let line = line?;
        // A line cut short when a run stopped is searched again.
        if !line.ends_with("]]]}") {
            continue;
        }
        if let Some(id) = line
            .strip_prefix("{\"id\":\"")
            .and_then(|rest| rest.split('"').next())
        {
            done.insert(id.to_owned());
        }
    }
    Ok(done)
}

fn read_tasks(path: &Path) -> Result<Vec<Task>, Error> {
    let mut lines = BufReader::new(File::open(path)?).lines();
    let header = lines
        .next()
        .transpose()?
        .ok_or("the positions file is empty")?;
    let column = |name: &str| {
        header
            .split('\t')
            .position(|c| c == name)
            .ok_or(format!("the positions file has no {name} column"))
    };
    let (id, fen) = (column("id")?, column("fen")?);
    let mut tasks = Vec::new();
    for line in lines {
        let line = line?;
        let fields: Vec<&str> = line.split('\t').collect();
        match (fields.get(id), fields.get(fen)) {
            (Some(&id), Some(&fen)) => tasks.push(Task {
                id: id.to_owned(),
                fen: fen.to_owned(),
            }),
            _ => return Err(format!("a short row: {line}").into()),
        }
    }
    Ok(tasks)
}

fn utility_path(out: &Path) -> std::path::PathBuf {
    let mut name = out.as_os_str().to_owned();
    name.push(".utility.tsv");
    name.into()
}

/// `strength::utility` for every score from -INFINITE to INFINITE, one `score<TAB>utility` row
/// each, with enough digits to read back the same `f64`.
fn write_utility_table(path: &Path) -> Result<(), Error> {
    let mut writer = BufWriter::new(File::create(path)?);
    writeln!(writer, "score\tutility")?;
    for s in -score::INFINITE..=score::INFINITE {
        writeln!(writer, "{s}\t{:?}", strength::utility(s))?;
    }
    writer.flush()?;
    Ok(())
}
