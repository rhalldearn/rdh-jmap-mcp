use std::sync::Arc;

use crate::jmap::JmapClient;
use crate::mcp::McpServer;

pub mod email;
pub mod submission;

pub fn register_all(server: &mut McpServer, jmap: Arc<JmapClient>) {
    email::register_email_tools(server, Arc::clone(&jmap));

    if jmap.submission_supported() {
        submission::register_submission_tools(server, jmap);
    }
}
