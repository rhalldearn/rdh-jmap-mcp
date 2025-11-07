use std::sync::Arc;

use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Map, Value, json};
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

use crate::error::{AppError, Result};
use crate::jmap::{Comparator, EmailFilterCondition, JmapClient, MailboxFilterCondition};
use crate::mcp::{McpServer, Tool, ToolResponse};

const SEARCH_DESCRIPTION: &str = "Search emails with various filters including text search, sender/recipient filters, date ranges, and keywords. Results are paginated - use position parameter for pagination.";
const MAILBOX_DESCRIPTION: &str =
    "Get list of mailboxes/folders. Results are paginated - use position parameter for pagination.";
const EMAILS_DESCRIPTION: &str = "Get specific emails by their IDs. Returns full email details including headers, body, and attachments.";
const THREADS_DESCRIPTION: &str =
    "Get email threads by their IDs. A thread contains multiple related emails.";
const MARK_DESCRIPTION: &str =
    "Mark emails as read/unread or flagged/unflagged. You can update multiple keywords at once.";
const MOVE_DESCRIPTION: &str = "Move emails from their current mailbox to a different mailbox.";
const DELETE_DESCRIPTION: &str = "Delete emails permanently. This action cannot be undone.";

pub fn register_email_tools(server: &mut McpServer, jmap: Arc<JmapClient>) {
    {
        let client = Arc::clone(&jmap);
        server.add_tool(Tool::new(
            "search_emails",
            SEARCH_DESCRIPTION,
            move |args: SearchEmailsArgs| {
                let client = Arc::clone(&client);
                async move { handle_search_emails(client, args).await }
            },
        ));
    }

    {
        let client = Arc::clone(&jmap);
        server.add_tool(Tool::new(
            "get_mailboxes",
            MAILBOX_DESCRIPTION,
            move |args: GetMailboxesArgs| {
                let client = Arc::clone(&client);
                async move { handle_get_mailboxes(client, args).await }
            },
        ));
    }

    {
        let client = Arc::clone(&jmap);
        server.add_tool(Tool::new(
            "get_emails",
            EMAILS_DESCRIPTION,
            move |args: GetEmailsArgs| {
                let client = Arc::clone(&client);
                async move { handle_get_emails(client, args).await }
            },
        ));
    }

    {
        let client = Arc::clone(&jmap);
        server.add_tool(Tool::new(
            "get_threads",
            THREADS_DESCRIPTION,
            move |args: GetThreadsArgs| {
                let client = Arc::clone(&client);
                async move { handle_get_threads(client, args).await }
            },
        ));
    }

    if !jmap.is_read_only() {
        let client = Arc::clone(&jmap);
        server.add_tool(Tool::new(
            "mark_emails",
            MARK_DESCRIPTION,
            move |args: MarkEmailsArgs| {
                let client = Arc::clone(&client);
                async move { handle_mark_emails(client, args).await }
            },
        ));

        let client = Arc::clone(&jmap);
        server.add_tool(Tool::new(
            "move_emails",
            MOVE_DESCRIPTION,
            move |args: MoveEmailsArgs| {
                let client = Arc::clone(&client);
                async move { handle_move_emails(client, args).await }
            },
        ));

        let client = Arc::clone(&jmap);
        server.add_tool(Tool::new(
            "delete_emails",
            DELETE_DESCRIPTION,
            move |args: DeleteEmailsArgs| {
                let client = Arc::clone(&client);
                async move { handle_delete_emails(client, args).await }
            },
        ));
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
struct SearchEmailsArgs {
    #[schemars(description = "Text search query to find in email content")]
    pub query: Option<String>,
    #[schemars(description = "Email address to filter messages from")]
    pub from: Option<String>,
    #[schemars(description = "Email address to filter messages to")]
    pub to: Option<String>,
    #[schemars(description = "Text to search for in email subjects")]
    pub subject: Option<String>,
    #[schemars(description = "Mailbox ID to search within")]
    #[serde(rename = "inMailbox")]
    pub in_mailbox: Option<String>,
    #[schemars(description = "Keyword to filter by (e.g., '$seen', '$flagged')")]
    #[serde(rename = "hasKeyword")]
    pub has_keyword: Option<String>,
    #[schemars(description = "Keyword to exclude (e.g., '$seen', '$draft')")]
    #[serde(rename = "notKeyword")]
    pub not_keyword: Option<String>,
    #[schemars(description = "Only return emails before this date (ISO datetime)")]
    pub before: Option<String>,
    #[schemars(description = "Only return emails after this date (ISO datetime)")]
    pub after: Option<String>,
    #[schemars(description = "All Emails in the same Thread must have the given keyword")]
    #[serde(rename = "allInThreadHaveKeyword")]
    pub all_in_thread_have_keyword: Option<String>,
    #[schemars(description = "At least one Email in the same Thread must have the given keyword")]
    #[serde(rename = "someInThreadHaveKeyword")]
    pub some_in_thread_have_keyword: Option<String>,
    #[schemars(description = "Search within the body text of the email")]
    pub body: Option<String>,
    #[serde(default = "default_search_limit")]
    #[schemars(
        default = "default_search_limit",
        range(min = 1, max = 100),
        description = "Maximum number of emails to return (1-100, default: 50)"
    )]
    pub limit: u32,
    #[serde(default)]
    #[schemars(
        default,
        range(min = 0),
        description = "Starting position for pagination (default: 0)"
    )]
    pub position: u32,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
struct GetMailboxesArgs {
    #[schemars(description = "Parent mailbox ID to filter by")]
    pub parent_id: Option<String>,
    #[serde(default = "default_mailbox_limit")]
    #[schemars(
        default = "default_mailbox_limit",
        range(min = 1, max = 200),
        description = "Maximum number of mailboxes to return"
    )]
    pub limit: u32,
    #[serde(default)]
    #[schemars(
        default,
        range(min = 0),
        description = "Starting position for pagination"
    )]
    pub position: u32,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
struct GetEmailsArgs {
    #[schemars(description = "Array of email IDs to retrieve")]
    pub ids: Vec<String>,
    #[schemars(description = "Specific email properties to return (default: all)")]
    pub properties: Option<Vec<String>>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
struct GetThreadsArgs {
    #[schemars(description = "Array of thread IDs to retrieve")]
    pub ids: Vec<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
struct MarkEmailsArgs {
    #[schemars(description = "Array of email IDs to mark")]
    pub ids: Vec<String>,
    #[schemars(description = "Mark as read (true) or unread (false)")]
    pub seen: Option<bool>,
    #[schemars(description = "Mark as flagged (true) or unflagged (false)")]
    pub flagged: Option<bool>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
struct MoveEmailsArgs {
    #[schemars(description = "Array of email IDs to move")]
    pub ids: Vec<String>,
    #[schemars(description = "Target mailbox ID")]
    pub mailbox_id: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
struct DeleteEmailsArgs {
    #[schemars(description = "Array of email IDs to delete")]
    pub ids: Vec<String>,
}

fn default_search_limit() -> u32 {
    50
}

fn default_mailbox_limit() -> u32 {
    100
}

async fn handle_search_emails(
    client: Arc<JmapClient>,
    args: SearchEmailsArgs,
) -> Result<ToolResponse> {
    validate_limit("limit", args.limit, 1, 100)?;
    validate_datetime_opt("before", args.before.as_deref())?;
    validate_datetime_opt("after", args.after.as_deref())?;

    let filter = build_email_filter(&args);
    let sort = vec![Comparator {
        property: "receivedAt".to_string(),
        is_ascending: false,
    }];

    let query = client
        .email_query(filter, args.limit, args.position, sort)
        .await?;

    let ids_len = query.ids.len() as u32;
    let has_more = query
        .total
        .map(|total| query.position + ids_len < total)
        .unwrap_or_else(|| ids_len == args.limit);

    let payload = json!({
        "ids": query.ids,
        "total": query.total,
        "position": query.position,
        "queryState": query.query_state,
        "canCalculateChanges": query.can_calculate_changes,
        "hasMore": has_more,
    });

    Ok(ToolResponse::json(payload))
}

async fn handle_get_mailboxes(
    client: Arc<JmapClient>,
    args: GetMailboxesArgs,
) -> Result<ToolResponse> {
    validate_limit("limit", args.limit, 1, 200)?;

    let filter = args.parent_id.map(|parent_id| {
        let mut condition = MailboxFilterCondition::default();
        condition.parent_id = Some(parent_id);
        condition
    });

    let sort = vec![Comparator {
        property: "sortOrder".to_string(),
        is_ascending: true,
    }];

    let query = client
        .mailbox_query(filter, args.limit, args.position, sort)
        .await?;

    let (mailboxes_list, not_found) = if query.ids.is_empty() {
        (Vec::<Value>::new(), Vec::<String>::new())
    } else {
        let get = client.mailbox_get(query.ids.clone()).await?;
        (get.list, get.not_found)
    };

    let ids_len = query.ids.len() as u32;
    let has_more = query
        .total
        .map(|total| query.position + ids_len < total)
        .unwrap_or_else(|| ids_len == args.limit);

    let payload = json!({
        "mailboxes": mailboxes_list,
        "notFound": not_found,
        "total": query.total,
        "position": query.position,
        "hasMore": has_more,
    });

    Ok(ToolResponse::json(payload))
}

async fn handle_get_emails(client: Arc<JmapClient>, args: GetEmailsArgs) -> Result<ToolResponse> {
    validate_ids("ids", &args.ids, 1, 50)?;

    let response = client
        .email_get(args.ids.clone(), args.properties.clone())
        .await?;

    let payload = json!({
        "emails": response.list,
        "notFound": response.not_found,
    });

    Ok(ToolResponse::json(payload))
}

async fn handle_get_threads(client: Arc<JmapClient>, args: GetThreadsArgs) -> Result<ToolResponse> {
    validate_ids("ids", &args.ids, 1, 20)?;

    let response = client.thread_get(args.ids.clone()).await?;

    let payload = json!({
        "threads": response.list,
        "notFound": response.not_found,
    });

    Ok(ToolResponse::json(payload))
}

async fn handle_mark_emails(client: Arc<JmapClient>, args: MarkEmailsArgs) -> Result<ToolResponse> {
    validate_ids("ids", &args.ids, 1, 100)?;

    if args.seen.is_none() && args.flagged.is_none() {
        return Err(AppError::tool(
            "At least one of 'seen' or 'flagged' must be provided",
        ));
    }

    let mut update = Map::new();

    for id in args.ids {
        let mut keywords = Map::new();
        if let Some(seen) = args.seen {
            keywords.insert("$seen".to_string(), Value::Bool(seen));
        }
        if let Some(flagged) = args.flagged {
            keywords.insert("$flagged".to_string(), Value::Bool(flagged));
        }

        let mut email = Map::new();
        email.insert("keywords".to_string(), Value::Object(keywords));
        update.insert(id, Value::Object(email));
    }

    let result = client.email_set(None, Some(update), None, None).await?;

    let payload = json!({
        "updated": result.updated,
        "notUpdated": result.not_updated,
    });

    Ok(ToolResponse::json(payload))
}

async fn handle_move_emails(client: Arc<JmapClient>, args: MoveEmailsArgs) -> Result<ToolResponse> {
    validate_ids("ids", &args.ids, 1, 100)?;

    let mut update = Map::new();

    for id in args.ids {
        let mut mailbox_ids = Map::new();
        mailbox_ids.insert(args.mailbox_id.clone(), Value::Bool(true));

        let mut email = Map::new();
        email.insert("mailboxIds".to_string(), Value::Object(mailbox_ids));
        update.insert(id, Value::Object(email));
    }

    let result = client.email_set(None, Some(update), None, None).await?;

    let payload = json!({
        "updated": result.updated,
        "notUpdated": result.not_updated,
    });

    Ok(ToolResponse::json(payload))
}

async fn handle_delete_emails(
    client: Arc<JmapClient>,
    args: DeleteEmailsArgs,
) -> Result<ToolResponse> {
    validate_ids("ids", &args.ids, 1, 100)?;

    let result = client.email_set(None, None, Some(args.ids), None).await?;

    let payload = json!({
        "destroyed": result.destroyed,
        "notDestroyed": result.not_destroyed,
    });

    Ok(ToolResponse::json(payload))
}

fn build_email_filter(args: &SearchEmailsArgs) -> Option<EmailFilterCondition> {
    let mut filter = EmailFilterCondition::default();
    let mut has_condition = false;

    if let Some(value) = args.query.clone() {
        filter.text = Some(value);
        has_condition = true;
    }
    if let Some(value) = args.from.clone() {
        filter.from = Some(value);
        has_condition = true;
    }
    if let Some(value) = args.to.clone() {
        filter.to = Some(value);
        has_condition = true;
    }
    if let Some(value) = args.subject.clone() {
        filter.subject = Some(value);
        has_condition = true;
    }
    if let Some(value) = args.in_mailbox.clone() {
        filter.in_mailbox = Some(value);
        has_condition = true;
    }
    if let Some(value) = args.has_keyword.clone() {
        filter.has_keyword = Some(value);
        has_condition = true;
    }
    if let Some(value) = args.not_keyword.clone() {
        filter.not_keyword = Some(value);
        has_condition = true;
    }
    if let Some(value) = args.before.clone() {
        filter.before = Some(value);
        has_condition = true;
    }
    if let Some(value) = args.after.clone() {
        filter.after = Some(value);
        has_condition = true;
    }
    if let Some(value) = args.all_in_thread_have_keyword.clone() {
        filter.all_in_thread_have_keyword = Some(value);
        has_condition = true;
    }
    if let Some(value) = args.some_in_thread_have_keyword.clone() {
        filter.some_in_thread_have_keyword = Some(value);
        has_condition = true;
    }
    if let Some(value) = args.body.clone() {
        filter.body = Some(value);
        has_condition = true;
    }

    if has_condition { Some(filter) } else { None }
}

fn validate_limit(field: &str, value: u32, min: u32, max: u32) -> Result<()> {
    if value < min || value > max {
        return Err(AppError::tool(format!(
            "{field} must be between {min} and {max}"
        )));
    }
    Ok(())
}

fn validate_ids(field: &str, ids: &[String], min: usize, max: usize) -> Result<()> {
    if ids.len() < min || ids.len() > max {
        return Err(AppError::tool(format!(
            "{field} must contain between {min} and {max} IDs"
        )));
    }
    Ok(())
}

fn validate_datetime_opt(field: &str, value: Option<&str>) -> Result<()> {
    if let Some(raw) = value {
        OffsetDateTime::parse(raw, &Rfc3339)
            .map_err(|_| AppError::tool(format!("{field} must be a valid RFC 3339 datetime")))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn build_email_filter_sets_all_fields() {
        let args = SearchEmailsArgs {
            query: Some("hello".into()),
            from: Some("alice@example.com".into()),
            to: Some("bob@example.com".into()),
            subject: Some("Greetings".into()),
            in_mailbox: Some("mailbox123".into()),
            has_keyword: Some("$seen".into()),
            not_keyword: Some("$draft".into()),
            before: Some("2024-01-01T00:00:00Z".into()),
            after: Some("2023-12-01T00:00:00Z".into()),
            all_in_thread_have_keyword: Some("$flagged".into()),
            some_in_thread_have_keyword: Some("$important".into()),
            body: Some("body".into()),
            limit: 10,
            position: 0,
        };

        let filter = build_email_filter(&args).expect("filter expected");
        assert_eq!(filter.text.as_deref(), Some("hello"));
        assert_eq!(filter.from.as_deref(), Some("alice@example.com"));
        assert_eq!(filter.to.as_deref(), Some("bob@example.com"));
        assert_eq!(filter.subject.as_deref(), Some("Greetings"));
        assert_eq!(filter.in_mailbox.as_deref(), Some("mailbox123"));
        assert_eq!(filter.has_keyword.as_deref(), Some("$seen"));
        assert_eq!(filter.not_keyword.as_deref(), Some("$draft"));
        assert_eq!(filter.before.as_deref(), Some("2024-01-01T00:00:00Z"));
        assert_eq!(filter.after.as_deref(), Some("2023-12-01T00:00:00Z"));
        assert_eq!(
            filter.all_in_thread_have_keyword.as_deref(),
            Some("$flagged")
        );
        assert_eq!(
            filter.some_in_thread_have_keyword.as_deref(),
            Some("$important")
        );
        assert_eq!(filter.body.as_deref(), Some("body"));
    }

    #[test]
    fn build_email_filter_none_when_no_fields() {
        let args = SearchEmailsArgs {
            query: None,
            from: None,
            to: None,
            subject: None,
            in_mailbox: None,
            has_keyword: None,
            not_keyword: None,
            before: None,
            after: None,
            all_in_thread_have_keyword: None,
            some_in_thread_have_keyword: None,
            body: None,
            limit: 50,
            position: 0,
        };

        assert!(build_email_filter(&args).is_none());
    }

    #[test]
    fn validate_limit_rejects_out_of_range() {
        assert!(validate_limit("limit", 0, 1, 10).is_err());
        assert!(validate_limit("limit", 11, 1, 10).is_err());
        assert!(validate_limit("limit", 5, 1, 10).is_ok());
    }

    #[test]
    fn validate_datetime_opt_rejects_invalid() {
        assert!(validate_datetime_opt("before", Some("not-a-date")).is_err());
        assert!(validate_datetime_opt("before", Some("2024-01-01T00:00:00Z")).is_ok());
        assert!(validate_datetime_opt("before", None).is_ok());
    }
}
