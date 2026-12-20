# Contributing to rst-ytdlp

Thanks for wanting to improve rst-ytdlp. The project is small on purpose: a single crate,
one supported site, and a clear separation between fetching info (api.rs), picking streams
(fmt.rs, plan.rs), downloading (dl.rs), and assembling files (merge.rs).

## Development setup

- Rust 1.75 or newer (stable toolchain)
- ffmpeg on PATH for integration work around merging and conversion

Run the full local check before pushing:

```sh
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
cargo build --release
```

## Code style

- Public items get doc comments that explain why, not just what.
- Error messages are actionable and include the offending input where useful.
- Keep new dependencies out unless the standard library or existing dependencies cannot do the job.

## Pull requests

- Open an issue first for behavior changes so the intent is recorded.
- One logical change per PR; keep the diff focused.
- Add or update unit tests alongside any parsing or plan logic.
- Update the README feature list and examples when user-facing behavior changes.

## Testing

Unit tests live next to the code in each module. Tests that need network access are avoided
on purpose so the suite runs offline and fast.
