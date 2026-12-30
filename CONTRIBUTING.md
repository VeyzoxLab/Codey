# Contributing to Codey

Follow [development setup](README.md#development). Community is the default for contributions. No cloud account or deployment configuration is required.

Use a small example to reproduce a bug and add a regression test. For UI changes include screenshots with synthetic data. Describe any new tool permissions, network requests or changes to saved data.

## Checks

Run these from the project root on Windows with Edge installed.

```powershell
npm ci
npm run check:community
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
npm test
npm run test:ui
```

The Rust build embeds the frontend. Run `npm run build` before standalone Cargo commands in a fresh checkout. Integration tests accept an absolute `CODEY_BIN` path. The UI suite includes Harness V2 and uses headless Edge.

Keep lockfiles and the prebuilt Blood WASM in source control. Follow [Blood instructions](blood/README.md) for changes to priority logic. If Graphify is installed, run `npm run graph` after structural changes. Keep generated indexes, profiles, local configuration, logs and builds out of patches.

## Native Rattle verification

On Linux x86-64, follow the [upstream compiler setup](https://github.com/anthropics/rattle/blob/main/rattle/README.md). Set `RATTLE_ROOT` to the absolute path of the built Rattle module containing MODULE.bazel and user.bazelrc. Run `bash scripts/verify-linux.sh`. The script links that module under the ignored .tools directory. Without RATTLE_ROOT the native proof is skipped. Rust tests exercise the compiled policy separately.
