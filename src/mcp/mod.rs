use std::collections::HashMap;
use std::sync::Arc;
use std::time::Instant;

use futures::FutureExt;
use futures::future::BoxFuture;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use tokio::io::{self, AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::sync::Mutex;
use tracing::Instrument;

use crate::error::{AppError, Result};

const JSONRPC_VERSION: &str = "2.0";

type ToolHandler = Arc<dyn Fn(Value) -> BoxFuture<'static, Result<ToolResponse>> + Send + Sync>;

pub struct Tool {
    info: ToolInfo,
    handler: ToolHandler,
}

impl Tool {
    pub fn new<TArgs, F, Fut>(name: &str, description: &str, handler_fn: F) -> Self
    where
        TArgs: for<'de> Deserialize<'de> + JsonSchema + Send + 'static,
        F: Fn(TArgs) -> Fut + Send + Sync + 'static,
        Fut: std::future::Future<Output = Result<ToolResponse>> + Send + 'static,
    {
        let schema = schemars::schema_for!(TArgs);
        let schema_value =
            serde_json::to_value(schema).expect("schema serialization should never fail");

        let handler_fn = Arc::new(handler_fn);
        let handler: ToolHandler = Arc::new(move |arguments: Value| {
            let handler_fn = Arc::clone(&handler_fn);
            async move {
                let args: TArgs = serde_json::from_value(arguments)
                    .map_err(|err| AppError::tool(format!("invalid arguments: {err}")))?;
                handler_fn(args).await
            }
            .boxed()
        });

        Self {
            info: ToolInfo {
                name: name.to_string(),
                description: description.to_string(),
                input_schema: schema_value,
            },
            handler,
        }
    }

    pub async fn invoke(&self, arguments: Value) -> Result<ToolResponse> {
        (self.handler)(arguments).await
    }

    pub fn info(&self) -> &ToolInfo {
        &self.info
    }
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolInfo {
    pub name: String,
    pub description: String,
    #[serde(rename = "inputSchema")]
    pub input_schema: Value,
}

#[derive(Debug, Clone, Serialize)]
pub struct ToolResponse {
    pub content: Vec<ToolContent>,
}

impl ToolResponse {
    #[allow(dead_code)]
    pub fn text(message: impl Into<String>) -> Self {
        Self {
            content: vec![ToolContent {
                kind: "text".to_string(),
                text: Some(message.into()),
                json: None,
            }],
        }
    }

    pub fn json(value: Value) -> Self {
        Self {
            content: vec![ToolContent {
                kind: "json".to_string(),
                text: None,
                json: Some(value),
            }],
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct ToolContent {
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub json: Option<Value>,
}

pub struct McpServer {
    name: String,
    version: String,
    instructions: String,
    capabilities: Value,
    tools: HashMap<String, Arc<Tool>>,
}

impl McpServer {
    pub fn new(
        name: impl Into<String>,
        version: impl Into<String>,
        instructions: impl Into<String>,
    ) -> Self {
        Self {
            name: name.into(),
            version: version.into(),
            instructions: instructions.into(),
            capabilities: json!({ "tools": {} }),
            tools: HashMap::new(),
        }
    }

    pub fn add_tool(&mut self, tool: Tool) {
        self.tools.insert(tool.info.name.clone(), Arc::new(tool));
    }

    pub fn tools(&self) -> impl Iterator<Item = &Arc<Tool>> {
        self.tools.values()
    }

    pub async fn run(self) -> Result<()> {
        let mut reader = BufReader::new(io::stdin());
        let writer = Arc::new(Mutex::new(io::stdout()));

        loop {
            let maybe_value = read_message(&mut reader).await?;
            let value = match maybe_value {
                Some(value) => value,
                None => break,
            };

            let request: RpcRequest = match serde_json::from_value(value) {
                Ok(req) => req,
                Err(err) => {
                    tracing::warn!("Failed to parse incoming request: {err}");
                    continue;
                }
            };

            let Some(method) = request.method.as_deref() else {
                continue;
            };

            match method {
                "initialize" => {
                    if let Some(id) = request.id {
                        let result = json!({
                            "server": {
                                "name": self.name,
                                "version": self.version,
                            },
                            "capabilities": self.capabilities,
                            "instructions": self.instructions,
                        });
                        let response = RpcResponse::result(id, result);
                        send_response(&writer, &response).await?;
                    }
                }
                "list_tools" => {
                    if let Some(id) = request.id {
                        let tools: Vec<_> = self.tools().map(|tool| tool.info().clone()).collect();
                        let result = json!({ "tools": tools });
                        let response = RpcResponse::result(id, result);
                        send_response(&writer, &response).await?;
                    }
                }
                "call_tool" => {
                    if let Some(id) = request.id {
                        let params: CallToolParams = match request.params {
                            Some(value) => match serde_json::from_value(value) {
                                Ok(params) => params,
                                Err(err) => {
                                    let response = RpcResponse::error(
                                        id,
                                        RpcError::new(
                                            -32602,
                                            "Invalid params",
                                            Some(json!({ "message": err.to_string() })),
                                        ),
                                    );
                                    send_response(&writer, &response).await?;
                                    continue;
                                }
                            },
                            None => {
                                let response = RpcResponse::error(
                                    id,
                                    RpcError::new(-32602, "Missing params", None),
                                );
                                send_response(&writer, &response).await?;
                                continue;
                            }
                        };

                        match self.tools.get(&params.name) {
                            Some(tool) => {
                                let tool = Arc::clone(tool);
                                let writer = Arc::clone(&writer);
                                let tool_name = params.name.clone();
                                let arguments = params.arguments;
                                let response_id = id.clone();

                                tokio::spawn(async move {
                                    let span = tracing::info_span!("tool_call", tool = %tool_name);
                                    async move {
                                        let start = Instant::now();
                                        let call_result = tool.invoke(arguments).await;
                                        let elapsed = start.elapsed();
                                        let duration_ms = elapsed.as_millis() as u64;

                                        let (response, status) = match call_result {
                                            Ok(result) => {
                                                let payload = serde_json::to_value(result).expect(
                                                    "ToolResponse serialization should not fail",
                                                );
                                                (
                                                    RpcResponse::result(
                                                        response_id.clone(),
                                                        payload,
                                                    ),
                                                    "ok",
                                                )
                                            }
                                            Err(err) => (
                                                RpcResponse::error(
                                                    response_id.clone(),
                                                    RpcError::new(
                                                        -32001,
                                                        "Tool execution failed",
                                                        Some(json!({ "message": err.to_string() })),
                                                    ),
                                                ),
                                                "error",
                                            ),
                                        };

                                        tracing::info!(
                                            tool = %tool_name,
                                            status,
                                            duration_ms,
                                            "tool call completed"
                                        );

                                        if let Err(err) = send_response(&writer, &response).await {
                                            tracing::error!(
                                                tool = %tool_name,
                                                error = %err,
                                                "failed to send tool response"
                                            );
                                        }
                                    }
                                    .instrument(span)
                                    .await;
                                });
                            }
                            None => {
                                let response = RpcResponse::error(
                                    id,
                                    RpcError::new(
                                        -32601,
                                        format!("Tool '{}' not found", params.name),
                                        None,
                                    ),
                                );
                                send_response(&writer, &response).await?;
                            }
                        }
                    }
                }
                "ping" => {
                    if let Some(id) = request.id {
                        let response = RpcResponse::result(id, json!({ "ok": true }));
                        send_response(&writer, &response).await?;
                    }
                }
                "shutdown" => {
                    if let Some(id) = request.id {
                        let response = RpcResponse::result(id, Value::Null);
                        send_response(&writer, &response).await?;
                    }
                    break;
                }
                _ => {
                    if let Some(id) = request.id {
                        let response = RpcResponse::error(
                            id,
                            RpcError::new(-32601, format!("Method '{method}' not found"), None),
                        );
                        send_response(&writer, &response).await?;
                    }
                }
            }
        }

        Ok(())
    }
}

#[derive(Debug, Deserialize)]
struct RpcRequest {
    #[allow(dead_code)]
    jsonrpc: Option<String>,
    id: Option<Value>,
    method: Option<String>,
    params: Option<Value>,
}

#[derive(Debug, Serialize)]
struct RpcResponse {
    jsonrpc: &'static str,
    id: Value,
    #[serde(skip_serializing_if = "Option::is_none")]
    result: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<RpcError>,
}

impl RpcResponse {
    fn result(id: Value, result: Value) -> Self {
        Self {
            jsonrpc: JSONRPC_VERSION,
            id,
            result: Some(result),
            error: None,
        }
    }

    fn error(id: Value, error: RpcError) -> Self {
        Self {
            jsonrpc: JSONRPC_VERSION,
            id,
            result: None,
            error: Some(error),
        }
    }
}

#[derive(Debug, Serialize)]
struct RpcError {
    code: i64,
    message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    data: Option<Value>,
}

impl RpcError {
    fn new(code: i64, message: impl Into<String>, data: Option<Value>) -> Self {
        Self {
            code,
            message: message.into(),
            data,
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CallToolParams {
    name: String,
    #[serde(default = "default_arguments")]
    arguments: Value,
}

fn default_arguments() -> Value {
    Value::Object(Map::new())
}

async fn read_message(reader: &mut BufReader<io::Stdin>) -> Result<Option<Value>> {
    let mut content_length: Option<usize> = None;
    let mut header = String::new();

    loop {
        header.clear();
        let bytes_read = reader.read_line(&mut header).await?;
        if bytes_read == 0 {
            return Ok(None);
        }

        let line = header.trim();
        if line.is_empty() {
            break;
        }

        if let Some(value) = line.strip_prefix("Content-Length:") {
            let parsed = value
                .trim()
                .parse::<usize>()
                .map_err(|err| AppError::Other(format!("Invalid Content-Length header: {err}")))?;
            content_length = Some(parsed);
        }
    }

    let length = match content_length {
        Some(length) => length,
        None => return Err(AppError::Other("Missing Content-Length header".to_string())),
    };

    let mut buffer = vec![0u8; length];
    reader.read_exact(&mut buffer).await?;

    let value = serde_json::from_slice(&buffer)?;
    Ok(Some(value))
}

async fn send_response(writer: &Arc<Mutex<io::Stdout>>, response: &RpcResponse) -> Result<()> {
    let mut guard = writer.lock().await;
    send_message(&mut *guard, response).await
}

async fn send_message(writer: &mut io::Stdout, response: &RpcResponse) -> Result<()> {
    let payload = serde_json::to_vec(response)?;
    let header = format!("Content-Length: {}\r\n\r\n", payload.len());
    writer.write_all(header.as_bytes()).await?;
    writer.write_all(&payload).await?;
    writer.flush().await?;
    Ok(())
}
