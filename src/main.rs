mod config;
mod error;
mod jmap;
mod mcp;
mod tools;

use std::sync::Arc;

use config::AppConfig;
use dotenv::dotenv;
use error::Result;
use jmap::JmapClient;
use mcp::McpServer;
use tools::register_all;

#[tokio::main]
async fn main() {
    if let Err(err) = run().await {
        eprintln!("fatal error: {err}");
        std::process::exit(1);
    }
}

async fn run() -> Result<()> {
    dotenv().ok();
    init_tracing();

    let config = AppConfig::from_env()?;
    let jmap_client = Arc::new(JmapClient::initialize(&config).await?);

    let instructions = build_instructions(
        jmap_client.is_read_only(),
        jmap_client.submission_supported(),
    );

    let mut server = McpServer::new("jmap", env!("CARGO_PKG_VERSION"), instructions);

    register_all(&mut server, Arc::clone(&jmap_client));

    tracing::info!(
        account = jmap_client.account_id(),
        read_only = jmap_client.is_read_only(),
        submission_supported = jmap_client.submission_supported(),
        "JMAP MCP server initialized"
    );

    server.run().await
}

fn init_tracing() {
    use tracing_subscriber::EnvFilter;

    let env_filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));

    let _ = tracing_subscriber::fmt()
        .with_env_filter(env_filter)
        .with_target(false)
        .try_init();
}

fn build_instructions(is_read_only: bool, submission_supported: bool) -> String {
    let mut instructions = String::from(
        "This is a JMAP (JSON Meta Application Protocol) MCP server that provides comprehensive email management capabilities through JMAP-compliant email servers.\n\n**Available Tools:**\n\n**Email Search & Retrieval:**\n- `search_emails`: Search emails with filters (text queries, sender/recipient, date ranges, keywords, mailbox filtering). Supports pagination.\n- `get_emails`: Retrieve specific emails by ID with full details including headers, body, and attachments.\n- `get_threads`: Get email conversation threads by ID.\n\n**Mailbox Management:**\n- `get_mailboxes`: List mailboxes/folders with hierarchy support and pagination.\n",
    );

    if !is_read_only {
        instructions.push_str(
            "\n**Email Actions:**\n- `mark_emails`: Mark emails as read/unread or flagged/unflagged.\n- `move_emails`: Move emails between mailboxes.\n- `delete_emails`: Delete emails permanently (irreversible).\n",
        );
    } else {
        instructions.push_str(
            "\n**Email Actions:**\n- Account is read-only; modification tools are unavailable.\n",
        );
    }

    if submission_supported {
        instructions.push_str(
            "\n**Email Composition:**\n- `send_email`: Compose and send new emails with support for plain text, HTML, CC/BCC recipients.\n- `reply_to_email`: Reply to existing emails with reply-all support and proper threading.\n",
        );
    } else {
        instructions.push_str(
            "\n**Email Composition:**\n- Email submission capabilities are unavailable for this account; sending and replying tools are disabled.\n",
        );
    }

    instructions.push_str(
        "\n**Usage Guidelines:**\n- All tools use pagination - use `position` parameter for large result sets.\n- Email search supports complex filters including keywords like '$seen', '$flagged', '$draft'.\n- Thread operations maintain conversation context and proper email references.\n- Send/reply operations require either `textBody` or `htmlBody` (or both).\n- Date filters use ISO 8601 format (e.g., '2024-01-15T10:00:00Z').\n\n**JMAP Compatibility:**\nWorks with any JMAP-compliant email server including Cyrus IMAP, Stalwart Mail Server, FastMail, and Apache James. The server automatically detects capabilities and adapts functionality accordingly."
    );

    instructions
}
