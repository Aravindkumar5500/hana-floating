use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::future::Future;
use std::pin::pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::task::{Poll, Waker};
use std::time::Duration;

/// Lightweight cancellation signal that supports lock-free status checks and waking pending futures.
#[derive(Default)]
pub struct CancelSignal {
    cancelled: AtomicBool,
    waker: Mutex<Option<Waker>>,
}

impl CancelSignal {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Acquire)
    }

    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Release);
        let waker = self.waker.lock().ok().and_then(|mut g| g.take());
        if let Some(w) = waker {
            w.wake();
        }
    }

    fn register_waker(&self, waker: &Waker) -> bool {
        let Ok(mut guard) = self.waker.lock() else {
            return !self.is_cancelled();
        };
        if self.cancelled.load(Ordering::Acquire) {
            return false;
        }
        if !guard.as_ref().is_some_and(|existing| existing.will_wake(waker)) {
            *guard = Some(waker.clone());
        }
        true
    }
}

async fn race_cancel<F, T>(fut: F, cancel: &CancelSignal) -> Result<T, LlmError>
where
    F: Future<Output = T>,
{
    let mut fut = pin!(fut);
    std::future::poll_fn(|cx| {
        if cancel.is_cancelled() || !cancel.register_waker(cx.waker()) {
            return Poll::Ready(Err(LlmError::Cancelled));
        }
        match fut.as_mut().poll(cx) {
            Poll::Ready(val) => Poll::Ready(Ok(val)),
            Poll::Pending => Poll::Pending,
        }
    })
    .await
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LlmProviderId {
    Ollama,
    Gemini,
    Groq,
    OpenRouter,
}

impl LlmProviderId {
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "ollama" => Some(Self::Ollama),
            "gemini" => Some(Self::Gemini),
            "groq" => Some(Self::Groq),
            "openrouter" => Some(Self::OpenRouter),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct LlmToolDefinition {
    pub name: String,
    pub description: String,
    pub parameters: Value,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct LlmToolCall {
    pub id: String,
    pub name: String,
    pub arguments: Value,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct LlmChatMessage {
    pub role: String,
    pub content: String,
    #[serde(default)]
    pub tool_calls: Vec<LlmToolCall>,
    pub tool_call_id: Option<String>,
    pub tool_name: Option<String>,
}

impl LlmChatMessage {
    pub fn text(role: &str, content: impl Into<String>) -> Self {
        Self {
            role: role.to_string(),
            content: content.into(),
            tool_calls: Vec::new(),
            tool_call_id: None,
            tool_name: None,
        }
    }

    pub fn tool_result(call_id: &str, name: &str, content: impl Into<String>) -> Self {
        Self {
            role: "tool".to_string(),
            content: content.into(),
            tool_calls: Vec::new(),
            tool_call_id: Some(call_id.to_string()),
            tool_name: Some(name.to_string()),
        }
    }
}

#[derive(Debug, Clone)]
pub struct LlmRequest {
    pub provider: LlmProviderId,
    pub model: String,
    pub base_url: Option<String>,
    pub api_key: Option<String>,
    pub system_prompt: String,
    pub messages: Vec<LlmChatMessage>,
    pub tools: Vec<LlmToolDefinition>,
    pub stream: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct LlmResponse {
    pub reply: String,
    pub tool_calls: Vec<LlmToolCall>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct LlmStreamChunk {
    pub delta: String,
    pub tool_calls: Vec<LlmToolCall>,
    pub done: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LlmError {
    Timeout,
    Connection,
    RateLimited,
    AuthMissing,
    MalformedResponse,
    HttpStatus(u16),
    Cancelled,
    Config(String),
}

impl LlmError {
    /// Generic, provider- and secret-free message safe for user-facing UI and stream errors.
    pub fn to_safe_user_message(&self) -> String {
        match self {
            LlmError::Timeout => "AI service timed out. Please try again.".into(),
            LlmError::Connection => "AI service unavailable.".into(),
            LlmError::RateLimited => "AI service is busy. Please try again shortly.".into(),
            LlmError::AuthMissing => "Connected AI credentials are not configured.".into(),
            LlmError::MalformedResponse => "AI service returned an unexpected response.".into(),
            LlmError::HttpStatus(code) => format!("AI service request failed (HTTP {code})."),
            LlmError::Cancelled => "Response interrupted.".into(),
            LlmError::Config(msg) => msg.clone(),
        }
    }
}

pub struct PreparedHttpRequest {
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: Value,
}

pub fn build_provider_request(req: &LlmRequest) -> Result<PreparedHttpRequest, LlmError> {
    match req.provider {
        LlmProviderId::Ollama => {
            let base = req
                .base_url
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| LlmError::Config("Local AI endpoint is invalid.".into()))?;
            let mut msgs = vec![json!({ "role": "system", "content": req.system_prompt })];
            for m in &req.messages {
                if m.role == "tool" {
                    msgs.push(json!({
                        "role": "tool",
                        "name": m.tool_name.as_deref().unwrap_or("tool"),
                        "content": m.content
                    }));
                } else if !m.tool_calls.is_empty() {
                    let calls: Vec<Value> = m
                        .tool_calls
                        .iter()
                        .map(|c| {
                            json!({
                                "type": "function",
                                "function": {
                                    "name": c.name,
                                    "arguments": c.arguments
                                }
                            })
                        })
                        .collect();
                    msgs.push(json!({
                        "role": "assistant",
                        "content": m.content,
                        "tool_calls": calls
                    }));
                } else {
                    msgs.push(json!({ "role": m.role, "content": m.content }));
                }
            }
            let mut body = json!({
                "model": req.model,
                "messages": msgs,
                "stream": req.stream
            });
            if !req.tools.is_empty() {
                let tools_json: Vec<Value> = req
                    .tools
                    .iter()
                    .map(|t| {
                        json!({
                            "type": "function",
                            "function": {
                                "name": t.name,
                                "description": t.description,
                                "parameters": t.parameters
                            }
                        })
                    })
                    .collect();
                body["tools"] = Value::Array(tools_json);
            }
            Ok(PreparedHttpRequest {
                url: format!("{}/api/chat", base.trim_end_matches('/')),
                headers: Vec::new(),
                body,
            })
        }
        LlmProviderId::Gemini => {
            let key = req
                .api_key
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or(LlmError::AuthMissing)?;
            let model = if req.model.trim().is_empty() {
                "gemini-2.0-flash"
            } else {
                req.model.trim()
            };
            let mut contents = Vec::new();
            for m in &req.messages {
                if m.role == "tool" {
                    let parsed_resp = serde_json::from_str::<Value>(&m.content)
                        .unwrap_or_else(|_| json!({ "result": m.content }));
                    contents.push(json!({
                        "role": "user",
                        "parts": [{
                            "functionResponse": {
                                "name": m.tool_name.as_deref().unwrap_or("tool"),
                                "response": parsed_resp
                            }
                        }]
                    }));
                } else if m.role == "assistant" && !m.tool_calls.is_empty() {
                    let mut parts: Vec<Value> = Vec::new();
                    if !m.content.is_empty() {
                        parts.push(json!({ "text": m.content }));
                    }
                    for call in &m.tool_calls {
                        parts.push(json!({
                            "functionCall": {
                                "name": call.name,
                                "args": call.arguments
                            }
                        }));
                    }
                    contents.push(json!({ "role": "model", "parts": parts }));
                } else {
                    let role = if m.role == "assistant" { "model" } else { "user" };
                    contents.push(json!({ "role": role, "parts": [{ "text": m.content }] }));
                }
            }
            let mut body = json!({
                "system_instruction": { "parts": [{ "text": req.system_prompt }] },
                "contents": contents
            });
            if !req.tools.is_empty() {
                let decls: Vec<Value> = req
                    .tools
                    .iter()
                    .map(|t| {
                        json!({
                            "name": t.name,
                            "description": t.description,
                            "parameters": t.parameters
                        })
                    })
                    .collect();
                body["tools"] = json!([{ "functionDeclarations": decls }]);
            }
            let url = if req.stream {
                format!("https://generativelanguage.googleapis.com/v1beta/models/{model}:streamGenerateContent?alt=sse")
            } else {
                format!("https://generativelanguage.googleapis.com/v1beta/models/{model}:generateContent")
            };
            Ok(PreparedHttpRequest {
                url,
                headers: vec![("x-goog-api-key".into(), key.to_string())],
                body,
            })
        }
        LlmProviderId::Groq | LlmProviderId::OpenRouter => {
            let key = req
                .api_key
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or(LlmError::AuthMissing)?;
            let url = if req.provider == LlmProviderId::Groq {
                "https://api.groq.com/openai/v1/chat/completions"
            } else {
                "https://openrouter.ai/api/v1/chat/completions"
            };
            let mut msgs = vec![json!({ "role": "system", "content": req.system_prompt })];
            for m in &req.messages {
                if m.role == "tool" {
                    msgs.push(json!({
                        "role": "tool",
                        "tool_call_id": m.tool_call_id.as_deref().unwrap_or("call_0"),
                        "content": m.content
                    }));
                } else if !m.tool_calls.is_empty() {
                    let calls: Vec<Value> = m
                        .tool_calls
                        .iter()
                        .map(|c| {
                            json!({
                                "id": c.id,
                                "type": "function",
                                "function": {
                                    "name": c.name,
                                    "arguments": c.arguments.to_string()
                                }
                            })
                        })
                        .collect();
                    msgs.push(json!({
                        "role": "assistant",
                        "content": if m.content.is_empty() { Value::Null } else { Value::String(m.content.clone()) },
                        "tool_calls": calls
                    }));
                } else {
                    msgs.push(json!({ "role": m.role, "content": m.content }));
                }
            }
            let mut body = json!({
                "model": req.model,
                "messages": msgs,
                "stream": req.stream
            });
            if !req.tools.is_empty() {
                let tools_json: Vec<Value> = req
                    .tools
                    .iter()
                    .map(|t| {
                        json!({
                            "type": "function",
                            "function": {
                                "name": t.name,
                                "description": t.description,
                                "parameters": t.parameters
                            }
                        })
                    })
                    .collect();
                body["tools"] = Value::Array(tools_json);
            }
            let mut headers = vec![("Authorization".into(), format!("Bearer {key}"))];
            if req.provider == LlmProviderId::OpenRouter {
                headers.push(("HTTP-Referer".into(), "https://terminal-buddy.local".into()));
                headers.push(("X-Title".into(), "Hana Companion".into()));
            }
            Ok(PreparedHttpRequest {
                url: url.to_string(),
                headers,
                body,
            })
        }
    }
}

/// Incremental UTF-8 line buffer for chunked HTTP streaming (NDJSON and SSE).
#[derive(Default)]
pub struct StreamLineBuffer {
    bytes: Vec<u8>,
}

impl StreamLineBuffer {
    pub fn push_bytes(&mut self, chunk: &[u8]) -> Vec<String> {
        self.bytes.extend_from_slice(chunk);
        let mut lines = Vec::new();
        while let Some(pos) = self.bytes.iter().position(|&b| b == b'\n') {
            let line_bytes: Vec<u8> = self.bytes.drain(..=pos).collect();
            let line = String::from_utf8_lossy(&line_bytes)
                .trim_end_matches(['\r', '\n'])
                .to_string();
            lines.push(line);
        }
        lines
    }

    pub fn flush_remaining(&mut self) -> Option<String> {
        if self.bytes.is_empty() {
            return None;
        }
        let rem = std::mem::take(&mut self.bytes);
        let s = String::from_utf8_lossy(&rem)
            .trim_end_matches(['\r', '\n'])
            .to_string();
        if s.trim().is_empty() {
            None
        } else {
            Some(s)
        }
    }
}

pub fn parse_ollama_ndjson_line(line: &str) -> Result<Option<LlmStreamChunk>, LlmError> {
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    let val: Value = serde_json::from_str(trimmed).map_err(|_| LlmError::MalformedResponse)?;
    let delta = val
        .pointer("/message/content")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let done = val.get("done").and_then(Value::as_bool).unwrap_or(false);
    let tool_calls = val
        .pointer("/message/tool_calls")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .enumerate()
                .filter_map(|(idx, c)| {
                    let name = c.pointer("/function/name").and_then(Value::as_str)?.to_string();
                    let arguments = c
                        .pointer("/function/arguments")
                        .cloned()
                        .unwrap_or_else(|| json!({}));
                    Some(LlmToolCall {
                        id: format!("ollama_call_{idx}"),
                        name,
                        arguments,
                    })
                })
                .collect()
        })
        .unwrap_or_default();

    Ok(Some(LlmStreamChunk {
        delta,
        tool_calls,
        done,
    }))
}

#[derive(Default)]
struct OpenAiToolCallAccumulator {
    id: String,
    name: String,
    args_buf: String,
}

#[derive(Default)]
pub struct OpenAiSseAccumulator {
    pending_calls: BTreeMap<usize, OpenAiToolCallAccumulator>,
}

impl OpenAiSseAccumulator {
    pub fn process_sse_line(&mut self, line: &str) -> Result<Option<LlmStreamChunk>, LlmError> {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with(':') {
            return Ok(None);
        }
        let Some(data) = trimmed.strip_prefix("data:") else {
            return Ok(None);
        };
        let payload = data.trim();
        if payload == "[DONE]" {
            return Ok(Some(LlmStreamChunk {
                delta: String::new(),
                tool_calls: self.drain_tool_calls(),
                done: true,
            }));
        }
        let val: Value = serde_json::from_str(payload).map_err(|_| LlmError::MalformedResponse)?;
        let delta = val
            .pointer("/choices/0/delta/content")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();

        if let Some(tcs) = val
            .pointer("/choices/0/delta/tool_calls")
            .and_then(Value::as_array)
        {
            for tc in tcs {
                let idx = tc.get("index").and_then(Value::as_u64).unwrap_or(0) as usize;
                let entry = self.pending_calls.entry(idx).or_default();
                if let Some(id) = tc.get("id").and_then(Value::as_str) {
                    if !id.is_empty() {
                        entry.id = id.to_string();
                    }
                }
                if let Some(name) = tc.pointer("/function/name").and_then(Value::as_str) {
                    entry.name.push_str(name);
                }
                if let Some(args_part) = tc.pointer("/function/arguments").and_then(Value::as_str) {
                    entry.args_buf.push_str(args_part);
                }
            }
        }

        let finish = val
            .pointer("/choices/0/finish_reason")
            .and_then(Value::as_str)
            .is_some();
        let tool_calls = if finish {
            self.drain_tool_calls()
        } else {
            Vec::new()
        };

        Ok(Some(LlmStreamChunk {
            delta,
            tool_calls,
            done: finish,
        }))
    }

    pub fn drain_tool_calls(&mut self) -> Vec<LlmToolCall> {
        let map = std::mem::take(&mut self.pending_calls);
        map.into_iter()
            .filter_map(|(idx, acc)| {
                if acc.name.trim().is_empty() {
                    return None;
                }
                let arguments = if acc.args_buf.trim().is_empty() {
                    json!({})
                } else {
                    serde_json::from_str::<Value>(&acc.args_buf).unwrap_or_else(|_| json!({}))
                };
                Some(LlmToolCall {
                    id: if acc.id.is_empty() {
                        format!("call_{idx}")
                    } else {
                        acc.id
                    },
                    name: acc.name,
                    arguments,
                })
            })
            .collect()
    }
}

pub fn parse_gemini_sse_line(line: &str) -> Result<Option<LlmStreamChunk>, LlmError> {
    let trimmed = line.trim();
    if trimmed.is_empty() || trimmed.starts_with(':') {
        return Ok(None);
    }
    let Some(data) = trimmed.strip_prefix("data:") else {
        return Ok(None);
    };
    let payload = data.trim();
    if payload == "[DONE]" {
        return Ok(Some(LlmStreamChunk {
            delta: String::new(),
            tool_calls: Vec::new(),
            done: true,
        }));
    }
    let val: Value = serde_json::from_str(payload).map_err(|_| LlmError::MalformedResponse)?;
    let mut delta = String::new();
    let mut tool_calls = Vec::new();
    if let Some(parts) = val
        .pointer("/candidates/0/content/parts")
        .and_then(Value::as_array)
    {
        for (idx, part) in parts.iter().enumerate() {
            if let Some(text) = part.get("text").and_then(Value::as_str) {
                delta.push_str(text);
            }
            if let Some(fc) = part.get("functionCall") {
                if let Some(name) = fc.get("name").and_then(Value::as_str) {
                    let arguments = fc.get("args").cloned().unwrap_or_else(|| json!({}));
                    tool_calls.push(LlmToolCall {
                        id: format!("gemini_call_{idx}"),
                        name: name.to_string(),
                        arguments,
                    });
                }
            }
        }
    }
    let done = val
        .pointer("/candidates/0/finishReason")
        .and_then(Value::as_str)
        .is_some();
    Ok(Some(LlmStreamChunk {
        delta,
        tool_calls,
        done,
    }))
}

pub struct LlmClient {
    http_local: reqwest::Client,
    http_cloud: reqwest::Client,
}

impl Default for LlmClient {
    fn default() -> Self {
        let http_local = reqwest::Client::builder()
            .no_proxy()
            .connect_timeout(Duration::from_secs(10))
            .timeout(Duration::from_secs(60))
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());
        let http_cloud = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(10))
            .timeout(Duration::from_secs(60))
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());
        Self {
            http_local,
            http_cloud,
        }
    }
}

impl LlmClient {
    pub async fn execute_streaming<F>(
        &self,
        req: &LlmRequest,
        cancel_signal: &CancelSignal,
        mut on_delta: F,
    ) -> Result<LlmResponse, LlmError>
    where
        F: FnMut(&str),
    {
        if cancel_signal.is_cancelled() {
            return Err(LlmError::Cancelled);
        }
        let prepared = build_provider_request(req)?;
        let client = if req.provider == LlmProviderId::Ollama {
            &self.http_local
        } else {
            &self.http_cloud
        };
        let mut builder = client.post(&prepared.url).json(&prepared.body);
        for (k, v) in &prepared.headers {
            builder = builder.header(k, v);
        }

        let mut resp = race_cancel(builder.send(), cancel_signal)
            .await?
            .map_err(|err| {
                if err.is_timeout() {
                    LlmError::Timeout
                } else {
                    LlmError::Connection
                }
            })?;

        if cancel_signal.is_cancelled() {
            return Err(LlmError::Cancelled);
        }

        if !resp.status().is_success() {
            let code = resp.status().as_u16();
            if code == 429 {
                return Err(LlmError::RateLimited);
            }
            if code == 401 || code == 403 {
                return Err(LlmError::AuthMissing);
            }
            return Err(LlmError::HttpStatus(code));
        }

        let mut line_buf = StreamLineBuffer::default();
        let mut openai_acc = OpenAiSseAccumulator::default();
        let mut full_reply = String::new();
        let mut collected_calls: Vec<LlmToolCall> = Vec::new();

        while let Some(bytes) = race_cancel(resp.chunk(), cancel_signal)
            .await?
            .map_err(|e| if e.is_timeout() { LlmError::Timeout } else { LlmError::Connection })?
        {
            if cancel_signal.is_cancelled() {
                return Err(LlmError::Cancelled);
            }
            for line in line_buf.push_bytes(&bytes) {
                if cancel_signal.is_cancelled() {
                    return Err(LlmError::Cancelled);
                }
                Self::handle_stream_line(
                    req.provider,
                    &line,
                    &mut openai_acc,
                    &mut full_reply,
                    &mut collected_calls,
                    &mut on_delta,
                )?;
            }
        }

        if cancel_signal.is_cancelled() {
            return Err(LlmError::Cancelled);
        }
        if let Some(rem) = line_buf.flush_remaining() {
            Self::handle_stream_line(
                req.provider,
                &rem,
                &mut openai_acc,
                &mut full_reply,
                &mut collected_calls,
                &mut on_delta,
            )?;
        }
        if matches!(req.provider, LlmProviderId::Groq | LlmProviderId::OpenRouter) {
            collected_calls.extend(openai_acc.drain_tool_calls());
        }

        Ok(LlmResponse {
            reply: full_reply,
            tool_calls: collected_calls,
        })
    }

    fn handle_stream_line<F>(
        provider: LlmProviderId,
        line: &str,
        openai_acc: &mut OpenAiSseAccumulator,
        full_reply: &mut String,
        collected_calls: &mut Vec<LlmToolCall>,
        on_delta: &mut F,
    ) -> Result<(), LlmError>
    where
        F: FnMut(&str),
    {
        let parsed = match provider {
            LlmProviderId::Ollama => parse_ollama_ndjson_line(line)?,
            LlmProviderId::Gemini => parse_gemini_sse_line(line)?,
            LlmProviderId::Groq | LlmProviderId::OpenRouter => openai_acc.process_sse_line(line)?,
        };
        if let Some(chunk) = parsed {
            if !chunk.delta.is_empty() {
                full_reply.push_str(&chunk.delta);
                on_delta(&chunk.delta);
            }
            if !chunk.tool_calls.is_empty() {
                collected_calls.extend(chunk.tool_calls);
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_normalized_requests_for_all_four_providers() {
        let tools = vec![LlmToolDefinition {
            name: "get_system_stats".into(),
            description: "Read CPU and RAM".into(),
            parameters: json!({ "type": "object", "properties": {} }),
        }];
        let messages = vec![
            LlmChatMessage::text("user", "Check CPU"),
            LlmChatMessage::tool_result("call_1", "get_system_stats", "CPU 12%"),
        ];

        let ollama = build_provider_request(&LlmRequest {
            provider: LlmProviderId::Ollama,
            model: "qwen2.5:1.5b".into(),
            base_url: Some("http://127.0.0.1:11434".into()),
            api_key: None,
            system_prompt: "System".into(),
            messages: messages.clone(),
            tools: tools.clone(),
            stream: true,
        })
        .unwrap();
        assert_eq!(ollama.url, "http://127.0.0.1:11434/api/chat");
        assert_eq!(ollama.body["stream"], json!(true));
        assert_eq!(ollama.body["tools"][0]["function"]["name"], json!("get_system_stats"));

        let gemini = build_provider_request(&LlmRequest {
            provider: LlmProviderId::Gemini,
            model: "gemini-2.0-flash".into(),
            base_url: None,
            api_key: Some("secret-gem-key".into()),
            system_prompt: "System".into(),
            messages: messages.clone(),
            tools: tools.clone(),
            stream: true,
        })
        .unwrap();
        assert!(gemini.url.contains("streamGenerateContent?alt=sse"));
        assert_eq!(gemini.headers[0], ("x-goog-api-key".into(), "secret-gem-key".into()));
        assert_eq!(
            gemini.body["tools"][0]["functionDeclarations"][0]["name"],
            json!("get_system_stats")
        );

        let groq = build_provider_request(&LlmRequest {
            provider: LlmProviderId::Groq,
            model: "llama-3.3-70b-versatile".into(),
            base_url: None,
            api_key: Some("secret-groq".into()),
            system_prompt: "System".into(),
            messages: messages.clone(),
            tools: tools.clone(),
            stream: true,
        })
        .unwrap();
        assert_eq!(groq.url, "https://api.groq.com/openai/v1/chat/completions");
        assert_eq!(groq.body["stream"], json!(true));

        let openrouter = build_provider_request(&LlmRequest {
            provider: LlmProviderId::OpenRouter,
            model: "meta-llama/llama-3.3-70b-instruct:free".into(),
            base_url: None,
            api_key: Some("secret-or".into()),
            system_prompt: "System".into(),
            messages,
            tools,
            stream: true,
        })
        .unwrap();
        assert_eq!(openrouter.url, "https://openrouter.ai/api/v1/chat/completions");
        assert!(openrouter.headers.iter().any(|(k, _)| k == "HTTP-Referer"));
    }

    #[test]
    fn parses_split_ndjson_and_sse_chunks_including_tool_calls() {
        // 1. Ollama NDJSON split across arbitrary byte chunks.
        let mut buf = StreamLineBuffer::default();
        let part1 = b"{\"message\":{\"content\":\"Hel";
        let part2 = b"lo \"},\"done\":false}\n{\"message\":{\"content\":\"world\",\"tool_calls\":[{\"function\":{\"name\":\"open_app\",\"arguments\":{\"name\":\"Notepad\"}}}]},\"done\":true}\n";
        assert!(buf.push_bytes(part1).is_empty());
        let lines = buf.push_bytes(part2);
        assert_eq!(lines.len(), 2);
        let c1 = parse_ollama_ndjson_line(&lines[0]).unwrap().unwrap();
        let c2 = parse_ollama_ndjson_line(&lines[1]).unwrap().unwrap();
        assert_eq!(c1.delta, "Hello ");
        assert!(!c1.done);
        assert_eq!(c2.delta, "world");
        assert!(c2.done);
        assert_eq!(c2.tool_calls[0].name, "open_app");
        assert_eq!(c2.tool_calls[0].arguments["name"], json!("Notepad"));

        // 2. OpenAI-compatible SSE with fragmented tool_call arguments.
        let mut acc = OpenAiSseAccumulator::default();
        let sse_lines = [
            "data: {\"choices\":[{\"delta\":{\"content\":\"Hi\"}}]}",
            "data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"index\":0,\"id\":\"call_abc\",\"function\":{\"name\":\"get_sys\",\"arguments\":\"\"}}]}}]}",
            "data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"index\":0,\"function\":{\"name\":\"tem_stats\",\"arguments\":\"{}\"}}]},\"finish_reason\":\"tool_calls\"}]}",
            "data: [DONE]",
        ];
        let o1 = acc.process_sse_line(sse_lines[0]).unwrap().unwrap();
        assert_eq!(o1.delta, "Hi");
        let o2 = acc.process_sse_line(sse_lines[1]).unwrap().unwrap();
        assert!(o2.tool_calls.is_empty());
        let o3 = acc.process_sse_line(sse_lines[2]).unwrap().unwrap();
        assert!(o3.done);
        assert_eq!(o3.tool_calls.len(), 1);
        assert_eq!(o3.tool_calls[0].id, "call_abc");
        assert_eq!(o3.tool_calls[0].name, "get_system_stats");
        let o4 = acc.process_sse_line(sse_lines[3]).unwrap().unwrap();
        assert!(o4.done);

        // 3. Gemini SSE.
        let g = parse_gemini_sse_line(
            "data: {\"candidates\":[{\"content\":{\"parts\":[{\"text\":\"Hey\"},{\"functionCall\":{\"name\":\"list_running_apps\",\"args\":{}}}]},\"finishReason\":\"STOP\"}]}",
        )
        .unwrap()
        .unwrap();
        assert_eq!(g.delta, "Hey");
        assert_eq!(g.tool_calls[0].name, "list_running_apps");
        assert!(g.done);
    }

    #[test]
    fn rejects_malformed_stream_lines_and_redacts_errors() {
        assert_eq!(
            parse_ollama_ndjson_line("{not-json"),
            Err(LlmError::MalformedResponse)
        );
        let mut acc = OpenAiSseAccumulator::default();
        assert_eq!(
            acc.process_sse_line("data: {broken"),
            Err(LlmError::MalformedResponse)
        );
        assert_eq!(
            parse_gemini_sse_line("data: {broken"),
            Err(LlmError::MalformedResponse)
        );

        for err in [
            LlmError::Timeout,
            LlmError::Connection,
            LlmError::RateLimited,
            LlmError::AuthMissing,
            LlmError::MalformedResponse,
            LlmError::HttpStatus(502),
            LlmError::Cancelled,
        ] {
            let msg = err.to_safe_user_message().to_ascii_lowercase();
            assert!(!msg.contains("ollama"));
            assert!(!msg.contains("gemini"));
            assert!(!msg.contains("groq"));
            assert!(!msg.contains("openrouter"));
            assert!(!msg.contains("key"));
        }
    }

    #[test]
    fn streams_real_http_ndjson_and_stops_immediately_on_cancellation() {
        use std::io::{Read, Write};
        use std::net::TcpListener;
        use std::sync::Arc;

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();

        let server = std::thread::spawn(move || {
            for idx in 0..2 {
                let (mut stream, _) = listener.accept().unwrap();
                let mut req_buf = [0u8; 4096];
                let _ = stream.read(&mut req_buf);
                let header = "HTTP/1.1 200 OK\r\nContent-Type: application/x-ndjson\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n";
                stream.write_all(header.as_bytes()).unwrap();
                let send_chunk = |s: &mut std::net::TcpStream, body: &str| -> bool {
                    let frame = format!("{:x}\r\n{}\r\n", body.len(), body);
                    s.write_all(frame.as_bytes()).is_ok() && s.flush().is_ok()
                };
                if idx == 0 {
                    send_chunk(&mut stream, "{\"message\":{\"content\":\"Hello \"},\"done\":false}\n");
                    send_chunk(&mut stream, "{\"message\":{\"content\":\"Hana\"},\"done\":true}\n");
                    let _ = stream.write_all(b"0\r\n\r\n");
                } else {
                    send_chunk(&mut stream, "{\"message\":{\"content\":\"First \"},\"done\":false}\n");
                    std::thread::sleep(Duration::from_millis(40));
                    let _ = send_chunk(&mut stream, "{\"message\":{\"content\":\"Second\"},\"done\":true}\n");
                    let _ = stream.write_all(b"0\r\n\r\n");
                }
            }
        });

        let client = LlmClient::default();

        // 1. Complete stream.
        let cancel_ok = Arc::new(CancelSignal::new());
        let mut deltas = Vec::new();
        let res = tauri::async_runtime::block_on(client.execute_streaming(
                &LlmRequest {
                    provider: LlmProviderId::Ollama,
                    model: "qwen2.5:1.5b".into(),
                    base_url: Some(format!("http://{addr}")),
                    api_key: None,
                    system_prompt: "System".into(),
                    messages: vec![LlmChatMessage::text("user", "Hi")],
                    tools: vec![],
                    stream: true,
                },
                &cancel_ok,
                |d| deltas.push(d.to_string()),
            ))
            .unwrap();
        assert_eq!(res.reply, "Hello Hana");
        assert_eq!(deltas, vec!["Hello ", "Hana"]);

        // 2. Cancelled mid-stream after first delta.
        let cancel_mid = Arc::new(CancelSignal::new());
        let cancel_clone = Arc::clone(&cancel_mid);
        let mut cancelled_deltas = Vec::new();
        let err = tauri::async_runtime::block_on(client.execute_streaming(
                &LlmRequest {
                    provider: LlmProviderId::Ollama,
                    model: "qwen2.5:1.5b".into(),
                    base_url: Some(format!("http://{addr}")),
                    api_key: None,
                    system_prompt: "System".into(),
                    messages: vec![LlmChatMessage::text("user", "Hi")],
                    tools: vec![],
                    stream: true,
                },
                &cancel_mid,
                |d| {
                    cancelled_deltas.push(d.to_string());
                    cancel_clone.cancel();
                },
            ))
            .unwrap_err();
        assert_eq!(err, LlmError::Cancelled);
        assert_eq!(cancelled_deltas, vec!["First "]);

        server.join().unwrap();
    }

    #[test]
    fn cancels_promptly_while_waiting_for_response_headers() {
        use std::io::Read;
        use std::net::TcpListener;
        use std::sync::Arc;
        use std::time::Instant;

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();

        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut buf = [0u8; 2048];
            let _ = stream.read(&mut buf);
            // Hold connection open without sending headers to simulate stalled server.
            std::thread::sleep(Duration::from_millis(600));
        });

        let cancel = Arc::new(CancelSignal::new());
        let cancel_trigger = Arc::clone(&cancel);
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(40));
            let cancelled_at = Instant::now();
            cancel_trigger.cancel();
            let _ = tx.send(cancelled_at);
        });

        let client = LlmClient::default();
        let err = tauri::async_runtime::block_on(client.execute_streaming(
            &LlmRequest {
                provider: LlmProviderId::Ollama,
                model: "qwen2.5:1.5b".into(),
                base_url: Some(format!("http://{addr}")),
                api_key: None,
                system_prompt: "System".into(),
                messages: vec![LlmChatMessage::text("user", "Hi")],
                tools: vec![],
                stream: true,
            },
            &cancel,
            |_| {},
        ))
        .unwrap_err();
        let elapsed_after_cancel = rx.recv().unwrap().elapsed();
        assert_eq!(err, LlmError::Cancelled);
        assert!(
            elapsed_after_cancel < Duration::from_millis(200),
            "Header cancellation took {:?}",
            elapsed_after_cancel
        );
        server.join().unwrap();
    }

    #[test]
    fn cancels_promptly_while_waiting_for_next_stream_chunk() {
        use std::io::{Read, Write};
        use std::net::TcpListener;
        use std::sync::Arc;
        use std::time::Instant;

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();

        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut buf = [0u8; 2048];
            let _ = stream.read(&mut buf);
            let header = "HTTP/1.1 200 OK\r\nContent-Type: application/x-ndjson\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n";
            stream.write_all(header.as_bytes()).unwrap();
            let body = "{\"message\":{\"content\":\"First \"},\"done\":false}\n";
            let frame = format!("{:x}\r\n{}\r\n", body.len(), body);
            stream.write_all(frame.as_bytes()).unwrap();
            stream.flush().unwrap();
            // Stall before sending next chunk.
            std::thread::sleep(Duration::from_millis(600));
        });

        let cancel = Arc::new(CancelSignal::new());
        let cancel_trigger = Arc::clone(&cancel);
        let (tx, rx) = std::sync::mpsc::channel();
        let mut deltas = Vec::new();

        let client = LlmClient::default();
        let err = tauri::async_runtime::block_on(client.execute_streaming(
            &LlmRequest {
                provider: LlmProviderId::Ollama,
                model: "qwen2.5:1.5b".into(),
                base_url: Some(format!("http://{addr}")),
                api_key: None,
                system_prompt: "System".into(),
                messages: vec![LlmChatMessage::text("user", "Hi")],
                tools: vec![],
                stream: true,
            },
            &cancel,
            |d| {
                deltas.push(d.to_string());
                let trigger = Arc::clone(&cancel_trigger);
                let tx_clone = tx.clone();
                std::thread::spawn(move || {
                    std::thread::sleep(Duration::from_millis(25));
                    let cancelled_at = Instant::now();
                    trigger.cancel();
                    let _ = tx_clone.send(cancelled_at);
                });
            },
        ))
        .unwrap_err();
        let elapsed_after_cancel = rx.recv().unwrap().elapsed();
        assert_eq!(err, LlmError::Cancelled);
        assert_eq!(deltas, vec!["First "]);
        assert!(
            elapsed_after_cancel < Duration::from_millis(200),
            "Chunk cancellation took {:?}",
            elapsed_after_cancel
        );
        server.join().unwrap();
    }
}
