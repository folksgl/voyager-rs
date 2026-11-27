//! The UCI codec, exercised as an external consumer.
//!
//! Unit tests live beside the code they cover and can see `pub(crate)`. This file
//! deliberately cannot: it compiles as `voyager::…`, the same way a GUI or D-40's
//! perft harness does, so anything it needs has to be genuinely public. That is the
//! property rec 2.7 asks Stage 1 to design to rather than discover at S1.11, and rec
//! 3.7's reason for keeping movegen internals `pub(crate)` — a doc example that
//! forces a `pub` is INVARIANT 8's encapsulation traded away for documentation.
//!
//! `go perft <depth>` lands here at S1.10; INVARIANT 32's carve-out (a `go` that
//! emits no `bestmove`) is a protocol-level claim, so it is asserted at this level.

use std::str::FromStr;

use voyager::uci::{Command, Response};

/// A whole GUI-to-engine session, parsed the way `main.rs` parses it.
///
/// `main.rs` owns the I/O loop and cannot be linked from a test (INVARIANT 3, and
/// nothing may depend on the binary target), so the loop's *decisions* are what get
/// checked: one line in, one `Command` out, unknown input surviving as an error
/// rather than a panic.
fn session(lines: &[&str]) -> Vec<Result<Command, voyager::uci::UciParseError>> {
    lines.iter().map(|line| Command::from_str(line)).collect()
}

#[test]
fn the_handshake_parses_as_a_sequence() {
    let parsed = session(&["uci", "isready", "ucinewgame", "quit"]);
    let commands: Vec<_> = parsed.into_iter().map(Result::unwrap).collect();
    assert_eq!(
        commands,
        vec![
            Command::Uci,
            Command::IsReady,
            Command::UciNewGame,
            Command::Quit,
        ]
    );
}

#[test]
fn the_handshake_renders_the_lines_a_gui_waits_on() {
    // A GUI blocks on `uciok` after `uci` and on `readyok` after `isready`; getting
    // either spelling wrong hangs the harness rather than failing it, which is why
    // this is checked as exact text.
    let rendered: Vec<String> = [
        Response::IdName("Voyager 0.1.0".to_owned()),
        Response::IdAuthor("Garrett Folks".to_owned()),
        Response::UciOk,
        Response::ReadyOk,
    ]
    .iter()
    .map(ToString::to_string)
    .collect();

    assert_eq!(
        rendered,
        vec![
            "id name Voyager 0.1.0",
            "id author Garrett Folks",
            "uciok",
            "readyok",
        ]
    );
}

#[test]
fn unknown_input_is_an_error_value_not_a_panic() {
    // The protocol requires unrecognized input be ignored rather than fatal, and
    // `main.rs` reports it as `info string {error}`. The obligation the library
    // carries is only that it returns rather than unwinds.
    for line in ["frobnicate", "", "   ", "debug maybe", "go wtime"] {
        assert!(
            Command::from_str(line).is_err(),
            "{line:?} should not parse"
        );
    }
}

#[test]
fn parsing_tolerates_the_whitespace_guis_actually_send() {
    for line in ["isready", "  isready", "isready  ", "\tisready\t"] {
        assert_eq!(Command::from_str(line).unwrap(), Command::IsReady);
    }
}

#[test]
fn a_position_is_reachable_from_outside_the_crate() {
    // The public surface rec 2.7 lists starts here: `notation::fen::parse` plus the
    // read accessors. If `Position` ever needs a `pub(crate)` mutator to be usable
    // from a test, INVARIANT 8 has been given back.
    let position = voyager::notation::fen::parse(voyager::notation::fen::STARTING_POSITION)
        .expect("the starting position is valid FEN");

    assert_eq!(position.side_to_move(), voyager::board::Color::White);
    assert_eq!(position.fullmove_number(), 1);
    assert_eq!(position.halfmove_clock(), 0);
    assert_eq!(
        voyager::notation::fen::serialize(&position),
        voyager::notation::fen::STARTING_POSITION
    );
}

/// Drives the library's `Engine` the way `main.rs` does, collecting the wire lines.
fn drive(lines: &[&str]) -> Vec<String> {
    use std::sync::Arc;
    use std::sync::mpsc;
    use voyager::control::{Engine, Flow, Identity};

    let (sink, out) = mpsc::channel();
    let net = Arc::new(voyager::eval::net::load().unwrap());
    let identity = Identity {
        name: "Voyager 0.1.0".to_owned(),
        author: "Garrett Folks".to_owned(),
    };
    let mut engine = Engine::new(identity, net, sink);
    for line in lines {
        if let Ok(command) = Command::from_str(line)
            && engine.handle(command) == Flow::Quit
        {
            break;
        }
    }
    drop(engine);
    out.iter().map(|r: Response| r.to_string()).collect()
}

#[test]
fn a_full_session_gets_one_bestmove_per_go_and_none_for_perft() {
    // INVARIANT 32: exactly one `bestmove` per `go`, and `go perft` is the one exception.
    let lines = drive(&[
        "uci",
        "isready",
        "ucinewgame",
        "position startpos",
        "go wtime 1000 btime 1000",
        "go infinite",
        "isready",
        "stop",
        "go perft 1",
        "quit",
    ]);
    let bestmoves = lines.iter().filter(|l| l.starts_with("bestmove ")).count();
    assert_eq!(bestmoves, 2, "{lines:#?}");
    assert_eq!(lines.iter().filter(|l| *l == "readyok").count(), 2);
    // `go perft 1` from the start: twenty root moves of one leaf each.
    assert!(
        lines.iter().any(|l| l == "Nodes searched: 20"),
        "{lines:#?}"
    );
    assert_eq!(
        lines.iter().filter(|l| l.ends_with(": 1")).count(),
        20,
        "{lines:#?}"
    );
}

#[test]
fn the_full_command_surface_parses_from_outside_the_crate() {
    for line in [
        "setoption name Hash value 32",
        "position startpos moves e2e4 e7e5",
        "position fen 8/8/8/4k3/8/8/4K3/8 w - - 0 1",
        "go wtime 1000 btime 1000 winc 10 binc 10 movestogo 20",
        "go infinite searchmoves e2e4 d2d4",
        "go perft 3",
        "ponderhit",
    ] {
        assert!(Command::from_str(line).is_ok(), "{line:?} should parse");
    }
}
