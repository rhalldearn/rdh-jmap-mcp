## Zed Guide

Notes for working on `rdh-jmap-mcp` from Zed.

### Initial Setup

- Install the Rust toolchain (`rustup default stable` recommended) if it is not already available to Zed’s tasks.
- Open the repo in Zed and ensure the Rust language server is enabled (`zed: Enable Language Server` → `rust-analyzer`).
- In Zed’s project settings, add the environment variables required to reach your JMAP backend:

```bash
JMAP_SESSION_URL="https://your-jmap-server.com/.well-known/jmap"
JMAP_BEARER_TOKEN="your-bearer-token"
JMAP_ACCOUNT_ID="account-id" # Optional, auto-detected when omitted
```

### Common Tasks

- `cargo run` – launch the MCP server (use Zed’s terminal or the “Run Task” command)
- `cargo test` – exercise the entire suite
- `cargo fmt` – format; hook it into Zed’s “Format on Save” if desired
- `cargo clippy --all-targets --all-features` – lint before pushing

### Navigation Tips

- Use the symbol palette (`Cmd+T`) to jump between modules like `src/tools/email.rs` and `src/tools/submission.rs`.
- Split panes to keep `src/main.rs` and the tool module you are modifying visible at once; Zed’s inline diagnostics update quickly as you type.
- The search panel (`Cmd+Shift+F`) respects `.gitignore`, useful when tracking down schema derivations or tool registry references.

### Coding Conventions

- Keep async functions `Send` to align with Tokio’s multithreaded runtime.
- Prefer strongly typed requests/responses; convert to/from `serde_json::Value` only at the I/O boundary.
- Errors should flow through the shared `AppError` type so MCP clients see structured failures.
- Avoid logging credentials or full request bodies.

### Pre-Commit Checklist

- `cargo fmt`
- `cargo test`
- `cargo clippy --all-targets --all-features`
- Manual `cargo run` smoke test against a non-production JMAP account if you touched submission or transport code

