//! compaction --- summary-based context compression for both harnesses.
//!
//! The two row kinds both stop trusting a transcript once the model's
//! window is nearly full, replace the old stretch with a model-written summary
//! and keep the newest work intact. The wording of the summary request and the
//! shape of the replacement follow those two harnesses; the threshold and the
//! safety reserve live in `pearl_context::ContextBudget` so there is one policy
//! for every row.

use pearl_context::Meter;
use pearl_provider::{ChatMessage, Role, ToolSpec};

/// The normal row's rolling-summary envelope, currently copied from FreeHand.
pub(crate) const PREFIX: &str = crate::prompts::NORMAL_SUMMARY_PREFIX;
pub(crate) const SUFFIX: &str = crate::prompts::NORMAL_SUMMARY_SUFFIX;

/// The oneshot row's compact prompt, currently copied from mini-swe-agent.
pub(crate) const ONESHOT_SUMMARY_PROMPT: &str = crate::prompts::ONESHOT_SUMMARY_PROMPT;

/// The oneshot row's wrapper around the summary it receives, currently
/// copied from mini-swe-agent.
pub(crate) fn oneshot_summary_message(summary: &str) -> String {
    crate::prompts::oneshot_summary_message(summary)
}

/// The token weight of one message on the wire, in the meter's scale.
pub(crate) fn estimate_message(message: &ChatMessage, meter: &Meter) -> u32 {
    let mut tokens = meter.tokens(&message.content);
    if let Some(reasoning) = &message.reasoning_content {
        tokens = tokens.saturating_add(meter.tokens(reasoning));
    }
    for call in &message.tool_calls {
        tokens = tokens.saturating_add(meter.tokens(&call.function.name));
        tokens = tokens.saturating_add(meter.tokens(&call.function.arguments));
    }
    if let Some(id) = &message.tool_call_id {
        tokens = tokens.saturating_add(meter.tokens(id));
    }
    // FreeHand counts a picture as 4,800 tokens. The provider reports the true
    // number after the request; this estimate only decides when to compact.
    tokens = tokens.saturating_add(4_800u32.saturating_mul(message.image_parts.len() as u32));
    tokens
}

/// The token weight of every message in a request.
pub(crate) fn estimate_messages(messages: &[ChatMessage], meter: &Meter) -> u32 {
    messages
        .iter()
        .fold(0u32, |n, m| n.saturating_add(estimate_message(m, meter)))
}

/// The token weight of the tool schemas offered beside a request.
pub(crate) fn estimate_tools(tools: &[ToolSpec], meter: &Meter) -> u32 {
    tools.iter().fold(0u32, |n, tool| {
        n.saturating_add(meter.tokens(&tool.name))
            .saturating_add(meter.tokens(&tool.description))
            .saturating_add(meter.tokens(&tool.parameters.to_string()))
    })
}

/// The whole request's estimated size: system prompt, tools and conversation.
pub(crate) fn estimate_request(
    system: Option<&str>,
    tools: &[ToolSpec],
    messages: &[ChatMessage],
    meter: &Meter,
) -> u32 {
    let mut total = estimate_messages(messages, meter).saturating_add(estimate_tools(tools, meter));
    if let Some(system) = system {
        total = total.saturating_add(meter.tokens(system));
    }
    total
}

/// A prepared normal-row summary: the prefix that will be summarized, the
/// retained tail, and whether the retained tail starts partway through a task.
#[derive(Debug, Clone)]
pub(crate) struct NormalSummaryPreparation {
    pub summarized: Vec<ChatMessage>,
    pub kept: Vec<ChatMessage>,
    pub split: bool,
}

/// Split a conversation for normal-row rolling summarization.
///
/// The newest `keep_tokens` stay native, whole tool exchanges are never torn,
/// and an existing summary is updated rather than summarized twice. Returns
/// `None` when there is nothing old enough to replace. The summarized prefix
/// starts at message zero -- the previous summary included -- so the summary
/// request is an exact prefix of the conversation the provider just cached.
pub(crate) fn prepare_normal_history(
    messages: &[ChatMessage],
    keep_tokens: u32,
    meter: &Meter,
) -> Option<NormalSummaryPreparation> {
    let first_text = messages.first().map(|m| m.content.as_str()).unwrap_or("");
    let had_summary = first_text.starts_with(PREFIX) && first_text.ends_with(SUFFIX);
    let start = usize::from(had_summary);

    // A cut is valid only between complete turns: no tool result may lose the
    // assistant call that asked for it, and options keep the final exchange
    // attached to its answer.
    let mut pending: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut valid = Vec::new();
    for (i, message) in messages.iter().enumerate().skip(start) {
        let empty = pending.is_empty();
        // A boundary may open on a user turn or on an assistant turn,
        // including an assistant message that carries the tool calls whose
        // results follow it: cutting there keeps the whole group together.
        if empty && message.role != Role::Tool {
            valid.push(i);
        }
        for call in &message.tool_calls {
            pending.insert(call.id.clone());
        }
        if let Some(id) = &message.tool_call_id {
            pending.remove(id);
        }
    }
    if !pending.is_empty() {
        return None;
    }

    let mut total = 0u32;
    let mut target = messages.len();
    for i in (start..messages.len()).rev() {
        total = total.saturating_add(estimate_message(&messages[i], meter));
        target = i;
        if total >= keep_tokens {
            break;
        }
    }
    let cut = valid
        .iter()
        .copied()
        .filter(|i| *i > start && *i <= target)
        .last()?;

    let turn_start = (start..=cut)
        .filter(|i| is_user_turn(&messages[*i]))
        .last()
        .unwrap_or(start);
    let split = !is_user_turn(&messages[cut]) && turn_start < cut;
    Some(NormalSummaryPreparation {
        summarized: messages[..cut].to_vec(),
        kept: messages[cut..].to_vec(),
        split,
    })
}

fn is_user_turn(message: &ChatMessage) -> bool {
    message.role == Role::User
        && message.tool_call_id.is_none()
        && !message.content.starts_with("[harness]")
        && !message.content.starts_with(PREFIX)
}

/// The conversation and instruction one normal-row summary call carries.
///
/// The normal system prompt and the summarized prefix stay byte-for-byte the
/// same as the main conversation, so a provider's prefix cache can serve the
/// expensive part. Only the final instruction is new.
pub(crate) fn normal_summary_request(
    system: &str,
    summarized: Vec<ChatMessage>,
    split: bool,
) -> Vec<ChatMessage> {
    let mut messages = Vec::with_capacity(summarized.len() + 2);
    messages.push(ChatMessage::new(Role::System, system));
    messages.extend(summarized);
    messages.push(ChatMessage::new(
        Role::User,
        crate::prompts::normal_summary_instruction(split),
    ));
    messages
}

/// Put a summary in front of the kept tail, in the normal-row envelope.
pub(crate) fn replace_normal_history(summary: &str, kept: Vec<ChatMessage>) -> Vec<ChatMessage> {
    let mut out = Vec::with_capacity(kept.len() + 1);
    out.push(ChatMessage::new(
        Role::User,
        format!("{PREFIX}{summary}{SUFFIX}"),
    ));
    out.extend(kept);
    out
}

/// Whether a completion looks like a usable summary.
pub(crate) fn usable_summary(completion: &pearl_provider::Completion) -> Option<String> {
    if !completion.tool_calls.is_empty() {
        return None;
    }
    let text = completion.content.trim();
    (!text.is_empty()).then(|| text.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use pearl_provider::{Function, ToolCall};

    fn user(text: &str) -> ChatMessage {
        ChatMessage::new(Role::User, text)
    }

    fn call(id: &str, args: &str) -> ChatMessage {
        ChatMessage::assistant_calls(vec![ToolCall {
            id: id.into(),
            kind: "function".into(),
            function: Function {
                name: "bash".into(),
                arguments: args.into(),
            },
        }])
    }

    #[test]
    fn estimate_counts_content_calls_and_images() {
        let meter = Meter::new();
        let mut message = ChatMessage::new(Role::Assistant, "x".repeat(400));
        message.tool_calls.push(ToolCall {
            id: "c".into(),
            kind: "function".into(),
            function: Function {
                name: "bash".into(),
                arguments: "{\"command\":\"ls\"}".into(),
            },
        });
        message
            .image_parts
            .push(pearl_provider::ImagePart::new("1", "image/png", vec![0]));
        assert!(estimate_message(&message, &meter) > 4_800);
    }

    #[test]
    fn prepare_never_splits_a_call_from_its_result_and_keeps_recent_work() {
        let meter = Meter::new();
        let messages = vec![
            user(&"early ".repeat(500)),
            call("c1", "{}"),
            ChatMessage::tool_result("c1", "big output ".repeat(500)),
            ChatMessage::new(Role::Assistant, "done"),
            user("latest"),
            ChatMessage::new(Role::Assistant, "answer"),
        ];
        let prepared = prepare_normal_history(&messages, 40, &meter).unwrap();
        assert!(!prepared.kept.is_empty());
        // Kept tail never begins with an orphan tool result.
        assert_ne!(prepared.kept[0].role, Role::Tool);
        // The summarized prefix is an exact prefix of the conversation, so a
        // provider's prefix cache can serve it.
        assert_eq!(prepared.summarized, messages[..prepared.summarized.len()]);
    }

    #[test]
    fn a_previous_summary_stays_at_the_front_of_the_prefix() {
        let meter = Meter::new();
        let messages = vec![
            user(&format!("{PREFIX}old{SUFFIX}")),
            user(&"first stretch ".repeat(500)),
            ChatMessage::new(Role::Assistant, "first answer"),
            user("latest work"),
            ChatMessage::new(Role::Assistant, "latest answer"),
        ];
        let prepared = prepare_normal_history(&messages, 10, &meter).unwrap();
        assert!(
            prepared.summarized[0].content.starts_with(PREFIX),
            "the previous summary left the summarized prefix"
        );
        assert_eq!(prepared.summarized, messages[..prepared.summarized.len()]);
    }
}
