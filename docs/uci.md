# Universal Chess Interface (UCI) — Specification

Source: `UCI-Protocol-Specification.txt` (April 2006), originally downloaded from
<http://download.shredderchess.com/div/uci.zip>

This document is written as an implementable specification: every rule below is
stated so that a validator can decide it from the input string alone, or is
explicitly marked as undecidable from the string alone (see §10).

The original 2006 text is prose written for humans; it leaves grammar implicit and
contains a few errors and self-contradictions. Where this document departs from the
source, the departure is listed in §11.

---

## 1. Overview

A **UCI command** is a single line of ASCII text sent over a pipe: the GUI writes to
the engine's standard input, the engine writes to its standard output.

The protocol is asymmetric — the two directions have disjoint command vocabularies:

| Direction | Commands |
|-----------|----------|
| GUI → engine (§6) | `uci` `debug` `isready` `setoption` `register` `ucinewgame` `position` `go` `stop` `ponderhit` `quit` |
| Engine → GUI (§7) | `id` `uciok` `readyok` `bestmove` `copyprotection` `registration` `info` `option` |

A validator is therefore always parameterized by direction. The same token stream may
be a valid engine→GUI command and an invalid GUI→engine command (`uciok`), or vice
versa (`isready`).

This document specifies **syntax**. It does not specify whether a syntactically valid
command is *appropriate* — whether the engine is currently searching, or whether a
move is legal in the current position. Those layers are defined and separated in §10.

---

## 2. Lexical structure

Every rule in §6–§9 operates on the token sequence produced by this section.

### 2.1 Line termination

1. A command occupies exactly one line and is terminated by a newline.
2. The terminator may be `LF` (`0x0A`), `CR LF` (`0x0D 0x0A`), or `CR` (`0x0D`), in
   any combination the two operating systems produce. A validator MUST accept all of
   them and MUST strip any trailing `CR` and `LF` bytes before tokenizing.
3. The terminator is not part of the command. A string presented to a validator
   without a terminator is still validated as a command.
4. A line containing only whitespace, or no characters at all, is an **empty
   command**: it is not an error, and it carries no meaning. Implementations
   ignore it.

### 2.2 Tokens

5. **Whitespace** is the space character (`0x20`) and the horizontal tab (`0x09`).
6. Tokens are maximal runs of non-whitespace characters. Any run of one or more
   whitespace characters separates two tokens. Leading and trailing whitespace on the
   line is permitted and insignificant.

   These three lines all tokenize to `["debug", "on"]` and are equally valid:

   ```
   debug on
      debug     on
   \t  debug \t  \t\ton\t
   ```

7. There is no quoting mechanism and no escape character. A token cannot contain
   whitespace. Backslashes are ordinary characters (`c:\chess\tb\4` is one token).
8. Multi-word values (an option name, a registration name, an `info string`) are
   expressed as *several* tokens and rejoined by the parser according to the rules of
   the command that contains them. When rejoining, a parser SHOULD join with a single
   space; the original spacing is not recoverable and is not significant.

### 2.3 Raw-tail tokens

9. Two constructs suspend tokenization and consume the **entire remainder of the
   line** verbatim, whitespace included:
   - `info string <str>` (§7.7)
   - the value of an `option` of `type string` — see §7.8 rule 8.

   Everything after the keyword is the value. Keywords appearing inside it are not
   keywords. There is no way to terminate a raw tail early.

### 2.4 Case sensitivity

10. Command keywords and sub-keywords are **case-sensitive** and always lowercase:
    `debug`, not `Debug`. A validator MUST reject `Debug on` as an unknown command
    (subject to §2.5).
11. Option **names** and option **values** are **case-insensitive** (`setoption name
    nullmove value TRUE` is equivalent to `setoption name Nullmove value true`). This
    applies only to the `<id>` and `<x>` operands of `setoption` and `option`.
12. Move tokens are lowercase (§3).

### 2.5 Unknown tokens

The source states: *"if the engine or the GUI receives an unknown command or token it
should just ignore it and try to parse the rest of the string in this line"*, with the
examples `"joho debug on"` (switches debug on) and `"debug joho on"` (undefined).

This is the single largest ambiguity in the original text. It is resolved normatively
as follows.

13. **Prefix skipping.** Before parsing, discard leading tokens until the first token
    that is a command keyword valid for the current direction. That token begins the
    command; the rest of the line is its argument list.
    - `joho debug on` → `debug on` → valid.
    - `joho lala` → no command keyword found → the line is ignored, exactly as an
      empty command (§2.1 rule 4).
14. **Interior unknown tokens are NOT skipped.** Once a command keyword has been
    found, its argument list is parsed by that command's own grammar. An
    unrecognized token there is governed by that grammar, not by rule 13. Hence
    `debug joho on` is **undefined**: `debug` requires `on` or `off` as its next
    token, and gets `joho`.
15. A **strict validator** (the mode this document defines as "valid") reports a line
    as valid only if the tokens after prefix skipping match a command grammar
    exactly, with no unconsumed trailing tokens.
16. A **lenient parser** (the mode an interoperable engine should run in) additionally
    accepts trailing tokens it does not understand and ignores them, per the source's
    general instruction. §11 rule 4 records this split.

---

## 3. Move format

Moves are written in **long algebraic notation**: origin square, destination square,
and an optional promotion piece. No piece letter, no capture marker, no check marker,
no castling notation.

### 3.1 Grammar

```
move       ::= square square promotion?
             | "0000"
square     ::= file rank
file       ::= "a" | "b" | "c" | "d" | "e" | "f" | "g" | "h"
rank       ::= "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8"
promotion  ::= "q" | "r" | "b" | "n"
```

1. A move token is therefore exactly 4 or 5 characters long.
2. All letters are **lowercase**. `E2E4` is invalid.
3. The promotion character names the piece the pawn becomes. A king (`k`) and a pawn
   (`p`) are not promotion targets and are invalid here.
4. `0000` is the **nullmove**. The source defines it only in the engine→GUI
   direction (as a `bestmove`). It is not a valid move inside a GUI→engine
   `position ... moves` list or a `searchmoves` list. See §11 rule 5.
5. **Castling** is written as the king's own move: `e1g1` (white short), `e1c1`
   (white long), `e8g8`, `e8c8`. There is no dedicated castling token. Under
   Chess960 rules castling is written differently — see §9.
6. **En passant** is written as the pawn's move to the capture square; nothing marks
   it as a capture.

### 3.2 Examples

| Token | Valid | Note |
|-------|-------|------|
| `e2e4` | yes | ordinary move |
| `e7e8q` | yes | promotion to queen |
| `e1g1` | yes | white short castling (standard chess) |
| `e1h1` | yes | white short castling (Chess960, §9) |
| `0000` | engine→GUI only | nullmove |
| `a1a1` | yes (syntactically) | null-displacement; legality is §10 L3 |
| `E2E4` | no | uppercase |
| `e2e9` | no | rank out of range |
| `i2i4` | no | file out of range |
| `e7e8k` | no | `k` is not a promotion target |
| `e2` | no | too short |
| `e2e4qq` | no | too long |
| `Ne2e4` | no | not long algebraic notation |
| `e2-e4` | no | no separator is permitted |

---

## 4. Value token formats

Several commands take a numeric operand written `<x>` in the source. It is defined
once here.

```
uint  ::= digit+                     ; digits "0".."9"
int   ::= "-"? digit+
```

1. **`uint`** — a non-negative decimal integer, one or more digits, no sign, no
   separators, no decimal point, no exponent. Leading zeros are permitted.
2. **`int`** — as `uint`, optionally preceded by a single `-`. A leading `+` is not
   permitted.
3. The following operands are `uint`: `wtime` `btime` `winc` `binc` `movestogo`
   `depth` `nodes` `mate` (in `go`) `movetime` `seldepth` `time` `nodes` `multipv`
   `currmovenumber` `hashfull` `nps` `tbhits` `sbhits` `cpuload` `cpunr`.
4. The following operands are `int`: `score cp <x>`, `score mate <y>`.
   `mate` under `info score` is signed — a negative value means the engine is being
   mated — whereas `mate` under `go` is a plain `uint` search target.
5. No upper bound is imposed by the protocol. A validator MUST NOT reject a value for
   overflowing a fixed-width integer type; an implementation that stores these in
   `u64`/`i64` should saturate or report a separate range error, not a syntax error.
6. Semantic ranges (`movestogo` "will only be sent if x > 0", `hashfull` and
   `cpuload` being permille, `currmovenumber` starting at 1) are advisory and belong
   to §10 L2. They are not syntax.

---

## 5. Notation used in §6–§9

- `x?` — optional. `x*` — zero or more. `x+` — one or more.
- `a | b` — alternatives.
- Literal keywords are in double quotes and are matched case-sensitively (§2.4).
- `<...>` names an operand defined in §3 or §4, or a raw tail (§2.3).
- Juxtaposition means "the next token", with token separation per §2.2.

---

## 6. GUI → engine commands

Eleven commands. Each subsection gives the grammar, the rules a validator applies, and
examples.

### 6.1 `uci`

```
"uci"
```

1. Takes no arguments. The line must contain no further tokens.

### 6.2 `debug`

```
"debug" ( "on" | "off" )
```

1. Exactly one argument, which must be the literal `on` or the literal `off`.
2. A missing argument, or any other token, is invalid — this is the `debug joho on`
   case of §2.5 rule 14.

```
debug on          valid
debug off         valid
debug             invalid  (missing argument)
debug joho on     invalid  (undefined per the source)
debug ON          invalid  (§2.4 rule 10)
```

### 6.3 `isready`

```
"isready"
```

1. Takes no arguments.

### 6.4 `setoption`

```
"setoption" "name" <id> ( "value" <x> )?
```

1. The literal `name` MUST follow `setoption`. It is not optional.
2. `<id>` is one or more tokens. It is terminated by the literal token `value`, or by
   the end of the line.
3. `<id>` MUST NOT be empty: `setoption name` with nothing after it is invalid, as is
   `setoption name value 3`.
4. If the token `value` is present, `<x>` is every remaining token on the line,
   rejoined with single spaces (§2.2 rule 8). `<x>` MAY contain whitespace and MAY be
   empty.
5. An empty string value is conventionally written `<empty>` — a literal 7-character
   token, not an absent token. See §7.8 rule 8.
6. `value` is omitted for options of `type button`, which have no value.
7. `<id>` and `<x>` are matched case-insensitively (§2.4 rule 11).
8. The source advises that the substrings `value` and `name` be avoided inside `<id>`
   and `<x>` so that parsing is unambiguous. This is a *recommendation to senders*, not
   a validation rule: rules 2 and 4 above are unconditional, so `setoption name draw
   value` parses as id `draw`, value `` (empty) and is syntactically valid.

```
setoption name Nullmove value true                       valid
setoption name Selectivity value 3                       valid
setoption name Style value Risky                         valid
setoption name Clear Hash                                valid  (button, id = "Clear Hash")
setoption name NalimovPath value c:\chess\tb\4;c:\chess\tb\5   valid
setoption name UCI_Opponent value none none computer Shredder  valid (§8.2)
setoption Nullmove value true                            invalid (missing "name")
setoption name                                           invalid (empty id)
```

### 6.5 `register`

```
"register" ( "later" | ( "name" <x> )? ( "code" <y> )? )
```

1. At least one of `later`, `name`, or `code` MUST be present. Bare `register` is
   invalid.
2. `later` stands alone and MUST NOT be combined with `name` or `code`.
3. `<x>` (the name) is one or more tokens, terminated by the literal token `code` or
   by the end of the line. `<y>` (the code) is every remaining token on the line.
4. `name` and `code` may appear in either order; if `code` precedes `name`, then
   `<y>` is terminated by `name` symmetrically.
5. Both `<x>` and `<y>` MUST be non-empty when their keyword is present.

```
register later                              valid
register name Stefan MK code 4359874324     valid  (name = "Stefan MK")
register code 4359874324                    valid
register                                    invalid (no token)
register later name Stefan                  invalid (rule 2)
```

### 6.6 `ucinewgame`

```
"ucinewgame"
```

1. Takes no arguments.

### 6.7 `position`

```
"position" ( "startpos" | "fen" <fenstring> ) ( "moves" <move>* )?
```

1. Exactly one of `startpos` or `fen` MUST be present, and it MUST be the first
   argument token.
2. `<fenstring>` is exactly **six** tokens: piece placement, active color, castling
   availability, en passant target, halfmove clock, fullmove number. Their internal
   syntax is specified in `Forsyth–Edwards_Notation.md` and is not restated here; §9
   defines the Chess960 castling-field variant.
3. Some GUIs send a 4-token FEN, omitting the halfmove and fullmove counters (EPD
   style). This document treats a 4-token FEN as **invalid** for strict validation;
   a lenient parser SHOULD accept it and default the two counters to `0` and `1`.
   See §11 rule 6.
4. The `moves` clause is **optional**. The source's one-line grammar shows it without
   brackets, but the worked example `position startpos` and the surrounding prose make
   clear it may be omitted. See §11 rule 2.
5. If the literal `moves` is present, it is followed by zero or more move tokens (§3),
   each of which MUST be well-formed. `moves` with an empty list is valid.
6. `0000` is not a valid entry in the move list (§3.1 rule 4).
7. No token may follow the move list — the move list extends to the end of the line.

```
position startpos                                   valid
position startpos moves e2e4 e7e5                   valid
position startpos moves                             valid  (empty move list)
position fen rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1 moves e2e4   valid
position moves e2e4                                 invalid (rule 1)
position startpos moves e2e4 xyz                    invalid (malformed move)
position fen rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq -   invalid strictly (rule 3)
```

### 6.8 `go`

```
"go" gosub*

gosub ::= "searchmoves" <move>+
        | "ponder"
        | "wtime" <uint>     | "btime" <uint>
        | "winc"  <uint>     | "binc"  <uint>
        | "movestogo" <uint>
        | "depth" <uint>     | "nodes" <uint>
        | "mate"  <uint>     | "movetime" <uint>
        | "infinite"
```

1. Every subcommand is **optional**, and bare `go` is valid — it means "search with no
   constraints".
2. Subcommands may appear in **any order**.
3. A subcommand that takes an operand MUST be followed by a well-formed operand of the
   stated type (§4). `go depth` with nothing after it is invalid; so is `go depth
   infinite`.
4. `searchmoves` is **greedy**: it consumes every following token that is a well-formed
   move (§3), and stops at the first token that is not. That token is then parsed as
   the next `gosub` keyword, and must be one.
   - The terminating keyword set is exactly: `searchmoves` `ponder` `wtime` `btime`
     `winc` `binc` `movestogo` `depth` `nodes` `mate` `movetime` `infinite`.
   - No keyword in that set is a well-formed move, so the two categories never
     collide and the rule is unambiguous. See §11 rule 3.
5. `searchmoves` MUST be followed by at least one move. `go searchmoves infinite` is
   invalid.
6. Repeating a subcommand is not forbidden by the source. A strict validator SHOULD
   accept a repeat; the last occurrence wins.
7. Combinations that make no sense together (`infinite` with `movetime`) are a §10 L2
   concern, not a syntax error.

```
go                                          valid
go infinite                                 valid
go infinite searchmoves e2e4 d2d4           valid
go searchmoves e2e4 d2d4 depth 12           valid  (searchmoves stops at "depth")
go wtime 300000 btime 300000 winc 0 binc 0  valid
go movestogo 40 movetime 5000               valid
go ponder wtime 1000                        valid
go depth                                    invalid (missing operand)
go depth -3                                 invalid (uint is unsigned)
go searchmoves                              invalid (rule 5)
go searchmoves e2e4 lala depth 3            invalid ("lala" is neither move nor keyword)
```

### 6.9 `stop`

```
"stop"
```

1. Takes no arguments. Receiving it while not searching is a §10 L2 condition — the
   engine ignores it; it is not a syntax error.

### 6.10 `ponderhit`

```
"ponderhit"
```

1. Takes no arguments.

### 6.11 `quit`

```
"quit"
```

1. Takes no arguments.

---

## 7. Engine → GUI commands

Eight commands.

### 7.1 `id`

```
"id" ( "name" <x> | "author" <x> )
```

1. Exactly one of `name` or `author` MUST follow `id`.
2. `<x>` is every remaining token on the line, rejoined with single spaces, and MUST
   be non-empty.

```
id name Shredder X.Y      valid
id author Stefan MK       valid
id name                   invalid (empty operand)
id Shredder               invalid (missing "name"/"author")
```

### 7.2 `uciok`

```
"uciok"
```

1. Takes no arguments.

### 7.3 `readyok`

```
"readyok"
```

1. Takes no arguments. It is the reply to `isready`; the source's claim that it "must
   always be answered with `isready`" is an error — see §11 rule 1.

### 7.4 `bestmove`

```
"bestmove" <move> ( "ponder" <move> )?
```

1. Exactly one move token is required.
2. The optional `ponder` keyword is followed by exactly one further move token.
3. `0000` is permitted in either move position (§3.1 rule 4) and signals a nullmove —
   in practice, that no move was found.
4. No tokens may follow.

```
bestmove g1f3                 valid
bestmove g1f3 ponder d8f6     valid
bestmove 0000                 valid
bestmove                      invalid (missing move)
bestmove g1f3 ponder          invalid (missing ponder move)
bestmove g1f3 d8f6            invalid (missing "ponder" keyword)
```

### 7.5 `copyprotection`

```
"copyprotection" ( "checking" | "ok" | "error" )
```

1. Exactly one argument, from that three-value set.

### 7.6 `registration`

```
"registration" ( "checking" | "ok" | "error" )
```

1. Exactly one argument, from that three-value set.
2. Not to be confused with the GUI→engine `register` command (§6.5); the two are
   distinct tokens in opposite directions.

### 7.7 `info`

```
"info" infosub+

infosub ::= "depth" <uint>        | "seldepth" <uint>
          | "time"  <uint>        | "nodes"    <uint>
          | "multipv" <uint>      | "currmovenumber" <uint>
          | "hashfull" <uint>     | "nps"      <uint>
          | "tbhits" <uint>       | "sbhits"   <uint>
          | "cpuload" <uint>
          | "currmove" <move>
          | "score" scoresub
          | "pv" <move>+
          | "refutation" <move>+
          | "currline" <uint>? <move>+
          | "string" <raw tail>

scoresub ::= ( "cp" <int> | "mate" <int> ) ( "lowerbound" | "upperbound" )?
```

1. An `info` command MUST carry at least one sub-key. Bare `info` is invalid.
2. Sub-keys may appear in any order, and any number of them may be combined on one
   line.
3. **Arity table** — how many tokens each sub-key consumes after its keyword:

   | Sub-key | Operand | Arity |
   |---------|---------|-------|
   | `depth` `seldepth` `time` `nodes` `multipv` `currmovenumber` `hashfull` `nps` `tbhits` `sbhits` `cpuload` | `<uint>` (§4) | exactly 1 |
   | `currmove` | `<move>` (§3) | exactly 1 |
   | `score` | see `scoresub` | 2 or 3 |
   | `pv` | `<move>+` | greedy, ≥ 1 |
   | `refutation` | `<move>+` | greedy, ≥ 1 |
   | `currline` | optional `<uint>` then `<move>+` | greedy, ≥ 1 |
   | `string` | raw tail (§2.3) | rest of line |

4. **Greedy sub-keys** (`pv`, `refutation`, `currline`) consume following tokens for as
   long as they are well-formed moves, and stop at the first token that is not — which
   must then be another `info` sub-key. This is the same rule as `go searchmoves`
   (§6.8 rule 4), and it is unambiguous for the same reason: no sub-key name is a
   well-formed move.
5. `string` is **terminal**. Everything after it, including tokens that look like
   sub-keys, is part of `<str>`. `string` MUST therefore be the last sub-key on the
   line, and anything is a valid `<str>`, including the empty string.
6. `refutation` takes the refuted move first, followed by zero or more refuting moves;
   `info refutation d1h5` (no refutation found) is valid, so its move count is ≥ 1.
7. `currline` begins with an optional CPU number. Since a `<uint>` and a `<move>` are
   never the same token shape, the presence of the CPU number is decidable: if the
   first token after `currline` is a `<uint>`, it is `<cpunr>`; otherwise the move list
   begins immediately.
8. `seldepth` requires a `depth` sub-key in the **same** `info` command. This is the
   one cross-field constraint in `info` and a validator can and SHOULD check it.
9. `score mate` is signed (§4 rule 4); `lowerbound` and `upperbound` are bare flags
   that take no operand and are mutually exclusive.

```
info depth 1 seldepth 0                                        valid
info score cp 13 depth 1 nodes 13 time 15 pv f1b5              valid
info depth 2 score cp 214 time 1242 nodes 2124 nps 34928 pv e2e4 e7e5 g1f3   valid
info currmove e2e4 currmovenumber 1                            valid
info score mate -3                                             valid
info score cp 12 lowerbound depth 4                            valid
info refutation d1h5 g6h5                                      valid
info refutation d1h5                                           valid
info currline 1 e2e4 e7e5                                      valid
info string any text at all, depth 3 included                  valid (raw tail)
info                                                           invalid (rule 1)
info seldepth 4                                                invalid (rule 8, no depth)
info depth                                                     invalid (missing operand)
info string hello depth 3                                      valid, but "depth 3" is part of the string
```

### 7.8 `option`

```
"option" "name" <id> "type" <t> optmod*

<t>    ::= "check" | "spin" | "combo" | "button" | "string"
optmod ::= "default" <x> | "min" <uint> | "max" <uint> | "var" <x>
```

1. `name` and `type` are both mandatory, in that order.
2. `<id>` is one or more tokens, terminated by the literal token `type`. It MUST be
   non-empty and MAY contain spaces (`Clear Hash`).
3. `<t>` is exactly one token from the five-value set above.
4. **Modifier legality by type:**

   | Type | `default` | `min` / `max` | `var` |
   |----------|--------------------|---------------|--------------------|
   | `check` | required, `true`/`false` | forbidden | forbidden |
   | `spin` | required, `int` | required, both | forbidden |
   | `combo` | required | forbidden | required, ≥ 1 |
   | `button` | forbidden | forbidden | forbidden |
   | `string` | required (raw tail) | forbidden | forbidden |

   The source gives these only by example; the table above is the normative form.
   See §11 rule 7.
5. For `spin`, `min` MUST be ≤ `max`, and `default` SHOULD lie within `[min, max]`.
   The first is a syntax-adjacent check a validator can make; the second is §10 L2.
6. For `combo`, the `default` value MUST equal one of the `var` values
   (case-insensitively, §2.4 rule 11).
7. For `check`, `default` is the literal `true` or `false`, matched
   case-insensitively.
8. For `string`, the `default` value is a **raw tail** (§2.3): the rest of the line.
   The token `<empty>` denotes the empty string. `default` MUST therefore be the last
   modifier when the type is `string`.
9. For `check`, `spin`, and `combo`, each modifier's value is a single token, and
   modifiers may appear in any order after `type` (though senders conventionally
   write `default`, then `min`, then `max`, then `var`s).
10. Each of `default`, `min`, and `max` may appear at most once. `var` may repeat.

```
option name Nullmove type check default true                            valid
option name Selectivity type spin default 2 min 0 max 4                 valid
option name Style type combo default Normal var Solid var Normal var Risky   valid
option name NalimovPath type string default c:\                         valid
option name Clear Hash type button                                      valid
option name NalimovPath type string default <empty>                     valid (empty default)
option name UCI_EngineAbout type string default Shredder by Stefan Meyer-Kahlen, see www.shredderchess.com   valid
option name Hash type spin default 1 min 1 max 128                      valid
option name Foo type spin default 2 min 0                               invalid (spin needs max)
option name Foo type button default true                                invalid (button takes no default)
option name Foo type combo default Weird var Solid var Risky            invalid (rule 6)
option type check default true                                          invalid (missing name)
option name Foo type slider                                             invalid (unknown type)
```

---

## 8. Predefined option names

Certain `<id>` values have fixed semantics and a fixed type. An engine that offers
them MUST use the type given here, and a GUI MUST NOT display them as ordinary
options.

### 8.1 Reserved identifiers

| `<id>` | Type | Meaning |
|--------|------|---------|
| `Hash` | `spin` | Hash table size in MB. Supported by all engines; default should be small. |
| `NalimovPath` | `string` | Path(s) to Nalimov tablebases, multiple paths joined with `;`. |
| `NalimovCache` | `spin` | Nalimov tablebase cache size in MB. |
| `Ponder` | `check` | Engine is able to ponder. Never causes the engine to ponder on its own. |
| `OwnBook` | `check` | Engine handles its own opening book. |
| `MultiPV` | `spin` | k-best mode; default `1`. |
| `UCI_ShowCurrLine` | `check` | Default `false`. Gates `info currline` (§7.7). |
| `UCI_ShowRefutations` | `check` | Default `false`. Gates `info refutation` (§7.7). |
| `UCI_LimitStrength` | `check` | Default `false`. Implement together with `UCI_Elo`. |
| `UCI_Elo` | `spin` | Target Elo; ignored when `UCI_LimitStrength` is false. |
| `UCI_AnalyseMode` | `check` | `false` while playing a game, otherwise `true`. |
| `UCI_Opponent` | `string` | Opponent description; sub-grammar in §8.2. |
| `UCI_EngineAbout` | `string` | Engine's own description; not normally set by the GUI. |
| `UCI_ShredderbasesPath` | `string` | Folder of, or path to, a Shredder endgame database. |
| `UCI_SetPositionValue` | `string` | Position evaluation override; sub-grammar in §8.3. |
| `UCI_Chess960` | `check` | Default `false`. See §9. |

1. All reserved identifiers other than the first six carry the prefix `UCI_`.
2. A GUI receiving an **unknown** option whose name begins with `UCI_` MUST ignore it
   and MUST NOT show it in the options dialog. It is not an error.
3. Identifiers are matched case-insensitively (§2.4 rule 11).

### 8.2 `UCI_Opponent` value grammar

```
opponent ::= title elo kind <name>
title    ::= "GM" | "IM" | "FM" | "WGM" | "WIM" | "none"
elo      ::= <uint> | "none"
kind     ::= "computer" | "human"
```

1. All four fields are present and in this order; `<name>` is every remaining token,
   rejoined with single spaces, and MUST be non-empty.
2. The whole thing is the `<x>` of a `setoption ... value` (§6.4) and so is itself
   just a token sequence.

```
setoption name UCI_Opponent value GM 2800 human Gary Kasparov     valid
setoption name UCI_Opponent value none none computer Shredder     valid
setoption name UCI_Opponent value 2800 human Bob                  invalid (missing title)
```

### 8.3 `UCI_SetPositionValue` value grammar

```
setposval ::= <int> "+" <fenstring>
            | "clear" "+" <fenstring>
            | "clearall"
```

1. `<int>` is a centipawn score from **White's** point of view (§4 rule 2).
2. `<fenstring>` is a six-token FEN as in §6.7 rule 2.
3. The source writes this form as `<value> + <fen> | clear + <fen> | clearall` and
   does not say whether the `+` is a literal separator token or metasyntax. This
   document takes it as a **literal token**, since the alternation bars in the same
   line are plainly metasyntax while the `+` is not. See §11 rule 8.

---

## 9. Chess960 extension

Chess960 (Fischer Random Chess) is supported through one option and two notational
changes. Nothing else in the protocol differs.

1. An engine that can play Chess960 MUST send, at startup:

   ```
   option name UCI_Chess960 type check default false
   ```

2. The GUI sets `setoption name UCI_Chess960 value true` for a Chess960 game.
3. **Castling moves** are written as *king takes his own rook* — origin square of the
   king, destination square of the rook. In the standard start position, white short
   castling is therefore `e1h1`, not `e1g1`. Both forms are syntactically valid moves
   under §3; only the interpretation changes, so **the move grammar is unaffected and
   a syntax validator needs no Chess960 mode**.
4. In **FEN and EPD** strings, the castling-availability field names the *file letter*
   of each castling rook rather than `K`/`Q`/`k`/`q`: uppercase for White, lowercase
   for Black. The standard start position is written:

   ```
   rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w AHah -
   ```

   This diverges from the castling field described in `Forsyth–Edwards_Notation.md`
   §3. A FEN validator used behind `position fen` (§6.7) must accept
   `[A-Ha-h]+` in that field when Chess960 mode is active, in addition to the
   standard `KQkq` form.
5. Note that the example above is an **EPD**-style four-field record; a
   `position fen` command still requires the six-token form (§6.7 rule 2).

---

## 10. Validation levels

"Is this a valid UCI string?" has three different answers, and an implementation
should keep them apart.

### L1 — Syntactic (decidable from the string alone)

This is what §2–§9 define, and what a `is_valid_uci_command(line, direction)` function
returns. It covers: line termination and tokenization, the command keyword being known
for the direction, the argument grammar matching, operand token shapes (`<move>`,
`<uint>`, `<int>`), arity, and the intra-command constraints explicitly listed
(`info seldepth` requires `depth`; `option` modifier legality; `spin` min ≤ max;
`combo` default among vars).

### L2 — Contextual (requires protocol state)

Not decidable from one line. Per the source, these conditions cause the receiver to
**ignore** the command; they are NOT errors and MUST NOT be reported as invalid
syntax. Examples:

- `stop` while the engine is not calculating.
- `ponderhit` when the engine is not pondering.
- `go` without a preceding `position`.
- `bestmove ... ponder <move>` when no search was running.
- `setoption` naming an option the engine never advertised.
- `isready` / `uci` ordering, `uciok` before `id`, and similar handshake sequencing.
- Advisory ranges: `movestogo > 0`, `hashfull` and `cpuload` in `0..=1000`,
  `currmovenumber` starting at 1, `multipv` ≥ 1.

### L3 — Semantic (requires a chess position)

Out of scope for this document entirely:

- Whether a move in `position ... moves` or `go searchmoves` is **legal**.
- Whether a `<fenstring>` describes a **reachable or even legal** board
  (`Forsyth–Edwards_Notation.md` covers board-level validity).
- Whether a promotion character is consistent with the moving piece.
- Whether `bestmove` is legal in the position.

A string such as `position startpos moves e2e5` is **L1-valid** and **L3-invalid**. A
validator that answers the question in this document's title returns *valid*.

---

## 11. Deviations from the 2006 source text

Points where the original is wrong, silent, or self-contradictory, and what this
document normatively specifies instead.

1. **`readyok` direction error.** The source says `readyok` "must always be answered
   with `isready`", reversing the two. The correct relation, stated everywhere else in
   the same document, is: the GUI sends `isready`, the engine answers `readyok`. §7.3
   follows the correct relation.
2. **`position ... moves` is optional.** The source's grammar line
   `position [fen <fenstring> | startpos ] moves <move1> .... <movei>` shows `moves`
   unbracketed, implying it is mandatory, while its own worked example sends
   `position startpos` and `go infinite`. §6.7 rule 4 makes `moves` optional, and also
   permits `moves` with an empty list.
3. **`searchmoves` termination is unspecified.** The source never says where the move
   list ends. §6.8 rule 4 defines it as greedy over well-formed moves, terminated by
   any `go` sub-keyword, and notes that the two token classes are disjoint so the rule
   is unambiguous. The same rule is applied to `info pv`, `refutation`, and `currline`
   (§7.7 rule 4).
4. **Strict vs lenient trailing tokens.** The source's blanket "ignore unknown tokens"
   rule, read literally, makes *every* line valid, which makes validation meaningless.
   §2.5 splits this: unknown tokens *before* the command keyword are skipped (as the
   `joho debug on` example requires); unknown tokens *inside* the argument list are a
   strict-mode error (as the `debug joho on` example requires); a lenient parser may
   additionally drop unrecognized trailing tokens.
5. **`0000` is engine→GUI only.** The source introduces the nullmove solely as
   something "from the Engine to the GUI". §3.1 rule 4 accordingly excludes it from
   `position ... moves` and `go searchmoves`.
6. **Four-field FEN after `position fen`.** The source assumes a full FEN. Many real
   GUIs send an EPD-style four-field record, and the Chess960 example in the source
   itself is four fields. §6.7 rule 3 keeps six fields as the strict requirement and
   makes the four-field form a documented lenient extension.
7. **`option` modifier legality is example-only.** The source states which modifiers
   go with which type only by showing five example lines. §7.8 rule 4 turns that into
   an explicit table, including that `button` takes no modifiers at all and that
   `combo` requires its `default` to be one of its `var`s.
8. **`UCI_SetPositionValue` separator.** The `+` in the source's format line is
   ambiguous between literal and metasyntax; §8.3 rule 3 fixes it as a literal token.
9. **`register` requires an argument.** The source lists the allowed tokens but never
   says bare `register` is invalid. §6.5 rule 1 requires at least one of `later`,
   `name`, `code`, since a bare `register` conveys nothing.
10. **Case sensitivity is never stated.** The source specifies case-insensitivity only
    for option names and values. §2.4 makes command keywords case-sensitive, matching
    universal practice among real engines and GUIs.
