.PHONY: check fmt clippy test wasm build bench setup mutants profile-diff check-schema-migration

# Run the full local check suite — mirrors the CI job exactly.
# A passing `make check` guarantees the same commit will pass CI.
check: fmt clippy test wasm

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

## Run the schema migration check against the default manifest.
##
## Verifies that the schema_version() reported by the release WASM has an
## exact matching entry in migrations.toml. Requires the release WASM to
## already be built (`make wasm`). This target is intentionally NOT wired
## into `make check`; run it explicitly after a schema-version bump.
check-schema-migration:
	@command -v cargo >/dev/null 2>&1 || { echo "check-schema-migration: required tool 'cargo' not found"; exit 1; }
	scripts/check_schema_migration.sh
