# Contributing to SpeedyCharts

Thanks for your interest. Useful contributions right now are:

- Bug and performance reports from real use, above all on GPUs, browsers and systems we haven't tried.
- Items from [docs/ROADMAP.md](docs/ROADMAP.md) that are not done. [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) says how the parts fit together.
- New data sources and indicators.

Everyone taking part is expected to follow the [code of conduct](CODE_OF_CONDUCT.md).

## Ground rules

- **Performance is a feature.** A change that touches a hot path (rendering, input, series updates, indicators, feed processing) should include a benchmark result before and after.
- **No JSON on hot paths.** Per-frame and per-tick data moves as binary columns.
- **Indicators need parity tests**: batch and incremental output must match.
- **Never commit credentials**, API keys, access tokens or personal market data.

## Workflow

1. Open or pick an issue, and say you're working on it.
2. Branch from `main`, keep PRs focused on one change.
3. Run locally before pushing ([docs/GETTING_STARTED.md](docs/GETTING_STARTED.md) has the setup):
   - `cargo fmt --all && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace`
   - `node scripts/build-wasm.mjs --dev`, after a change to the engine
   - `pnpm typecheck && pnpm test`
4. Describe what changed, why, and how you verified it.

## Commit messages

Short imperative summary line (≤ 72 chars), blank line, then the why. Example: `Add LOD level selection for candle pipeline`.

## License

By contributing, you agree that your contributions are dual licensed under MIT OR Apache-2.0, as described in the README.
