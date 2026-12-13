//! types --- the request and response shapes on the wire.

use serde::ser::SerializeMap;
use serde::{Deserialize, Serialize, Serializer};
use serde_json::{Value, json};

/// The role of a chat message, as the OpenAI-compatible wire names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    System,
    User,
    Assistant,
    Tool,
}

/// A function the model may call: its name and JSON-encoded arguments.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Function {
    pub name: String,
    pub arguments: String,
}

/// A tool call the model asks for. The `type` is always `function` on the wire.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolCall {
    pub id: String,
    #[serde(rename = "type", default = "function_type")]
    pub kind: String,
    pub function: Function,
}

fn function_type() -> String {
    "function".to_string()
}

/// A tool offered to the model: a name, a description, and a JSON schema.
#[derive(Debug, Clone, Serialize)]
pub struct ToolSpec {
    #[serde(rename = "type", default = "function_type")]
    pub kind: String,
    pub function: FunctionSpec,
}

/// The function half of a tool spec.
#[derive(Debug, Clone, Serialize)]
pub struct FunctionSpec {
    pub name: String,
    pub description: String,
    pub parameters: Value,
}

impl ToolSpec {
    pub fn new(name: impl Into<String>, description: impl Into<String>, parameters: Value) -> Self {
        Self {
            kind: function_type(),
            function: FunctionSpec {
                name: name.into(),
                description: description.into(),
                parameters,
            },
        }
    }
}

/// One chat message. An assistant message may carry tool calls instead of text;
/// a tool message carries the result of one call, keyed by its id.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct ChatMessage {
    pub role: Role,
    pub content: String,
    /// Pictures that travel with this message. Empty for ordinary text, in
    /// which case the wire still sees the old string `content`.
    #[serde(skip)]
    pub image_parts: Vec<pearl_image::ImagePart>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tool_calls: Vec<ToolCall>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_call_id: Option<String>,
}

impl ChatMessage {
    pub fn new(role: Role, content: impl Into<String>) -> Self {
        Self {
            role,
            content: content.into(),
            image_parts: Vec::new(),
            tool_calls: Vec::new(),
            tool_call_id: None,
        }
    }

    /// The same message with pictures beside its words. The text keeps its
    /// own part, so a model that reads `图1` has both the name and the pixels.
    pub fn with_images(mut self, parts: Vec<pearl_image::ImagePart>) -> Self {
        self.image_parts = parts;
        self
    }

    /// An assistant message that asks for tool calls.
    pub fn assistant_calls(tool_calls: Vec<ToolCall>) -> Self {
        Self {
            role: Role::Assistant,
            content: String::new(),
            image_parts: Vec::new(),
            tool_calls,
            tool_call_id: None,
        }
    }

    /// A tool message carrying one call's result.
    pub fn tool_result(tool_call_id: impl Into<String>, content: impl Into<String>) -> Self {
        Self {
            role: Role::Tool,
            content: content.into(),
            image_parts: Vec::new(),
            tool_calls: Vec::new(),
            tool_call_id: Some(tool_call_id.into()),
        }
    }
}

impl Serialize for ChatMessage {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        let mut map = serializer.serialize_map(None)?;
        map.serialize_entry("role", &self.role)?;
        if self.image_parts.is_empty() {
            map.serialize_entry("content", &self.content)?;
        } else {
            let mut parts = Vec::with_capacity(self.image_parts.len() + 1);
            parts.push(json!({ "type": "text", "text": self.content }));
            for part in &self.image_parts {
                parts.push(json!({
                    "type": "image_url",
                    "image_url": { "url": part.data_url() },
                }));
            }
            map.serialize_entry("content", &parts)?;
        }
        if !self.tool_calls.is_empty() {
            map.serialize_entry("tool_calls", &self.tool_calls)?;
        }
        if let Some(id) = &self.tool_call_id {
            map.serialize_entry("tool_call_id", id)?;
        }
        map.end()
    }
}

/// A completion request. The model is chosen per request, not stored on the
/// client, so a task can pick its own model.
#[derive(Debug, Clone, Serialize)]
pub struct CompletionRequest {
    pub model: String,
    pub messages: Vec<ChatMessage>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub stream: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tools: Vec<ToolSpec>,
    /// How hard to think, when the endpoint has such a knob. Absent means the
    /// endpoint decides, which is what an endpoint without the knob expects.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reasoning_effort: Option<String>,
    /// Fields a house wants that the compatibility layer does not name:
    /// `enable_thinking`, `thinking`, a budget. Merged into the body as it
    /// stands, because the alternative is a field per vendor on a struct
    /// every provider shares.
    #[serde(flatten, skip_serializing_if = "Option::is_none")]
    pub extra: Option<serde_json::Map<String, serde_json::Value>>,
}

/// What a request cost, as the provider billed it. `prompt_tokens` is the
/// metered size of everything sent, which is the only honest measure of how
/// full the context is; an estimate is a guess beside it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Usage {
    pub prompt_tokens: u32,
    pub completion_tokens: u32,
    /// Money the endpoint reported with the answer, in billionths of a USD.
    /// Only a house that publishes `usage.cost` has one; `None` never means
    /// zero. OpenRouter names this field, and its amount is USD.
    pub cost_nano_usd: Option<u64>,
    /// How much of the prompt the provider served from its cache. A cached
    /// token costs a tenth of an uncached one on DeepSeek, so this is the
    /// difference between a cheap conversation and an expensive one.
    pub cached_tokens: u32,
}

/// A finished completion: text, or tool calls the loop must execute.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Completion {
    pub content: String,
    /// What the model worked out before answering, when the endpoint sends it.
    /// Kept for the human and never sent back: an endpoint that returns
    /// thinking rejects it as input on the next round.
    pub reasoning: Option<String>,
    pub model: String,
    pub tool_calls: Vec<ToolCall>,
    pub usage: Usage,
}

impl Completion {
    /// A completion with no tool calls and no billed usage recorded.
    pub fn text(content: impl Into<String>, model: impl Into<String>) -> Self {
        Self {
            content: content.into(),
            reasoning: None,
            model: model.into(),
            tool_calls: Vec::new(),
            usage: Usage::default(),
        }
    }

    /// Whether the model is asking for tool calls rather than finishing.
    pub fn wants_tools(&self) -> bool {
        !self.tool_calls.is_empty()
    }
}

/// The subset of the response JSON we read. Kept separate from the public
/// `Completion` so the wire shape can be tested without a network.
#[derive(Debug, Deserialize)]
pub(crate) struct WireResponse {
    pub model: String,
    pub choices: Vec<WireChoice>,
    #[serde(default)]
    pub usage: Option<WireUsage>,
}

/// The `usage` object as the OpenAI-compatible wire spells it. Servers that
/// omit it leave the loop on estimates, which is why it is optional.
#[derive(Debug, Deserialize)]
pub(crate) struct WireUsage {
    #[serde(default)]
    pub prompt_tokens: u32,
    #[serde(default)]
    pub completion_tokens: u32,
    /// DeepSeek's spelling: the prompt split into hit and miss.
    #[serde(default)]
    pub prompt_cache_hit_tokens: u32,
    /// OpenAI's spelling: a details object beside the totals.
    #[serde(default)]
    pub prompt_tokens_details: Option<CacheDetails>,
    /// OpenRouter's reporting of what the request actually cost, as a number
    /// in USD. A vendor that does not send it leaves this absent.
    #[serde(default)]
    pub cost: Option<Value>,
}

#[derive(Debug, Deserialize)]
pub(crate) struct CacheDetails {
    #[serde(default)]
    pub cached_tokens: u32,
}

#[derive(Debug, Deserialize)]
pub(crate) struct WireChoice {
    pub message: WireMessage,
}

#[derive(Debug, Deserialize)]
pub(crate) struct WireMessage {
    #[serde(default)]
    pub content: Option<String>,
    /// DeepSeek's spelling, and the shorter one other servers use.
    #[serde(default, alias = "reasoning")]
    pub reasoning_content: Option<String>,
    #[serde(default)]
    pub tool_calls: Option<Vec<ToolCall>>,
}

impl WireResponse {
    pub fn into_completion(self) -> Option<Completion> {
        let choice = self.choices.into_iter().next()?;
        let usage = self.usage.map_or_else(Usage::default, |u| Usage {
            prompt_tokens: u.prompt_tokens,
            completion_tokens: u.completion_tokens,
            cost_nano_usd: u.cost.as_ref().and_then(nano_usd),
            cached_tokens: u
                .prompt_tokens_details
                .map(|d| d.cached_tokens)
                .unwrap_or(0)
                .max(u.prompt_cache_hit_tokens),
            ..Usage::default()
        });
        Some(Completion {
            content: choice.message.content.unwrap_or_default(),
            reasoning: choice.message.reasoning_content.filter(|r| !r.is_empty()),
            model: self.model,
            tool_calls: choice.message.tool_calls.unwrap_or_default(),
            usage,
        })
    }
}

/// Read a USD amount as integer billionths. A negative, infinite or malformed
/// amount is dropped rather than read as zero: a paid request must never be
/// shown as free because a vendor sent an odd number.
fn nano_usd(value: &Value) -> Option<u64> {
    let n = match value {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.parse::<f64>().ok(),
        _ => None,
    }?;
    if !n.is_finite() || n < 0.0 {
        return None;
    }
    Some((n * 1e9).round() as u64)
}

#[cfg(test)]
mod cost_tests {
    use super::*;

    #[test]
    fn given_a_reported_cost_when_the_answer_is_read_then_it_is_kept_as_nanos() {
        let body = r#"{"model":"m","choices":[{"message":{"content":"ok"}}],"usage":{"prompt_tokens":10,"completion_tokens":2,"cost":0.000123}}"#;
        let wire: WireResponse = serde_json::from_str(body).unwrap();
        let done = wire.into_completion().unwrap();
        assert_eq!(done.usage.cost_nano_usd, Some(123_000));
    }

    #[test]
    fn given_no_reported_cost_when_the_answer_is_read_then_none_is_kept() {
        let body = r#"{"model":"m","choices":[{"message":{"content":"ok"}}],"usage":{"prompt_tokens":10}}"#;
        let wire: WireResponse = serde_json::from_str(body).unwrap();
        let done = wire.into_completion().unwrap();
        assert_eq!(done.usage.cost_nano_usd, None);
    }

    #[test]
    fn given_a_text_only_message_when_it_is_serialized_then_content_is_still_a_string() {
        let wire = serde_json::to_value(ChatMessage::new(Role::User, "look at this")).unwrap();
        assert_eq!(wire["content"], json!("look at this"));
        assert!(wire.get("image_parts").is_none());
    }

    #[test]
    fn given_a_picture_when_the_message_is_serialized_then_words_and_pixels_share_one_array() {
        let part = pearl_image::ImagePart::new("1", pearl_image::ImageMime::Png, b"Man".to_vec());
        let wire =
            serde_json::to_value(ChatMessage::new(Role::User, "why 图1?").with_images(vec![part]))
                .unwrap();
        assert_eq!(wire["content"][0]["type"], json!("text"));
        assert_eq!(wire["content"][0]["text"], json!("why 图1?"));
        assert_eq!(wire["content"][1]["type"], json!("image_url"));
        assert_eq!(
            wire["content"][1]["image_url"]["url"],
            json!("data:image/png;base64,TWFu")
        );
    }
}
