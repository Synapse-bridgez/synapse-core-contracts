.PHONY: check fmt clippy test wasm build bench setup hooks mutants profile-diff

# Run the full local check suite — mirrors the CI job exactly.
# A passing `make check` guarantees the same commit will pass CI.
# Each stage is run in order; on failure the stage name is printed before
# exiting non-zero so contributors know exactly what broke.
check: hooks
check:
	@if [ ! -e .git/hooks/pre-commit ]; then \
		echo "make check: pre-commit hook not installed — run 'make hooks' to install it"; \
	fi
	@$(MAKE) --no-print-directory _check-stage STAGE=fmt CMD='cargo fmt --all -- --check'
	@$(MAKE) --no-print-directory _check-stage STAGE=clippy CMD='cargo clippy --all-targets -- -D warnings'
	@$(MAKE) --no-print-directory _check-stage STAGE=test CMD='cargo test --verbose'
	@$(MAKE) --no-print-directory _check-stage STAGE=wasm CMD='GIT_COMMIT_HASH=$$(git rev-parse HEAD 2>/dev/null || echo unknown) cargo build --target wasm32-unknown-unknown --release'

# Internal helper: run a single check stage and name it on failure.
_check-stage:
	@$(CMD) || { echo "make check: stage '$(STAGE)' failed" >&2; exit 1; }
#
# Each stage prints its name before running and writes "FAILED: <stage>" to
# stderr when it exits non-zero, so CI logs and local runs always identify
# the failing step by name.
check:
	@echo "[1/4] fmt" && \
		cargo fmt --all -- --check || \
		{ echo "FAILED: fmt" >&2; exit 1; }
	@echo "[2/4] clippy" && \
		cargo clippy --all-targets -- -D warnings || \
		{ echo "FAILED: clippy" >&2; exit 1; }
	@echo "[3/4] test" && \
		cargo test --verbose || \
		{ echo "FAILED: test" >&2; exit 1; }
	@echo "[4/4] wasm" && \
		GIT_COMMIT_HASH=$$(git rev-parse HEAD 2>/dev/null || echo unknown) \
		cargo build --target wasm32-unknown-unknown --release || \
		{ echo "FAILED: wasm" >&2; exit 1; }

# ── Individual targets ────────────────────────────────────────────────────────

## Verify formatting matches rustfmt.toml (read-only, same as CI).
fmt:
	@command -v cargo >/dev/null 2>&1 || { echo "fmt: required tool 'cargo' not found"; exit 1; }
	cargo fmt --all -- --check

## Lint with clippy; deny all warnings.
clippy:
	@command -v cargo >/dev/null 2>&1 || { echo "clippy: required tool 'cargo' not found"; exit 1; }
	cargo clippy --all-targets -- -D warnings

## Run the test suite (native host, not wasm).
test:
	@command -v cargo >/dev/null 2>&1 || { echo "test: required tool 'cargo' not found"; exit 1; }
	cargo test --verbose

## Build the release wasm artefact (confirms the cdylib target compiles).
##
## The git commit hash is injected at compile time so that the on-chain
## `contract_metadata()` query reports the exact deployed revision. The build
## script (build.rs) reads `GIT_COMMIT_HASH` first, falling back to
## `git rev-parse HEAD`, and finally to "unknown" for non-git source trees.
## CI sets `GIT_COMMIT_HASH` explicitly (see .github/workflows/) so the value
## baked into a released artefact always reflects the real deployed commit.
wasm:
	@command -v cargo >/dev/null 2>&1 || { echo "wasm: required tool 'cargo' not found"; exit 1; }
	@command -v git >/dev/null 2>&1 || { echo "wasm: required tool 'git' not found"; exit 1; }
	GIT_COMMIT_HASH=$$(git rev-parse HEAD 2>/dev/null || echo unknown) \
		cargo build --target wasm32-unknown-unknown --release

## Plain debug build (quick sanity check).
build:
	@command -v cargo >/dev/null 2>&1 || { echo "build: required tool 'cargo' not found"; exit 1; }
	cargo build --verbose

## Run event-emission benchmarks and print the [bench] summary lines.
## The regression ceilings in src/bench_events.rs are asserted as part of
## `make test`; this target surfaces the raw numbers for local inspection.
## Grep-friendly: all cost lines are prefixed with "[bench]".
bench:
	@command -v cargo >/dev/null 2>&1 || { echo "bench: required tool 'cargo' not found"; exit 1; }
	cargo test bench_ -- --nocapture 2>&1 | grep -E '^\[bench\]|^test bench_'

## Differential test: run the behaviour trace under `release` and
## `release-with-logs` and fail on any divergence (issue #131). Slow: builds
## the test binary twice with LTO. `--self-test` proves detection works.
profile-diff:
	@command -v cargo >/dev/null 2>&1 || { echo "profile-diff: required tool 'cargo' not found"; exit 1; }
	scripts/diff_profiles.sh --self-test
	scripts/diff_profiles.sh

## One-time contributor setup: install the pre-commit hook.
setup:
	@command -v git >/dev/null 2>&1 || { echo "setup: required tool 'git' not found"; exit 1; }
	git config core.hooksPath .git-hooks
	@echo "Pre-commit hook installed. Run 'make check' to verify your environment."

## Install the pre-commit hook (runs cargo fmt --check and cargo clippy).
## Equivalent to: git config core.hooksPath .git-hooks
hooks:
	git config core.hooksPath .git-hooks
	@echo "Pre-commit hook installed (core.hooksPath = .git-hooks)."

## Run cargo-mutants against core contract logic (issue #128).
##
## Requires cargo-mutants to be installed:
##   cargo install cargo-mutants
##
## Exit code 0  — all mutants killed (100% kill rate).
## Exit code 2  — some mutants survived (see mutants.out/).
## Exit code 3  — some tests timed out.
##
## CI uses a minimum-kill-rate budget (see .github/workflows/rust.yml).
mutants:
	@command -v cargo >/dev/null 2>&1 || { echo "mutants: required tool 'cargo' not found"; exit 1; }
	@cargo mutants --version >/dev/null 2>&1 || { echo "mutants: required tool 'cargo-mutants' not found (install with: cargo install cargo-mutants)"; exit 1; }
	cargo mutants --in-place
