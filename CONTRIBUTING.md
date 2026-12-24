# Contributing to rst-ytdlp

Thanks for wanting to improve rst-ytdlp. The project is small on purpose: a single crate,
one supported site, and a clear separation between fetching info (api.rs), picking streams
(fmt.rs, plan.rs), downloading (dl.rs), and assembling files (merge.rs).

## Development setup

- Rust 1.75 or newer (stable toolchain)
- ffmpeg on PATH for integration work around merging and conversion

Run the full check suite before pushing, matching what CI runs:

```sh
cargo fmt --all -- --check
cargo clippy --all-targets --all-features -- -D warnings
cargo test --all-targets
cargo build
```

## Module layout

The binary entry point is `src/main.rs`; the rest of `src/` holds the pieces it orchestrates:

- `api.rs` - InnerTube player requests, warm-up, retries, visitor id extraction
- `captions.rs` - caption track selection and WebVTT conversion
- `cookies.rs` - Netscape cookie file loading
- `dl.rs` - streaming download with progress, rate limiting, and retries
- `fmt.rs` - stream selection and format listing
- `merge.rs` - ffmpeg merge and audio conversion
- `model.rs` - serde models for the InnerTube player response
- `plan.rs` - simulated download plan for `--simulate` and size filtering
- `playlist.rs` - playlist item expansion
- `search.rs` - InnerTube search
- `sig.rs` - tracked temporary files for graceful Ctrl-C cleanup
- `util.rs` - parsing, sanitizing, template expansion, and small helpers

## Code style

- Public items get doc comments that explain why, not just what.
- Error messages are actionable and include the offending input where useful.
- Keep new dependencies out unless the standard library or existing dependencies cannot do the job.

## Commit conventions

- One logical change per commit. Do not bundle unrelated fixes.
- Use conventional commit prefixes: `feat`, `fix`, `docs`, `refactor`, `test`, `ci`, `chore`, `perf`.
- Write the subject in the imperative mood, under 72 characters.
- Use the body to explain the what and the why. Split it into `What's new:`, `Fix:`, and `Known issue:` sections, omitting any section with nothing to report.
- Code, comments, and documentation are written in English.

## Pull requests

- Open an issue first for behavior changes so the intent is recorded.
- One logical change per PR; keep the diff focused.
- Add or update unit tests alongside any parsing or plan logic.
- Update the README feature list and examples when user-facing behavior changes.

## Testing

Unit tests live next to the code in each module. Tests that need network access are avoided
on purpose so the suite runs offline and fast.

## License

Contributions are accepted under the MIT license, the same terms as the project itself.
