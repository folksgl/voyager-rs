//! The net project's test vectors, reproduced through Voyager's public API.
//!
//! Each line of `net/test_vectors.tsv` is a FEN, its piece count and the exact centipawn value
//! the inference crate produces for the committed net. Parsing the FEN with Voyager's own parser,
//! refreshing Voyager's accumulators and calling `evaluate` must give exactly that value: this
//! checks the piece and square encodings, the king squares, the side-to-move handling and the
//! piece count end to end, against the project that trained the net (requirements §8.4).

use voyager::eval::{Accumulators, evaluate, net};
use voyager::notation::fen;

#[test]
fn every_test_vector_reproduces_exactly() {
    let net = net::load().expect("the embedded net loads");
    let mut checked = 0;
    for line in include_str!("../net/test_vectors.tsv").lines() {
        if line.starts_with('#') || line.is_empty() {
            continue;
        }
        let fields: Vec<&str> = line.split('\t').collect();
        let [record, pieces, expected] = fields[..] else {
            panic!("malformed vector: {line}");
        };
        let position = fen::parse(record).expect("vector FENs are valid");
        let mut accumulators = Accumulators::default();
        accumulators.refresh(&net, &position);
        let cp = evaluate(&net, &position, &accumulators);
        assert_eq!(cp.to_string(), expected, "{record} ({pieces} pieces)");

        // The mirror evaluates identically: scores are side-to-move relative (D-28).
        let mirrored = position.mirror();
        let mut mirrored_acc = Accumulators::default();
        mirrored_acc.refresh(&net, &mirrored);
        assert_eq!(
            evaluate(&net, &mirrored, &mirrored_acc),
            cp,
            "mirror of {record}"
        );
        checked += 1;
    }
    assert_eq!(checked, 40);
}
