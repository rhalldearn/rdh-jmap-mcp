# Claude Guide

Short brief for Claude Code to work effectively in this repo.

## Quick Start

- `cargo run` – start the MCP server against your configured JMAP backend
- `cargo test` – run all tests
- `cargo build --release` – compile an optimized binary

### Required Environment

```bash
JMAP_SESSION_URL="https://your-jmap-server.com/.well-known/jmap"
JMAP_BEARER_TOKEN="your-bearer-token"
JMAP_ACCOUNT_ID="account-id"  # Optional; auto-detected when omitted
```

## Code Map

- `src/main.rs` – loads configuration, wires the JMAP client, registers tools, drives the MCP loop
- `src/config.rs` – parses environment variables into strongly-typed settings
- `src/error.rs` – shared `AppError` type used for JSON-RPC responses
- `src/jmap/` – session bootstrap plus helpers for typed JMAP method calls
- `src/mcp/` – JSON-RPC transport, tool registry, and request dispatch
- `src/tools/email.rs` – email search, retrieval, mailbox queries, and state changes
- `src/tools/submission.rs` – message composition and submission workflows

## How The Server Behaves

- Registers tools based on the JMAP session document so capabilities match the account
- Uses `jmap-jam` for RFC 8620/8621 compliance and capability detection
- Supports read-only and full-access accounts, disabling mutations when the server lacks submission rights
- Derives `JsonSchema` for tool parameters so MCP clients receive machine-readable definitions
- Propagates errors through `AppError`, surfaced as JSON-RPC error payloads

## Development Tips

- Keep async work `Send` compatible for the Tokio multi-threaded runtime
- Favor typed request/response structs; touch `serde_json::Value` only at boundaries
- Reuse helper utilities in tool modules for validation, pagination, and formatting
- Pagination mirrors the JMAP contract: use `position` and `limit`, and expect opaque ids for emails, threads, and mailboxes

## Security Reminders

- Provide bearer tokens via environment variables only
- Avoid logging secrets or full payloads
- Validate all input before calling JMAP endpoints; protocol-level auth does the rest
