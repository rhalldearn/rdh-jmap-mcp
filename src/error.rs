use thiserror::Error;

pub type Result<T> = std::result::Result<T, AppError>;

#[derive(Debug, Error)]
pub enum AppError {
    #[error("configuration error: {0}")]
    Config(String),
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("serialization error: {0}")]
    Serde(#[from] serde_json::Error),
    #[error("http error: {0}")]
    Http(#[from] reqwest::Error),
    #[error("JMAP error: {0}")]
    Jmap(String),
    #[error("tool error: {0}")]
    Tool(String),
    #[error("unexpected error: {0}")]
    Other(String),
}

impl AppError {
    pub fn tool<S: Into<String>>(message: S) -> Self {
        Self::Tool(message.into())
    }

    pub fn config<S: Into<String>>(message: S) -> Self {
        Self::Config(message.into())
    }

    pub fn jmap<S: Into<String>>(message: S) -> Self {
        Self::Jmap(message.into())
    }
}
