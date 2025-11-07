use std::env;

use crate::error::{AppError, Result};

#[derive(Debug, Clone)]
pub struct AppConfig {
    pub session_url: String,
    pub bearer_token: String,
    pub account_id: Option<String>,
}

impl AppConfig {
    pub fn from_env() -> Result<Self> {
        let session_url = env::var("JMAP_SESSION_URL")
            .map_err(|_| AppError::config("JMAP_SESSION_URL environment variable is required"))?;

        let bearer_token = env::var("JMAP_BEARER_TOKEN")
            .map_err(|_| AppError::config("JMAP_BEARER_TOKEN environment variable is required"))?;

        let account_id = env::var("JMAP_ACCOUNT_ID").ok();

        Ok(Self {
            session_url,
            bearer_token,
            account_id,
        })
    }
}
