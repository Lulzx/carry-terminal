# Contributing to Carry

Carry is an early macOS developer preview. Small, testable changes are the easiest to review.

## Before you start

- Search existing issues and discussions.
- Open an issue before a large architecture or provider-integration change.
- Never include terminal transcripts, environment variables, provider databases, credentials,
  or paths copied from a real user's workspace in fixtures or screenshots.
- Use fictional `sample-project` data in every public artifact.

## Local checks

```sh
./scripts/bootstrap-ui-deps.sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo fmt --manifest-path crates/carry-app/Cargo.toml -- --check
cargo clippy --manifest-path crates/carry-app/Cargo.toml --all-targets -- -D warnings
swift build --package-path native/carry-menu -c release
./scripts/build-app.sh
codesign --verify --deep --strict --verbose=2 target/Carry.app
```

## Pull requests

Explain the user-visible result, the process or persistence boundary affected, and how you
tested failure and restore behavior. Keep generated dependencies and build output out of the
commit. By contributing, you agree that your contribution is licensed under Apache-2.0.
