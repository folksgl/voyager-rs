//! The main search's staged move picker (D-14).
//!
//! [`MovePicker`] yields a node's pseudo-legal moves in D-21's order, generating them only as
//! far as the search gets. A node that cuts on the table move never generates anything, and
//! one that cuts on a capture or a killer never generates its quiet moves. The stages:
//!
//! 1. the table move, already shown pseudo-legal (INVARIANT 15);
//! 2. the tactical moves ([`movegen::generate_tacticals`]) with SEE ≥ 0, by
//!    [`movegen::tactical_key`];
//! 3. the two killers, newest first, each when [`movegen::is_pseudo_legal`] holds;
//! 4. the quiet moves ([`movegen::generate_quiets`]) by butterfly history, read now;
//! 5. the rest of the tactical moves: SEE < 0, then the under-promotions.
//!
//! In check, every evasion is generated and keyed at once, and the picker is the bulk path:
//! [`ordering::score_moves`] then [`ordering::pick_bulk`]. Evasions are few, and staging them
//! would buy nothing.
//!
//! The sequence is **exactly** the bulk path's (INVARIANT 11), so swapping the picker in left
//! `bench` unchanged. Four things make that hold. Each stage keys its moves with the bulk
//! path's own [`ordering::key`]. The key's bands are disjoint, and the stages visit them in
//! band order. Each part of generation is the bulk list filtered in order, so ties still fall
//! to generation order. And the quiets read history at the moment the bulk path does: when
//! the search first reaches the band below the killers (D-14's amendment). The differential
//! test below checks all of it, with history trained between picks.

use super::ordering::{
    self, ButterflyHistory, GOOD_TACTICAL, best_index, is_quiet, key, pick_bulk, take,
};
use crate::board::Position;
use crate::movegen::{self, CheckInfo, Move, MoveList};

/// Where a [`MovePicker`] is, in the order the stages run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stage {
    /// Yield the table move, if there is one.
    TableMove,
    /// Generate and key the tactical moves.
    GenerateTacticals,
    /// Yield the tactical moves with SEE ≥ 0.
    GoodTacticals,
    /// Yield the newest killer.
    FirstKiller,
    /// Yield the older killer.
    SecondKiller,
    /// Generate the quiet moves and key them by history.
    GenerateQuiets,
    /// Yield the quiet moves.
    Quiets,
    /// Yield the remaining tactical moves: SEE < 0, then under-promotions.
    BadTacticals,
    /// In check: generate and key every evasion.
    GenerateEvasions,
    /// In check: yield the evasions.
    Evasions,
    /// Nothing is left.
    Done,
}

/// One node's moves, yielded in D-21's order as the search asks for them (D-14).
///
/// Every move is pseudo-legal and comes out exactly once. Legality is the caller's to check
/// with [`movegen::is_legal`] (D-12).
pub(super) struct MovePicker {
    stage: Stage,
    tt_move: Option<Move>,
    killers: [Move; 2],
    /// The tactical moves in `[0, tactical_end)`, then the quiet ones up to `len`. In check,
    /// the evasions in `[0, len)`.
    moves: [Move; MoveList::CAPACITY],
    /// Each move's ordering key.
    keys: [i32; MoveList::CAPACITY],
    tactical_end: usize,
    len: usize,
    /// The next tactical move to take, or the next evasion.
    tactical_cursor: usize,
    /// The next quiet move to take.
    quiet_cursor: usize,
    /// Whether the evasions' quiets have been keyed again ([`pick_bulk`]).
    refreshed: bool,
}

impl MovePicker {
    /// A picker for a node with the table move `tt_move`, already shown pseudo-legal, and this
    /// ply's `killers`.
    pub(super) const fn new(tt_move: Option<Move>, killers: [Move; 2], in_check: bool) -> Self {
        Self {
            stage: if in_check {
                Stage::GenerateEvasions
            } else {
                Stage::TableMove
            },
            tt_move,
            killers,
            moves: [Move::NONE; MoveList::CAPACITY],
            keys: [0; MoveList::CAPACITY],
            tactical_end: 0,
            len: 0,
            tactical_cursor: 0,
            quiet_cursor: 0,
            refreshed: false,
        }
    }

    /// The next move, or `None` when every move has been yielded. `position` must be the
    /// node's position every time, and `history` the thread's table as it stands now.
    pub(super) fn next(
        &mut self,
        position: &Position,
        check_info: &CheckInfo,
        history: &ButterflyHistory,
    ) -> Option<Move> {
        loop {
            match self.stage {
                Stage::TableMove => {
                    self.stage = Stage::GenerateTacticals;
                    if self.tt_move.is_some() {
                        return self.tt_move;
                    }
                }
                Stage::GenerateTacticals => {
                    let mut list = MoveList::new();
                    movegen::generate_tacticals(position, &mut list);
                    self.append(position, &list, history);
                    self.tactical_end = self.len;
                    self.stage = Stage::GoodTacticals;
                }
                Stage::GoodTacticals => {
                    let end = self.tactical_end;
                    if self.tactical_cursor < end {
                        let best = best_index(&self.keys[..end], self.tactical_cursor);
                        if self.keys[best] >= GOOD_TACTICAL {
                            return Some(self.take_tactical(best));
                        }
                    }
                    self.stage = Stage::FirstKiller;
                }
                Stage::FirstKiller => {
                    self.stage = Stage::SecondKiller;
                    if let Some(killer) = self.killer(position, 0) {
                        return Some(killer);
                    }
                }
                Stage::SecondKiller => {
                    self.stage = Stage::GenerateQuiets;
                    if let Some(killer) = self.killer(position, 1) {
                        return Some(killer);
                    }
                }
                Stage::GenerateQuiets => {
                    // History is read here, where the bulk path keys its quiets again.
                    let mut list = MoveList::new();
                    movegen::generate_quiets(position, &mut list);
                    self.quiet_cursor = self.len;
                    self.append(position, &list, history);
                    self.stage = Stage::Quiets;
                }
                Stage::Quiets => {
                    if self.quiet_cursor < self.len {
                        let (len, i) = (self.len, self.quiet_cursor);
                        let best = best_index(&self.keys[..len], i);
                        self.quiet_cursor += 1;
                        return Some(take(&mut self.moves[..len], &mut self.keys[..len], i, best));
                    }
                    self.stage = Stage::BadTacticals;
                }
                Stage::BadTacticals => {
                    if self.tactical_cursor < self.tactical_end {
                        let best =
                            best_index(&self.keys[..self.tactical_end], self.tactical_cursor);
                        return Some(self.take_tactical(best));
                    }
                    self.stage = Stage::Done;
                }
                Stage::GenerateEvasions => {
                    let mut list = MoveList::new();
                    movegen::evasions(position, check_info, &mut list);
                    self.len = ordering::score_moves(
                        position,
                        &list,
                        self.tt_move,
                        self.killers,
                        history,
                        &mut self.moves,
                        &mut self.keys,
                    );
                    self.stage = Stage::Evasions;
                }
                Stage::Evasions => {
                    if self.tactical_cursor < self.len {
                        let (len, i) = (self.len, self.tactical_cursor);
                        self.tactical_cursor += 1;
                        return Some(pick_bulk(
                            position,
                            history,
                            &mut self.moves[..len],
                            &mut self.keys[..len],
                            i,
                            &mut self.refreshed,
                        ));
                    }
                    self.stage = Stage::Done;
                }
                Stage::Done => return None,
            }
        }
    }

    /// Appends `list`'s moves, minus the table move and the killers, each with its key.
    fn append(&mut self, position: &Position, list: &MoveList, history: &ButterflyHistory) {
        for &m in list.as_slice() {
            if Some(m) == self.tt_move || self.killers.contains(&m) {
                continue;
            }
            self.moves[self.len] = m;
            self.keys[self.len] = key(position, m, self.tt_move, self.killers, history);
            self.len += 1;
        }
    }

    /// Takes the tactical move at `best` into the next tactical slot.
    fn take_tactical(&mut self, best: usize) -> Move {
        let (end, i) = (self.tactical_end, self.tactical_cursor);
        self.tactical_cursor += 1;
        take(&mut self.moves[..end], &mut self.keys[..end], i, best)
    }

    /// Killer `slot`, if it is a move here other than the table move. A killer is always quiet,
    /// so the tactical list never holds one, and the quiet list leaves both out.
    fn killer(&self, position: &Position, slot: usize) -> Option<Move> {
        let killer = self.killers[slot];
        let usable = killer != Move::NONE
            && Some(killer) != self.tt_move
            && movegen::is_pseudo_legal(position, killer);
        debug_assert!(!usable || is_quiet(killer), "killers are quiet");
        usable.then_some(killer)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::board::Color;
    use crate::movegen::test_support::xorshift;
    use crate::notation::fen;

    /// The position corpus's committed sample (D-43): real-game and random-playout positions,
    /// in-check ones among them.
    const CORPUS: &str = include_str!("../../tests/data/position-corpus.tsv");

    fn corpus_positions() -> Vec<Position> {
        CORPUS
            .lines()
            .filter(|line| !line.starts_with('#'))
            .map(|line| fen::parse(line.split('\t').nth(1).unwrap()).unwrap())
            .collect()
    }

    /// A random element of `moves`, or `None` if it is empty.
    fn choose(moves: &[Move], state: u64) -> Option<Move> {
        (!moves.is_empty()).then(|| moves[usize::try_from(state % moves.len() as u64).unwrap()])
    }

    /// What one node's search does to history after its `step`th move: a cutoff somewhere below
    /// it, by the same side, rewards one quiet and penalizes another.
    fn train(history: &mut ButterflyHistory, side: Color, quiets: &[Move], seed: u64, step: usize) {
        let state = xorshift(seed ^ (step as u64 + 1).wrapping_mul(0x9e37_79b9_7f4a_7c15));
        if let (Some(cut), Some(tried)) = (choose(quiets, state), choose(quiets, state >> 20)) {
            let depth = 1 + i32::try_from((state >> 40) % 12).unwrap();
            history.update(side, cut, &[tried], depth);
        }
    }

    /// A history with every quiet here at -2..=2, so ties are common.
    fn seeded_history(side: Color, quiets: &[Move], seed: u64) -> ButterflyHistory {
        let mut history = ButterflyHistory::new();
        let mut state = seed;
        for &m in quiets {
            state = xorshift(state);
            history.set(side, m, i32::try_from(state % 5).unwrap() - 2);
        }
        history
    }

    /// The bulk sequence (D-14): generate everything, key it, then [`pick_bulk`] to the end,
    /// running `after` once each move is out.
    fn bulk(
        position: &Position,
        check_info: &CheckInfo,
        tt_move: Option<Move>,
        killers: [Move; 2],
        history: &mut ButterflyHistory,
        mut after: impl FnMut(&mut ButterflyHistory, usize),
    ) -> Vec<Move> {
        let mut list = MoveList::new();
        if check_info.in_check() {
            movegen::evasions(position, check_info, &mut list);
        } else {
            movegen::generate(position, &mut list);
        }
        let mut moves = [Move::NONE; MoveList::CAPACITY];
        let mut keys = [0; MoveList::CAPACITY];
        let n = ordering::score_moves(
            position, &list, tt_move, killers, history, &mut moves, &mut keys,
        );
        let mut refreshed = false;
        let mut sequence = Vec::new();
        for i in 0..n {
            let m = pick_bulk(
                position,
                history,
                &mut moves[..n],
                &mut keys[..n],
                i,
                &mut refreshed,
            );
            after(history, i);
            sequence.push(m);
        }
        sequence
    }

    /// The picker's sequence, running `after` once each move is out.
    fn staged(
        position: &Position,
        check_info: &CheckInfo,
        tt_move: Option<Move>,
        killers: [Move; 2],
        history: &mut ButterflyHistory,
        mut after: impl FnMut(&mut ButterflyHistory, usize),
    ) -> Vec<Move> {
        let mut picker = MovePicker::new(tt_move, killers, check_info.in_check());
        let mut sequence = Vec::new();
        while let Some(m) = picker.next(position, check_info, history) {
            after(history, sequence.len());
            sequence.push(m);
        }
        sequence
    }

    #[test]
    fn the_picker_yields_exactly_the_bulk_sequence() {
        // INVARIANT 11. Over the corpus, with table moves that are sometimes illegal and
        // sometimes quiet, killers that are sometimes moves here, sometimes another position's
        // and sometimes the table move, and history full of ties. Each case runs twice: with
        // history frozen, and trained after every move the way the search below a node trains
        // it, which is what decides when the quiets must read it.
        let mut state = 0x2545_f491_4f6c_dd1d_u64;
        let mut foreign = Vec::new();
        let (mut in_check, mut killers_used, mut tt_used) = (0, 0, 0);
        let mut list = MoveList::new();
        for position in corpus_positions() {
            let label = fen::serialize(&position);
            let check_info = CheckInfo::new(&position);
            let side = position.side_to_move();
            movegen::generate(&position, &mut list);
            let generated = list.as_slice().to_vec();
            let quiets: Vec<Move> = generated.iter().copied().filter(|&m| is_quiet(m)).collect();

            state = xorshift(state);
            let tt_move = match state % 4 {
                0 => None,
                1 | 2 => choose(&generated, state >> 8),
                _ => choose(&quiets, state >> 8),
            };
            let mut killers = [Move::NONE; 2];
            for killer in &mut killers {
                state = xorshift(state);
                *killer = match state % 4 {
                    0 => Move::NONE,
                    1 => choose(&quiets, state >> 8).unwrap_or(Move::NONE),
                    2 => choose(&foreign, state >> 8).unwrap_or(Move::NONE),
                    _ => tt_move.filter(|&m| is_quiet(m)).unwrap_or(Move::NONE),
                };
            }
            // `Killers::insert` never holds one move twice.
            if killers[1] == killers[0] {
                killers[1] = Move::NONE;
            }
            foreign.clone_from(&quiets);

            state = xorshift(state);
            let seed = state;
            for trained in [false, true] {
                // `after` runs once each move is out: nothing, or what the search under the
                // node would teach history at that point.
                let after = |history: &mut ButterflyHistory, step: usize| {
                    if trained {
                        train(history, side, &quiets, seed, step);
                    }
                };
                let mut history = seeded_history(side, &quiets, seed);
                let expected = bulk(
                    &position,
                    &check_info,
                    tt_move,
                    killers,
                    &mut history,
                    after,
                );
                let mut history = seeded_history(side, &quiets, seed);
                let got = staged(
                    &position,
                    &check_info,
                    tt_move,
                    killers,
                    &mut history,
                    after,
                );
                assert_eq!(
                    got, expected,
                    "{label} tt {tt_move:?} killers {killers:?} trained {trained}"
                );
                // So the legal moves come out in the same order too, which is what the search
                // sees.
                let legal = |moves: &[Move]| -> Vec<Move> {
                    moves
                        .iter()
                        .copied()
                        .filter(|&m| movegen::is_legal(&position, &check_info, m))
                        .collect()
                };
                assert_eq!(legal(&got), legal(&expected), "{label}");
            }

            if check_info.in_check() {
                in_check += 1;
            } else {
                killers_used += killers
                    .iter()
                    .filter(|&&k| k != Move::NONE && Some(k) != tt_move && generated.contains(&k))
                    .count();
                tt_used += usize::from(tt_move.is_some());
            }
        }
        // The cases the test is for did occur.
        assert!(in_check > 100, "{in_check}");
        assert!(killers_used > 1000, "{killers_used}");
        assert!(tt_used > 1000, "{tt_used}");
    }

    #[test]
    fn a_cut_on_the_table_move_generates_nothing() {
        let position = Position::startpos();
        let check_info = CheckInfo::new(&position);
        let mut list = MoveList::new();
        movegen::generate(&position, &mut list);
        let tt_move = list.as_slice()[3];
        let history = ButterflyHistory::new();
        let mut picker = MovePicker::new(Some(tt_move), [Move::NONE; 2], false);
        assert_eq!(picker.next(&position, &check_info, &history), Some(tt_move));
        assert_eq!(picker.stage, Stage::GenerateTacticals);
        assert_eq!(picker.len, 0);
    }
}
