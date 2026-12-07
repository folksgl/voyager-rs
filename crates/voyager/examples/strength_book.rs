//! Builds the counts behind D-46's strength book: the moves Lichess Rapid players of each
//! rating play in common opening positions, keyed by Voyager's own position key (D-11).
//!
//! ```sh
//! cargo run --release --example strength_book -- scan SHARDS GAMES.txt...
//! cargo run --release --example strength_book -- count SHARDS OUT.bin [--min N]
//! cargo run --release --example strength_book -- keys POSITIONS.tsv OUT.tsv
//! ```
//!
//! **scan** replays `tools/strength/book_games.py`'s lines (`WHITE_ELO BLACK_ELO SAN...`) with
//! Voyager's move generator, and writes one observation per move played by a mover rated 800 to
//! 2699: the position's key, the mover's 100-point bucket (0 for 800, … 18 for 2600) and the
//! move. The observations go to 64 shard files per thread, by the key's top six bits, so `count`
//! can total each shard in memory. A game whose SAN doesn't resolve stops at that move.
//!
//! **count** totals the shards. A position seen at least `--min` times (default 20), over every
//! bucket together, is kept with its move counts per bucket. Its output is little-endian
//! records of 15 bytes, sorted by key: key `u64`, bucket `u8`, move `u16`, count `u32`. A move
//! is `from | to << 6 | promotion << 12`, squares `a1 = 0 … h8 = 63`, castling as the king's
//! move (`e1g1`), and the promotion 0 for none, then 1 to 4 for a knight, bishop, rook or queen.
//! `tools/strength/book.py` reads it, chooses the book and packs it. `OUT.bin.json` beside it
//! records the start position's key and the observations per bucket, which the packed book carries so the engine can tell a
//! book built with another key scheme (D-11).
//!
//! **keys** writes each position of a TSV with `id` and `fen` columns as `id<TAB>key`, the key
//! in 16 hex digits, so `book.py` and `fit.py` can tell which positions the book covers.
//!
//! The exit status is 0 on success, 1 on a failure and 2 on a usage error. It lives in
//! `examples/` for the reason D-5 gives: a developer tool that links nothing the engine must not.

use std::fs::{self, File};
use std::io::{BufRead, BufReader, BufWriter, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, mpsc};
use std::thread;
use std::time::Instant;

use voyager::board::{File as BoardFile, PieceKind, Position, Rank, Square};
use voyager::movegen::{self, CheckInfo, Move, MoveFlag, MoveList};
use voyager::notation::fen;

const USAGE: &str = "usage: strength_book scan SHARDS GAMES.txt...\n       \
                     strength_book count SHARDS OUT.bin [--min N]\n       \
                     strength_book keys POSITIONS.tsv OUT.tsv";

/// The lowest bucket's rating, and the bucket width; 19 buckets reach 2600 to 2699.
const LOW: u32 = 800;
const STEP: u32 = 100;
const BUCKETS: u32 = 19;
/// Shard files per thread, by the key's top bits.
const SHARDS: usize = 64;
/// An observation: key `u64`, bucket `u8`, move `u16`.
const OBSERVATION: usize = 11;
/// Lines handed to a worker at once.
const CHUNK: usize = 8192;

type Error = Box<dyn std::error::Error>;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let result = match args
        .iter()
        .map(String::as_str)
        .collect::<Vec<_>>()
        .as_slice()
    {
        ["scan", shards, games @ ..] if !games.is_empty() => scan(
            Path::new(shards),
            &games.iter().map(PathBuf::from).collect::<Vec<_>>(),
        ),
        ["count", shards, out] => count(Path::new(shards), Path::new(out), 20),
        ["count", shards, out, "--min", min] => match min.parse() {
            Ok(min) if min > 0 => count(Path::new(shards), Path::new(out), min),
            _ => return usage(),
        },
        ["keys", positions, out] => keys(Path::new(positions), Path::new(out)),
        _ => return usage(),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("strength_book: {error}");
            ExitCode::FAILURE
        }
    }
}

fn usage() -> ExitCode {
    eprintln!("{USAGE}");
    ExitCode::from(2)
}

fn threads() -> usize {
    thread::available_parallelism().map_or(1, usize::from)
}

/// What a worker replayed.
#[derive(Default)]
struct Scanned {
    games: u64,
    observations: u64,
    unresolved: u64,
}

fn scan(shards: &Path, games: &[PathBuf]) -> Result<(), Error> {
    fs::create_dir_all(shards)?;
    if fs::read_dir(shards)?.next().is_some() {
        return Err(format!(
            "{} isn't empty: scan writes a fresh set of shards",
            shards.display()
        )
        .into());
    }
    let start = Instant::now();
    let (send, receive) = mpsc::sync_channel::<Vec<String>>(2 * threads());
    let receive = Mutex::new(receive);
    let totals = thread::scope(|scope| -> Result<Scanned, Error> {
        let workers: Vec<_> = (0..threads())
            .map(|index| {
                let receive = &receive;
                scope.spawn(move || scan_worker(shards, index, receive))
            })
            .collect();
        let mut chunk = Vec::with_capacity(CHUNK);
        for path in games {
            for line in BufReader::new(File::open(path)?).lines() {
                chunk.push(line?);
                if chunk.len() == CHUNK {
                    send.send(std::mem::replace(&mut chunk, Vec::with_capacity(CHUNK)))?;
                }
            }
            eprintln!(
                "strength_book: read {}, {:.0} s",
                path.display(),
                start.elapsed().as_secs_f64()
            );
        }
        send.send(chunk)?;
        drop(send);
        let mut totals = Scanned::default();
        for worker in workers {
            let scanned = worker.join().map_err(|_| "a scan worker panicked")??;
            totals.games += scanned.games;
            totals.observations += scanned.observations;
            totals.unresolved += scanned.unresolved;
        }
        Ok(totals)
    })?;
    eprintln!(
        "strength_book: {} games, {} observations, {} games stopped at a move that didn't resolve, \
         in {:.0} s",
        totals.games,
        totals.observations,
        totals.unresolved,
        start.elapsed().as_secs_f64()
    );
    Ok(())
}

fn scan_worker(
    shards: &Path,
    index: usize,
    receive: &Mutex<mpsc::Receiver<Vec<String>>>,
) -> Result<Scanned, String> {
    let mut writers = (0..SHARDS)
        .map(|shard| {
            File::create(shards.join(format!("t{index:02}-s{shard:02}.bin"))).map(BufWriter::new)
        })
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| e.to_string())?;
    let mut scanned = Scanned::default();
    let mut list = MoveList::new();
    let mut failed = None;
    loop {
        let chunk = {
            let Ok(receive) = receive.lock() else {
                return Err("the work queue was poisoned".into());
            };
            match receive.recv() {
                Ok(chunk) => chunk,
                Err(_) => break,
            }
        };
        for line in &chunk {
            scanned.games += 1;
            let stopped = replay(line, &mut list, |key, bucket, mv| {
                let mut record = [0u8; OBSERVATION];
                record[..8].copy_from_slice(&key.to_le_bytes());
                record[8] = bucket;
                record[9..].copy_from_slice(&mv.to_le_bytes());
                // The key's top six bits pick the shard.
                let shard = usize::try_from(key >> 58).unwrap_or(0);
                if let Err(error) = writers[shard].write_all(&record) {
                    failed.get_or_insert(error.to_string());
                }
                scanned.observations += 1;
            });
            if let Some(token) = stopped {
                scanned.unresolved += 1;
                if scanned.unresolved <= 3 {
                    eprintln!("strength_book: {token:?} didn't resolve in {line:?}");
                }
            }
        }
        if let Some(error) = failed {
            return Err(error);
        }
    }
    for mut writer in writers {
        writer.flush().map_err(|e| e.to_string())?;
    }
    Ok(scanned)
}

/// Replays one game line, reporting each move a bucketed mover played. A token that doesn't
/// resolve ends the game there, and is returned.
fn replay<'a>(
    line: &'a str,
    list: &mut MoveList,
    mut observe: impl FnMut(u64, u8, u16),
) -> Option<&'a str> {
    let mut fields = line.split_ascii_whitespace();
    let (Some(Ok(white)), Some(Ok(black))) = (
        fields.next().map(str::parse::<u32>),
        fields.next().map(str::parse::<u32>),
    ) else {
        return Some(line);
    };
    let mut position = Position::startpos();
    for (ply, san) in fields.enumerate() {
        let Some(mv) = resolve(&position, san, list) else {
            return Some(san);
        };
        let elo = if ply % 2 == 0 { white } else { black };
        if let Some(bucket) = bucket(elo) {
            observe(position.key().bits(), bucket, encode(mv));
        }
        // The game only goes forward: nothing is unmade.
        let _ = movegen::make_move(&mut position, mv);
    }
    None
}

/// A mover's bucket index, 0 for 800–899 to 18 for 2600–2699.
fn bucket(elo: u32) -> Option<u8> {
    let index = elo.checked_sub(LOW)? / STEP;
    if index < BUCKETS {
        u8::try_from(index).ok()
    } else {
        None
    }
}

/// The book's move encoding: `from | to << 6 | promotion << 12`.
fn encode(mv: Move) -> u16 {
    let promotion = match mv.promotion() {
        Some(PieceKind::Knight) => 1,
        Some(PieceKind::Bishop) => 2,
        Some(PieceKind::Rook) => 3,
        Some(PieceKind::Queen) => 4,
        _ => 0,
    };
    u16::from(mv.from().index()) | u16::from(mv.to().index()) << 6 | promotion << 12
}

/// The legal move a SAN token names, if exactly one fits.
fn resolve(position: &Position, san: &str, list: &mut MoveList) -> Option<Move> {
    let san = san.trim_end_matches(['+', '#']);
    movegen::generate(position, list);
    let check_info = CheckInfo::new(position);
    let legal = list
        .as_slice()
        .iter()
        .copied()
        .filter(|&m| movegen::is_legal(position, &check_info, m));
    match san {
        "O-O" => return unique(legal.filter(|m| m.flag() == MoveFlag::KingCastle)),
        "O-O-O" => return unique(legal.filter(|m| m.flag() == MoveFlag::QueenCastle)),
        _ => {}
    }
    let (body, promotion) = match san.split_once('=') {
        Some((body, piece)) => (
            body.as_bytes(),
            Some(kind(piece.as_bytes().first().copied()?)?),
        ),
        None => (san.as_bytes(), None),
    };
    let [rest @ .., file, rank] = body else {
        return None;
    };
    let to = square(*file, *rank)?;
    let (moving, rest) = match rest {
        [first @ (b'N' | b'B' | b'R' | b'Q' | b'K'), rest @ ..] => (kind(*first)?, rest),
        _ => (PieceKind::Pawn, rest),
    };
    let (mut from_file, mut from_rank) = (None, None);
    for &c in rest {
        match c {
            b'a'..=b'h' => from_file = Some(c - b'a'),
            b'1'..=b'8' => from_rank = Some(c - b'1'),
            b'x' => {}
            _ => return None,
        }
    }
    unique(legal.filter(|m| {
        m.to() == to
            && m.promotion() == promotion
            && position.piece_at(m.from()).map(|p| p.kind) == Some(moving)
            && from_file.is_none_or(|f| m.from().file().index() == f)
            && from_rank.is_none_or(|r| m.from().rank().index() == r)
    }))
}

fn kind(letter: u8) -> Option<PieceKind> {
    match letter {
        b'N' => Some(PieceKind::Knight),
        b'B' => Some(PieceKind::Bishop),
        b'R' => Some(PieceKind::Rook),
        b'Q' => Some(PieceKind::Queen),
        b'K' => Some(PieceKind::King),
        _ => None,
    }
}

fn square(file: u8, rank: u8) -> Option<Square> {
    Some(Square::from_coords(
        BoardFile::new(file.checked_sub(b'a')?)?,
        Rank::new(rank.checked_sub(b'1')?)?,
    ))
}

fn unique(mut moves: impl Iterator<Item = Move>) -> Option<Move> {
    let first = moves.next()?;
    moves.next().is_none().then_some(first)
}

fn count(shards: &Path, out: &Path, min: u64) -> Result<(), Error> {
    let start = Instant::now();
    let mut files: Vec<Vec<PathBuf>> = vec![Vec::new(); SHARDS];
    for entry in fs::read_dir(shards)? {
        let path = entry?.path();
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or_default();
        if let Some(shard) = name
            .strip_prefix('t')
            .and_then(|n| n.split_once("-s"))
            .and_then(|(_, s)| s.strip_suffix(".bin"))
            .and_then(|s| s.parse::<usize>().ok())
            .filter(|&s| s < SHARDS)
        {
            files[shard].push(path);
        }
    }
    let cursor = AtomicUsize::new(0);
    let results: Vec<Mutex<Option<Result<Shard, String>>>> =
        (0..SHARDS).map(|_| Mutex::new(None)).collect();
    thread::scope(|scope| {
        for _ in 0..threads() {
            scope.spawn(|| {
                loop {
                    let shard = cursor.fetch_add(1, Ordering::Relaxed);
                    let Some(paths) = files.get(shard) else {
                        return;
                    };
                    let result = count_shard(paths, min);
                    if let Ok(mut slot) = results[shard].lock() {
                        *slot = Some(result);
                    }
                }
            });
        }
    });
    let mut writer = BufWriter::new(File::create(out)?);
    let (mut observations, mut positions, mut records) = (0, 0, 0);
    let mut per_bucket = [0u64; BUCKETS as usize];
    for (shard, slot) in results.into_iter().enumerate() {
        let result = slot
            .into_inner()
            .map_err(|_| "a count worker panicked")?
            .ok_or(format!("shard {shard} wasn't counted"))?;
        let (bytes, seen, kept, buckets) = result?;
        for (total, n) in per_bucket.iter_mut().zip(buckets) {
            *total += n;
        }
        writer.write_all(&bytes)?;
        observations += seen;
        positions += kept;
        records += bytes.len() / 15;
    }
    writer.flush()?;
    let mut summary = out.as_os_str().to_owned();
    summary.push(".json");
    fs::write(
        summary,
        format!(
            "{{\"startpos_key\":\"{:016x}\",\"min\":{min},\"observations\":{observations},\
             \"positions\":{positions},\"records\":{records},\"bucket_observations\":{per_bucket:?}}}\n",
            Position::startpos().key().bits()
        ),
    )?;
    eprintln!(
        "strength_book: {observations} observations, {positions} positions seen at least {min} \
         times, {records} records, in {:.0} s",
        start.elapsed().as_secs_f64()
    );
    Ok(())
}

/// One shard's kept records, its observation count, its kept positions and its observations
/// per bucket.
type Shard = (Vec<u8>, u64, u64, [u64; BUCKETS as usize]);

fn count_shard(paths: &[PathBuf], min: u64) -> Result<Shard, String> {
    let mut packed: Vec<u128> = Vec::new();
    for path in paths {
        let bytes = fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
        if bytes.len() % OBSERVATION != 0 {
            return Err(format!("{} was cut short", path.display()));
        }
        packed.extend(bytes.as_chunks::<OBSERVATION>().0.iter().map(|r| {
            let [k0, k1, k2, k3, k4, k5, k6, k7, ..] = *r;
            u128::from(u64::from_le_bytes([k0, k1, k2, k3, k4, k5, k6, k7])) << 24
                | u128::from(r[8]) << 16
                | u128::from(u16::from_le_bytes([r[9], r[10]]))
        }));
    }
    packed.sort_unstable();
    let mut out = Vec::new();
    let mut kept = 0;
    let mut buckets = [0u64; BUCKETS as usize];
    for &record in &packed {
        if let Some(n) =
            buckets.get_mut(usize::try_from((record >> 16) & 0xFF).unwrap_or(usize::MAX))
        {
            *n += 1;
        }
    }
    for group in packed.chunk_by(|a, b| a >> 24 == b >> 24) {
        if (group.len() as u64) < min {
            continue;
        }
        kept += 1;
        for run in group.chunk_by(|a, b| a == b) {
            let record = run[0];
            let key = u64::try_from(record >> 24).unwrap_or(0);
            let bucket = u8::try_from((record >> 16) & 0xFF).unwrap_or(0);
            let mv = u16::try_from(record & 0xFFFF).unwrap_or(0);
            out.extend_from_slice(&key.to_le_bytes());
            out.push(bucket);
            out.extend_from_slice(&mv.to_le_bytes());
            out.extend_from_slice(&u32::try_from(run.len()).unwrap_or(u32::MAX).to_le_bytes());
        }
    }
    Ok((out, packed.len() as u64, kept, buckets))
}

fn keys(positions: &Path, out: &Path) -> Result<(), Error> {
    let mut lines = BufReader::new(File::open(positions)?).lines();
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
    let (id, fen_column) = (column("id")?, column("fen")?);
    let mut writer = BufWriter::new(File::create(out)?);
    writeln!(writer, "id\tkey")?;
    for line in lines {
        let line = line?;
        let fields: Vec<&str> = line.split('\t').collect();
        let (Some(id), Some(text)) = (fields.get(id), fields.get(fen_column)) else {
            return Err(format!("a short row: {line}").into());
        };
        let position = fen::parse(text).map_err(|e| format!("{id}: {e}"))?;
        writeln!(writer, "{id}\t{:016x}", position.key().bits())?;
    }
    writer.flush()?;
    Ok(())
}
