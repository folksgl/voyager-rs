# OpenBench's build contract (D-41): `make EXE=<file>` leaves the engine at <file>.
#
# OpenBench's workers build every commit they test from a GitHub zipball with `make -j EXE=...`.
# CC, CXX and EVALFILE are accepted and ignored: Voyager is Rust, and its net is embedded by the
# voyager-nnue crate (D-25), pinned in Cargo.toml.
#
# RUSTFLAGS would replace .cargo/config.toml's D-2 baseline (x86-64-v3), and OpenBench's worker
# image sets it to target-cpu=native. Unexported here, so every worker builds the D-2 binary that
# `bench` and docs/benchmarks.md describe.
#
# FEATURES passes Cargo features: empty on main, so every SPRT builds the release engine. An SPSA
# run branch sets `FEATURES ?= tune` in one unmerged commit, because OpenBench's workers run a
# plain `make` and the tune build is the only one that lists D-36's search parameters
# (tools/openbench-aws, `ob tune`).

EXE ?= voyager
CARGO ?= cargo
TARGET_DIR := $(or $(CARGO_TARGET_DIR),target)
FEATURES ?=

unexport RUSTFLAGS CARGO_ENCODED_RUSTFLAGS

.PHONY: all clean

all:
	$(CARGO) build --release --locked -p voyager --bin voyager $(if $(FEATURES),--features $(FEATURES))
	cp $(TARGET_DIR)/release/voyager $(EXE)

clean:
	$(CARGO) clean
