use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use reqwest::Client;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use tokio::sync::RwLock;

use crate::config::AppConfig;
use crate::error::{AppError, Result};

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Session {
    pub capabilities: HashMap<String, Value>,
    pub accounts: HashMap<String, Account>,
    #[serde(default)]
    pub primary_accounts: HashMap<String, String>,
    pub api_url: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Account {
    #[serde(default)]
    pub is_read_only: bool,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QueryResponse {
    pub query_state: String,
    pub can_calculate_changes: bool,
    pub ids: Vec<String>,
    pub position: u32,
    #[serde(default)]
    pub total: Option<u32>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GetResponse {
    pub list: Vec<Value>,
    #[serde(default)]
    pub not_found: Vec<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SetResponse {
    #[serde(default)]
    pub created: Option<Map<String, Value>>,
    #[serde(default)]
    pub updated: Option<Map<String, Value>>,
    #[serde(default)]
    pub not_updated: Option<Map<String, Value>>,
    #[serde(default)]
    pub destroyed: Option<Vec<String>>,
    #[serde(default)]
    pub not_destroyed: Option<Map<String, Value>>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SubmissionSetResponse {
    #[serde(default)]
    pub created: Option<Map<String, Value>>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct IdentityGetResponse {
    pub list: Vec<IdentityObject>,
    #[serde(default)]
    pub not_found: Vec<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct IdentityObject {
    pub id: String,
    pub name: Option<String>,
    pub email: Option<String>,
}

#[derive(Debug, Clone)]
pub struct IdentityInfo {
    pub name: Option<String>,
    pub email: String,
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EmailFilterCondition {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub to: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub subject: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub in_mailbox: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub has_keyword: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub not_keyword: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub before: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub after: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub all_in_thread_have_keyword: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub some_in_thread_have_keyword: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub body: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MailboxFilterCondition {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent_id: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Comparator {
    pub property: String,
    #[serde(default, skip_serializing_if = "is_false")]
    pub is_ascending: bool,
}

fn is_false(value: &bool) -> bool {
    !*value
}

#[derive(Clone)]
pub struct JmapClient {
    http: Client,
    session: Session,
    bearer_token: String,
    account_id: String,
    using: Vec<String>,
    submission_supported: bool,
    is_read_only: bool,
    identity_cache: Arc<RwLock<HashMap<String, IdentityInfo>>>,
}

impl JmapClient {
    pub async fn initialize(config: &AppConfig) -> Result<Self> {
        let http = Client::builder()
            .user_agent("rdh-jmap-mcp/0.1.0")
            .connect_timeout(Duration::from_secs(10))
            .timeout(Duration::from_secs(30))
            .build()
            .map_err(|err| AppError::Other(format!("failed to build HTTP client: {err}")))?;

        let session: Session = http
            .get(&config.session_url)
            .bearer_auth(&config.bearer_token)
            .send()
            .await
            .map_err(|err| AppError::Other(format!("failed to fetch JMAP session: {err}")))?
            .error_for_status()
            .map_err(|err| {
                AppError::Other(format!(
                    "JMAP session endpoint returned an error status: {err}"
                ))
            })?
            .json()
            .await
            .map_err(|err| {
                AppError::Other(format!(
                    "failed to deserialize JMAP session response: {err}"
                ))
            })?;

        let account_id = match &config.account_id {
            Some(id) => id.clone(),
            None => session
                .primary_accounts
                .get("urn:ietf:params:jmap:mail")
                .cloned()
                .ok_or_else(|| {
                    AppError::config(
                        "Unable to determine primary account for urn:ietf:params:jmap:mail",
                    )
                })?,
        };

        let account = session.accounts.get(&account_id).ok_or_else(|| {
            AppError::config(format!("Account {account_id} not found in JMAP session"))
        })?;
        let is_read_only = account.is_read_only;

        let submission_supported = session
            .capabilities
            .contains_key("urn:ietf:params:jmap:submission");

        let mut using: Vec<String> = session.capabilities.keys().cloned().collect();
        if !using.iter().any(|cap| cap == "urn:ietf:params:jmap:core") {
            using.push("urn:ietf:params:jmap:core".to_string());
        }

        Ok(Self {
            http,
            session,
            bearer_token: config.bearer_token.clone(),
            account_id,
            using,
            submission_supported,
            is_read_only,
            identity_cache: Arc::new(RwLock::new(HashMap::new())),
        })
    }

    pub fn account_id(&self) -> &str {
        &self.account_id
    }

    pub async fn identity_info(&self, identity_id: &str) -> Result<IdentityInfo> {
        {
            let cache = self.identity_cache.read().await;
            if let Some(info) = cache.get(identity_id) {
                return Ok(info.clone());
            }
        }

        let args = json!({
            "accountId": self.account_id,
            "ids": [identity_id],
            "properties": ["id", "name", "email", "replyTo"],
        });

        let response: IdentityGetResponse = self.call("Identity/get", args).await?;

        if response.not_found.iter().any(|id| id == identity_id) {
            return Err(AppError::tool(format!(
                "Identity '{identity_id}' not found"
            )));
        }

        let identity = response
            .list
            .into_iter()
            .find(|identity| identity.id == identity_id)
            .ok_or_else(|| AppError::tool(format!("Identity '{identity_id}' not found")))?;

        let email = identity.email.ok_or_else(|| {
            AppError::tool(format!(
                "Identity '{identity_id}' is missing an email address"
            ))
        })?;

        let info = IdentityInfo {
            name: identity.name,
            email,
        };

        let mut cache = self.identity_cache.write().await;
        cache.insert(identity_id.to_string(), info.clone());

        Ok(info)
    }

    pub fn is_read_only(&self) -> bool {
        self.is_read_only
    }

    pub fn submission_supported(&self) -> bool {
        self.submission_supported && !self.is_read_only
    }

    pub async fn email_query(
        &self,
        filter: Option<EmailFilterCondition>,
        limit: u32,
        position: u32,
        sort: Vec<Comparator>,
    ) -> Result<QueryResponse> {
        let args = json!({
            "accountId": self.account_id,
            "filter": filter,
            "limit": limit,
            "position": position,
            "sort": sort,
        });

        self.call("Email/query", args).await
    }

    pub async fn mailbox_query(
        &self,
        filter: Option<MailboxFilterCondition>,
        limit: u32,
        position: u32,
        sort: Vec<Comparator>,
    ) -> Result<QueryResponse> {
        let args = json!({
            "accountId": self.account_id,
            "filter": filter,
            "limit": limit,
            "position": position,
            "sort": sort,
        });

        self.call("Mailbox/query", args).await
    }

    pub async fn mailbox_get(&self, ids: Vec<String>) -> Result<GetResponse> {
        let args = json!({
            "accountId": self.account_id,
            "ids": ids,
        });

        self.call("Mailbox/get", args).await
    }

    pub async fn email_get(
        &self,
        ids: Vec<String>,
        properties: Option<Vec<String>>,
    ) -> Result<GetResponse> {
        let args = json!({
            "accountId": self.account_id,
            "ids": ids,
            "properties": properties,
        });

        self.call("Email/get", args).await
    }

    pub async fn thread_get(&self, ids: Vec<String>) -> Result<GetResponse> {
        let args = json!({
            "accountId": self.account_id,
            "ids": ids,
        });

        self.call("Thread/get", args).await
    }

    pub async fn email_set(
        &self,
        create: Option<Map<String, Value>>,
        update: Option<Map<String, Value>>,
        destroy: Option<Vec<String>>,
        on_success_update_email: Option<Map<String, Value>>,
    ) -> Result<SetResponse> {
        let args = json!({
            "accountId": self.account_id,
            "create": create,
            "update": update,
            "destroy": destroy,
            "onSuccessUpdateEmail": on_success_update_email,
        });

        self.call("Email/set", args).await
    }

    pub async fn email_submission_set(
        &self,
        create: Option<Map<String, Value>>,
    ) -> Result<SubmissionSetResponse> {
        let args = json!({
            "accountId": self.account_id,
            "create": create,
        });

        self.call("EmailSubmission/set", args).await
    }

    async fn call<T>(&self, method: &str, arguments: Value) -> Result<T>
    where
        T: for<'de> Deserialize<'de>,
    {
        let call_id = "c1";
        let request = json!({
            "using": self.using,
            "methodCalls": [
                [method, arguments, call_id]
            ]
        });

        let response = self
            .http
            .post(&self.session.api_url)
            .bearer_auth(&self.bearer_token)
            .json(&request)
            .send()
            .await
            .map_err(|err| AppError::Other(format!("failed to send JMAP request: {err}")))?
            .error_for_status()
            .map_err(|err| {
                AppError::Other(format!("JMAP method call returned an error status: {err}"))
            })?;

        let envelope: MethodResponseEnvelope = response.json().await.map_err(|err| {
            AppError::Other(format!("failed to parse JMAP method response: {err}"))
        })?;

        for MethodResponse(name, value, id) in envelope.method_responses {
            if id == call_id {
                if name == "error" {
                    let description = value
                        .get("description")
                        .and_then(Value::as_str)
                        .unwrap_or("Unknown JMAP error");
                    let error_type = value
                        .get("type")
                        .and_then(Value::as_str)
                        .unwrap_or("unknownError");
                    return Err(AppError::jmap(format!("{error_type}: {description}")));
                }

                let typed: T = serde_json::from_value(value).map_err(|err| {
                    AppError::Other(format!(
                        "failed to deserialize JMAP method response payload: {err}"
                    ))
                })?;
                return Ok(typed);
            }
        }

        Err(AppError::jmap(format!(
            "No response found for method {method}"
        )))
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct MethodResponseEnvelope {
    #[serde(rename = "methodResponses")]
    method_responses: Vec<MethodResponse>,
}

#[derive(Debug, Deserialize)]
struct MethodResponse(String, Value, String);
