## Cursor Guide

Quick start notes for working on `rdh-jmap-mcp` inside Cursor.

### Daily Commands

- `cargo run` – start the MCP server in debug mode via the integrated terminal
- `cargo test` – run the full Rust test suite
- `cargo fmt && cargo clippy --all-targets --all-features` – format and lint before shipping changes

### Environment Variables

Set the same variables that power the main README examples. In Cursor’s command palette you can run `Shell Command: Configure Project Environment` to add:

```bash
JMAP_SESSION_URL="https://your-jmap-server.com/.well-known/jmap"
JMAP_BEARER_TOKEN="your-bearer-token"
JMAP_ACCOUNT_ID="account-id" # Optional
```

### Suggested Workflow

- Open `src/main.rs` first; use Cursor’s dependency graph to hop into `src/tools/email.rs` or `src/tools/submission.rs` when debugging tool logic.
- Use inline `cargo test -- <pattern>` runs for focused checks; Cursor preserves the terminal state across commands.
- When editing the large tool modules, rely on Cursor’s AI diff view plus the built-in symbol outline to jump between helper functions.
- Keep an eye on the Problems panel after saves; Cursor surfaces `cargo check` diagnostics automatically if the rust-analyzer server sees issues.

### Repo Conventions

- Async code must stay `Send` to cooperate with the multi-threaded Tokio runtime.
- Prefer typed request/response structs; only drop to `serde_json::Value` at API boundaries.
- All logging should avoid secrets; redact bearer tokens and payloads.

### Handy Snippets

- Add a new tool: follow the pattern in `src/tools/email.rs`, deriving `JsonSchema` for parameters and plugging the handler into the registry in `src/main.rs`.
- For pagination helpers, reuse the utilities already provided in the tool modules instead of rolling new loops.

### Verification Checklist

- `cargo fmt` (or Cursor’s Format Document) passes
- `cargo test` green
- Manual smoke test of `cargo run` against a staging JMAP account if you touched transport or submission logic

