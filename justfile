mod engine_stems 'crates/engine-stems/justfile'

default:
    @just --list

# Prepare development dependencies
setup:
    rustup component add clippy rustfmt llvm-tools-preview
    command -v cargo-llvm-cov >/dev/null || cargo install --locked cargo-llvm-cov
    cargo fetch --locked

# Run the CLI in human mode
run *args:
    cargo run --package engine-stem-cli --bin engine-stem-cli -- {{ args }}

# Run the CLI in agent-facing mode
run-ai *args:
    AGENT=1 cargo run --package engine-stem-cli --bin engine-stem-cli -- {{ args }}

# Build the distributable binary into ./bin
build:
    cargo build --package engine-stem-cli --release --bin engine-stem-cli
    mkdir -p bin
    cp target/release/engine-stem-cli bin/engine-stem-cli

[private]
_fmt-check:
    cargo fmt --package engine-stem-cli -- --check

[private]
_lint:
    cargo clippy --package engine-stem-cli --all-targets -- -D warnings

[private]
_test:
    mkdir -p .tmp
    cargo test --package engine-stem-cli --all-targets

coverage:
    mkdir -p .tmp
    cargo llvm-cov --package engine-stem-cli --exclude-from-report engine-stems --all-targets --fail-under-lines 90

check: _fmt-check _lint _test coverage
    just engine_stems check

test: _test
    just engine_stems test

lint: _lint
    just engine_stems lint

fmt:
    cargo fmt --package engine-stem-cli

fmt-check: _fmt-check
    just engine_stems fmt-check
