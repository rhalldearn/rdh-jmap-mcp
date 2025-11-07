use std::sync::Arc;

use schemars::JsonSchema;
use serde::{Deserialize, Deserializer};
use serde_json::{Map, Value, json};

use crate::error::{AppError, Result};
use crate::jmap::{IdentityInfo, JmapClient, SetResponse, SubmissionSetResponse};
use crate::mcp::{McpServer, Tool, ToolResponse};

const SEND_DESCRIPTION: &str = "Send a new email. Requires either textBody or htmlBody (or both).";
const REPLY_DESCRIPTION: &str =
    "Reply to an existing email. Can reply to sender only or reply to all recipients.";

pub fn register_submission_tools(server: &mut McpServer, jmap: Arc<JmapClient>) {
    {
        let client = Arc::clone(&jmap);
        server.add_tool(Tool::new(
            "send_email",
            SEND_DESCRIPTION,
            move |args: SendEmailArgs| {
                let client = Arc::clone(&client);
                async move { handle_send_email(client, args).await }
            },
        ));
    }

    {
        let client = Arc::clone(&jmap);
        server.add_tool(Tool::new(
            "reply_to_email",
            REPLY_DESCRIPTION,
            move |args: ReplyToEmailArgs| {
                let client = Arc::clone(&client);
                async move { handle_reply_to_email(client, args).await }
            },
        ));
    }
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
struct Recipient {
    #[schemars(description = "Display name of the recipient")]
    pub name: Option<String>,
    #[schemars(description = "Email address of the recipient")]
    pub email: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
struct SendEmailArgs {
    #[schemars(description = "Recipients")]
    pub to: Vec<Recipient>,
    #[schemars(description = "CC recipients")]
    pub cc: Option<Vec<Recipient>>,
    #[schemars(description = "BCC recipients")]
    pub bcc: Option<Vec<Recipient>>,
    #[schemars(description = "Email subject")]
    pub subject: String,
    #[schemars(description = "Plain text body")]
    pub text_body: Option<String>,
    #[schemars(description = "HTML body")]
    pub html_body: Option<String>,
    #[schemars(description = "Identity to send from")]
    pub identity_id: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
struct ReplyToEmailArgs {
    #[schemars(description = "Email ID to reply to")]
    pub email_id: String,
    #[schemars(description = "Reply to all recipients")]
    pub reply_all: Option<bool>,
    #[schemars(description = "Reply subject (defaults to Re: original)")]
    pub subject: Option<String>,
    #[schemars(description = "Plain text body")]
    pub text_body: Option<String>,
    #[schemars(description = "HTML body")]
    pub html_body: Option<String>,
    #[schemars(description = "Identity to send from")]
    pub identity_id: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct EmailSummary {
    pub subject: Option<String>,
    pub from: Option<Vec<Recipient>>, // Reuse Recipient structure
    pub to: Option<Vec<Recipient>>,
    pub cc: Option<Vec<Recipient>>,
    pub reply_to: Option<Vec<Recipient>>,
    #[serde(default)]
    pub message_id: Option<String>,
    #[serde(default, deserialize_with = "deserialize_optional_string_array")]
    pub in_reply_to: Option<Vec<String>>,
    #[serde(default, deserialize_with = "deserialize_optional_string_array")]
    pub references: Option<Vec<String>>,
}

async fn handle_send_email(client: Arc<JmapClient>, args: SendEmailArgs) -> Result<ToolResponse> {
    if args.to.is_empty() {
        return Err(AppError::tool("at least one 'to' recipient is required"));
    }

    if args.text_body.is_none() && args.html_body.is_none() {
        return Err(AppError::tool(
            "Either textBody or htmlBody must be provided",
        ));
    }

    validate_recipients(&args.to)?;
    if let Some(ref cc) = args.cc {
        validate_recipients(cc)?;
    }
    if let Some(ref bcc) = args.bcc {
        validate_recipients(bcc)?;
    }

    let mut draft = Map::new();
    draft.insert("subject".to_string(), Value::String(args.subject.clone()));

    if let Some(identity_id) = &args.identity_id {
        let identity = client.identity_info(identity_id).await?;
        draft.insert(
            "from".to_string(),
            Value::Array(vec![recipient_from_identity(&identity)]),
        );
    }

    draft.insert(
        "to".to_string(),
        Value::Array(recipients_to_values(&args.to)),
    );

    if let Some(cc) = &args.cc {
        draft.insert("cc".to_string(), Value::Array(recipients_to_values(cc)));
    }

    if let Some(bcc) = &args.bcc {
        draft.insert("bcc".to_string(), Value::Array(recipients_to_values(bcc)));
    }

    draft.insert("keywords".to_string(), json!({ "$draft": true }));
    draft.insert("attachments".to_string(), Value::Array(Vec::new()));

    let mut body_values = Map::new();
    if let Some(text) = &args.text_body {
        body_values.insert("text".to_string(), build_body_value(text));
    }
    if let Some(html) = &args.html_body {
        body_values.insert("html".to_string(), build_body_value(html));
    }
    draft.insert("bodyValues".to_string(), Value::Object(body_values));

    let mut create = Map::new();
    create.insert("draft1".to_string(), Value::Object(draft));

    let email_set = client.email_set(Some(create), None, None, None).await?;

    let email_id = extract_created_id(&email_set, "draft1")?;

    let mut submission_create = Map::new();
    let mut submission = Map::new();
    submission.insert("emailId".to_string(), Value::String(email_id.clone()));
    if let Some(identity_id) = &args.identity_id {
        submission.insert("identityId".to_string(), Value::String(identity_id.clone()));
    }
    submission_create.insert("submission1".to_string(), Value::Object(submission));

    let submission_result = client.email_submission_set(Some(submission_create)).await?;

    let submission_id = extract_submission_id(&submission_result, "submission1");

    let payload = json!({
        "emailId": email_id,
        "submissionId": submission_id,
        "sent": submission_id.is_some(),
    });

    Ok(ToolResponse::json(payload))
}

async fn handle_reply_to_email(
    client: Arc<JmapClient>,
    args: ReplyToEmailArgs,
) -> Result<ToolResponse> {
    if args.email_id.trim().is_empty() {
        return Err(AppError::tool("emailId is required"));
    }

    if args.text_body.is_none() && args.html_body.is_none() {
        return Err(AppError::tool(
            "Either textBody or htmlBody must be provided",
        ));
    }

    let properties = vec![
        "id".to_string(),
        "subject".to_string(),
        "from".to_string(),
        "to".to_string(),
        "cc".to_string(),
        "replyTo".to_string(),
        "inReplyTo".to_string(),
        "references".to_string(),
        "messageId".to_string(),
    ];

    let response = client
        .email_get(vec![args.email_id.clone()], Some(properties))
        .await?;

    if response.not_found.contains(&args.email_id) {
        return Err(AppError::tool("Original email not found"));
    }

    let original_value = response
        .list
        .into_iter()
        .next()
        .ok_or_else(|| AppError::tool("Original email not found"))?;

    let original: EmailSummary = serde_json::from_value(original_value)
        .map_err(|err| AppError::Other(format!("failed to parse original email: {err}")))?;

    let to = select_reply_to(&original);
    if to.is_empty() {
        return Err(AppError::tool(
            "Unable to determine reply recipient for the original email",
        ));
    }

    let mut cc: Vec<Recipient> = Vec::new();
    if args.reply_all.unwrap_or(false) {
        if let Some(recipients) = original.to {
            cc.extend(recipients);
        }
        if let Some(recipients) = original.cc {
            cc.extend(recipients);
        }
    }

    let subject = args.subject.unwrap_or_else(|| match original.subject {
        Some(ref value) if value.starts_with("Re: ") => value.clone(),
        Some(value) => format!("Re: {value}"),
        None => "Re:".to_string(),
    });

    let mut draft = Map::new();
    draft.insert("subject".to_string(), Value::String(subject));
    if let Some(identity_id) = &args.identity_id {
        let identity = client.identity_info(identity_id).await?;
        draft.insert(
            "from".to_string(),
            Value::Array(vec![recipient_from_identity(&identity)]),
        );
    }

    draft.insert("to".to_string(), Value::Array(recipients_to_values(&to)));
    if !cc.is_empty() {
        draft.insert("cc".to_string(), Value::Array(recipients_to_values(&cc)));
    }

    draft.insert("keywords".to_string(), json!({ "$draft": true }));
    draft.insert("attachments".to_string(), Value::Array(Vec::new()));
    let mut references = original.references.unwrap_or_default();

    if let Some(message_id) = original.message_id.clone() {
        if !references.contains(&message_id) {
            references.push(message_id.clone());
        }
        draft.insert(
            "inReplyTo".to_string(),
            Value::Array(vec![Value::String(message_id)]),
        );
    } else if let Some(in_reply_to) = &original.in_reply_to {
        if !in_reply_to.is_empty() {
            for id in in_reply_to {
                if !references.contains(id) {
                    references.push(id.clone());
                }
            }
            draft.insert(
                "inReplyTo".to_string(),
                Value::Array(in_reply_to.iter().cloned().map(Value::String).collect()),
            );
        }
    }
    draft.insert(
        "references".to_string(),
        Value::Array(references.into_iter().map(Value::String).collect()),
    );

    let mut body_values = Map::new();
    if let Some(text) = &args.text_body {
        body_values.insert("text".to_string(), build_body_value(text));
    }
    if let Some(html) = &args.html_body {
        body_values.insert("html".to_string(), build_body_value(html));
    }
    draft.insert("bodyValues".to_string(), Value::Object(body_values));

    let mut create = Map::new();
    create.insert("reply1".to_string(), Value::Object(draft));

    let email_set = client.email_set(Some(create), None, None, None).await?;

    let email_id = extract_created_id(&email_set, "reply1")?;

    let mut submission_create = Map::new();
    let mut submission = Map::new();
    submission.insert("emailId".to_string(), Value::String(email_id.clone()));
    if let Some(identity_id) = &args.identity_id {
        submission.insert("identityId".to_string(), Value::String(identity_id.clone()));
    }
    submission_create.insert("submission1".to_string(), Value::Object(submission));

    let submission_result = client.email_submission_set(Some(submission_create)).await?;

    let submission_id = extract_submission_id(&submission_result, "submission1");

    let payload = json!({
        "emailId": email_id,
        "submissionId": submission_id,
        "sent": submission_id.is_some(),
        "replyAll": args.reply_all.unwrap_or(false),
    });

    Ok(ToolResponse::json(payload))
}

fn build_body_value(content: &str) -> Value {
    let mut map = Map::new();
    map.insert("value".to_string(), Value::String(content.to_string()));
    map.insert("isTruncated".to_string(), Value::Bool(false));
    map.insert("isEncodingProblem".to_string(), Value::Bool(false));
    Value::Object(map)
}

fn recipient_to_value(recipient: &Recipient) -> Value {
    let mut map = Map::new();
    if let Some(name) = &recipient.name {
        map.insert("name".to_string(), Value::String(name.clone()));
    }
    map.insert("email".to_string(), Value::String(recipient.email.clone()));
    Value::Object(map)
}

fn recipients_to_values(recipients: &[Recipient]) -> Vec<Value> {
    recipients.iter().map(recipient_to_value).collect()
}

fn recipient_from_identity(identity: &IdentityInfo) -> Value {
    recipient_to_value(&Recipient {
        name: identity.name.clone(),
        email: identity.email.clone(),
    })
}

fn validate_recipients(recipients: &[Recipient]) -> Result<()> {
    for recipient in recipients {
        if recipient.email.trim().is_empty() || !recipient.email.contains('@') {
            return Err(AppError::tool(format!(
                "Recipient email '{}' is not valid",
                recipient.email
            )));
        }
    }
    Ok(())
}

fn extract_created_id(response: &SetResponse, key: &str) -> Result<String> {
    response
        .created
        .as_ref()
        .and_then(|map| map.get(key))
        .and_then(|value| value.get("id"))
        .and_then(Value::as_str)
        .map(|id| id.to_string())
        .ok_or_else(|| AppError::tool(format!("Failed to create email draft '{key}'")))
}

fn extract_submission_id(response: &SubmissionSetResponse, key: &str) -> Option<String> {
    response
        .created
        .as_ref()
        .and_then(|map| map.get(key))
        .and_then(|value| value.get("id"))
        .and_then(Value::as_str)
        .map(|id| id.to_string())
}

fn select_reply_to(original: &EmailSummary) -> Vec<Recipient> {
    if let Some(reply_to) = &original.reply_to {
        if !reply_to.is_empty() {
            return reply_to.clone();
        }
    }
    original.from.clone().unwrap_or_else(|| Vec::new())
}

fn deserialize_optional_string_array<'de, D>(
    deserializer: D,
) -> std::result::Result<Option<Vec<String>>, D::Error>
where
    D: Deserializer<'de>,
{
    let value: Option<Value> = Option::deserialize(deserializer)?;
    match value {
        None => Ok(None),
        Some(Value::Array(items)) => {
            let mut result = Vec::with_capacity(items.len());
            for item in items {
                match item {
                    Value::String(s) => result.push(s),
                    other => {
                        return Err(serde::de::Error::custom(format!(
                            "expected string in references array, found {other}"
                        )));
                    }
                }
            }
            Ok(Some(result))
        }
        Some(Value::String(single)) => Ok(Some(vec![single])),
        Some(other) => Err(serde::de::Error::custom(format!(
            "expected string or array for references, found {other}"
        ))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde::Deserialize;
    use serde_json::json;

    fn recipient(name: &str, email: &str) -> Recipient {
        Recipient {
            name: Some(name.to_string()),
            email: email.to_string(),
        }
    }

    #[test]
    fn select_reply_to_prefers_explicit_reply_to() {
        let original = EmailSummary {
            subject: None,
            from: Some(vec![recipient("From", "from@example.com")]),
            to: None,
            cc: None,
            reply_to: Some(vec![recipient("Reply", "reply@example.com")]),
            message_id: Some("msg1".into()),
            in_reply_to: None,
            references: None,
        };

        let selected = select_reply_to(&original);
        assert_eq!(selected.len(), 1);
        assert_eq!(selected[0].email, "reply@example.com");
    }

    #[test]
    fn select_reply_to_falls_back_to_from() {
        let original = EmailSummary {
            subject: None,
            from: Some(vec![recipient("From", "from@example.com")]),
            to: None,
            cc: None,
            reply_to: None,
            message_id: Some("msg2".into()),
            in_reply_to: None,
            references: None,
        };

        let selected = select_reply_to(&original);
        assert_eq!(selected.len(), 1);
        assert_eq!(selected[0].email, "from@example.com");
    }

    #[test]
    fn deserialize_optional_string_array_handles_scalar_and_array() {
        #[derive(Deserialize)]
        struct Wrapper {
            #[serde(deserialize_with = "deserialize_optional_string_array")]
            value: Option<Vec<String>>,
        }

        let scalar: Wrapper = serde_json::from_value(json!({ "value": "a" })).unwrap();
        assert_eq!(scalar.value, Some(vec!["a".into()]));

        let array: Wrapper = serde_json::from_value(json!({ "value": ["b", "c"] })).unwrap();
        assert_eq!(array.value, Some(vec!["b".into(), "c".into()]));

        let none: Wrapper = serde_json::from_value(json!({ "value": null })).unwrap();
        assert!(none.value.is_none());
    }
}
