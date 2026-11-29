// SPDX-License-Identifier: Apache-2.0
//! Client for the local `llama-server` OpenAI-compatible endpoint.
//!
//! Only loopback IP literals are accepted. There is no fallback to a remote
//! endpoint, and no prompt leaves the machine.

use std::net::SocketAddr;
use std::time::Duration;

use crate::assistant::{BackendError, ChatBackend, ChatMessage};
use crate::config::is_loopback_addr;
use crate::http::{is_loopback_url, post_json};

pub const COMPLETION_PATH: &str = "/v1/chat/completions";
const TIMEOUT: Duration = Duration::from_secs(300);
const MAX_TOKENS: u32 = 512;

pub struct LlamaChat {
    addr: SocketAddr,
}

impl LlamaChat {
    /// `url` must be `http://<loopback-ip>:<port>`.
    pub fn new(url: &str) -> Result<Self, String> {
        if !is_loopback_url(url) {
            return Err(format!("model endpoint {url} is not a loopback IP address"));
        }
        let rest = url.trim_start_matches("http://");
        let authority = rest.split('/').next().unwrap_or("");
        let addr: SocketAddr = authority
            .parse()
            .map_err(|_| format!("bad model endpoint {url}"))?;
        if !is_loopback_addr(&addr) {
            return Err("model endpoint must be loopback".into());
        }
        Ok(Self { addr })
    }
}

impl ChatBackend for LlamaChat {
    fn complete(&mut self, messages: &[ChatMessage]) -> Result<String, BackendError> {
        let msgs: Vec<serde_json::Value> = messages
            .iter()
            .map(|m| serde_json::json!({"role": m.role, "content": m.content}))
            .collect();
        let body = serde_json::json!({
            "messages": msgs,
            "temperature": 0.2,
            "max_tokens": MAX_TOKENS,
            "stream": false,
        })
        .to_string();
        let resp = post_json(self.addr, COMPLETION_PATH, body.as_bytes(), TIMEOUT)
            .map_err(|e| BackendError(format!("model server request failed: {e}")))?;
        if resp.status == 503 {
            return Err(BackendError(
                "the model is still loading; try again in a moment".into(),
            ));
        }
        if resp.status != 200 {
            return Err(BackendError(format!(
                "model server returned HTTP {}",
                resp.status
            )));
        }
        let value: serde_json::Value = serde_json::from_slice(&resp.body)
            .map_err(|_| BackendError("model server sent invalid JSON".into()))?;
        value["choices"][0]["message"]["content"]
            .as_str()
            .map(str::to_string)
            .ok_or_else(|| BackendError("model server reply had no content".into()))
    }
}
