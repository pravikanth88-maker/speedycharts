# Contributing to SpeedyCharts

Thanks for your interest. The project is at the design stage, so the most useful contributions right now are:

- Feedback on [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) and [docs/ROADMAP.md](docs/ROADMAP.md) (open an issue).
- Prototypes that answer an open question in the roadmap's risk table.

## Ground rules

- **Performance is a feature.** A change that touches a hot path (rendering, input, series updates, indicators, feed processing) should include a benchmark result before and after.
- **No JSON on hot paths.** Per-frame and per-tick data moves as binary columns.
- **Indicators need parity tests**: batch and incremental output must match.
- **Never commit credentials**, API keys, access tokens or personal market data.

## Workflow

1. Open or pick an issue, and say you're working on it.
2. Branch from `main`, keep PRs focused on one change.
3. Run locally before pushing (once code exists):
   - `cargo fmt --all && cargo clippy --all-targets -- -D warnings && cargo test`
   - `pnpm lint && pnpm test`
4. Describe what changed, why, and how you verified it.

## Commit messages

Short imperative summary line (≤ 72 chars), blank line, then the why. Example: `Add LOD level selection for candle pipeline`.

## License

By contributing, you agree that your contributions are dual licensed under MIT OR Apache-2.0, as described in the README.
