# Contributing to rst-ytdlp

Thanks for considering a contribution. The project is small and focused: one site (YouTube), one language (Rust), and a CLI that does the common download jobs well.

## Development setup

- Rust 1.75 or newer (stable toolchain).
- `ffmpeg` on PATH for anything that touches merging or audio conversion; set `FFMPEG_PATH` to point at a specific binary.
- The crate has no external dependencies in tests; unit and integration tests run offline.

## Checks before committing

Run all of these and keep them green:

```sh
cargo fmt --all --check
cargo clippy --all-targets --all-features -- -D warnings
cargo test --all-features
cargo build --release
```

## Where to look

- `src/main.rs` - CLI definition and top-level flow.
- `src/api.rs` - InnerTube requests and model fetching.
- `src/model.rs` - deserialization structs for the player response.
- `src/fmt.rs` - format selection and table printing.
- `src/plan.rs` - the `--simulate` download plan.
- `src/dl.rs` - streaming download with retries.
- `src/merge.rs` - ffmpeg merging and audio conversion.
- `src/util.rs` - shared helpers (URL parsing, filename sanitizing).
- `tests/` - integration tests for planning, URL parsing, and helpers.

## Style

- Keep functions small and focused; one logical change per commit.
- Write comments in plain prose; avoid decorative separator lines.
- Use imperative mood in commit messages and describe why, not just what.
- Don't commit build artifacts, local state, or secrets. `PROGRESS.md` is intentionally gitignored.

## Pull requests

- Open a PR against `main` with a short description of the change and the behavior it adds or fixes.
- The CI workflow runs formatting, clippy, tests, and a release build; make sure they pass before requesting review.
