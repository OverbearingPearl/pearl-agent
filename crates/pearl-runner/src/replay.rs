//! replay --- the log turned back into the request it came from.
//!
//! A round sends the history as wire messages: one per entry the endpoint can
//! answer, with the tool rounds put in the order the endpoint expects. The same
//! pass collapses a settled row to the handover line it left, so a line pays
//! two messages per row rather than thirty rounds.

use pearl_core::{NodeId, Queue};
use pearl_log::{Entry, Role as EntryRole};
use pearl_provider::ImagePart;
use pearl_provider::{ChatMessage, Role, ToolCall};
use serde_json::Value;
use std::collections::{HashMap, HashSet};

/// The log as the request it came from. A message that asked for tools comes
/// back as a message that asked for tools, and a tool message comes back
/// answering the call it named -- a tool result with no id is not a message the
/// model can answer, and an endpoint says so out loud rather than guessing.
/// A log written before calls were recorded has neither: its announcement is
/// plain text and its tool messages name nothing, so those messages are
/// dropped. Replaying them would be sending an unanswered question and calling
/// it a conversation.
/// How many of the newest settled rows keep their answer. Older rows carry
/// only their request and handover line so a long-lived line and a wide
/// dispatch batch do not grow without bound.
const KEEP_FULL_SETTLED_ROWS: usize = 4;
/// The longest carried answer kept for a recent settled row.
const MAX_CARRIED_ANSWER_CHARS: usize = 4_000;

/// Replace a settled row's rounds with the line it left, inside the row: the
/// request it answered and (for the newest few rows) its clipped answer stay,
/// and everything between them -- the tool calls, outputs and checks -- becomes
/// one handover line. Entries are grouped by task id first, so interleaved
/// lines and dispatch members collapse too instead of leaking raw rounds.
pub(crate) fn collapsed(view: Vec<Entry>, handovers: &HashMap<String, String>) -> Vec<Entry> {
    let mut groups: Vec<(Option<String>, Vec<Entry>)> = Vec::new();
    let mut at: HashMap<String, usize> = HashMap::new();
    for entry in view {
        if let Some(task) = entry.task.clone() {
            if let Some(&index) = at.get(&task) {
                groups[index].1.push(entry);
            } else {
                at.insert(task.clone(), groups.len());
                groups.push((Some(task), vec![entry]));
            }
        } else {
            groups.push((None, vec![entry]));
        }
    }
    let settled_total = groups
        .iter()
        .filter(|(task, _)| {
            task.as_ref()
                .is_some_and(|task| handovers.contains_key(task))
        })
        .count();
    let mut settled_seen = 0usize;
    let mut out: Vec<Entry> = Vec::with_capacity(groups.len());
    for (task, run) in groups {
        let Some(task) = task else {
            out.extend(run);
            continue;
        };
        let Some(handover) = handovers.get(&task) else {
            out.extend(run);
            continue;
        };
        settled_seen += 1;
        let recent = settled_seen > settled_total.saturating_sub(KEEP_FULL_SETTLED_ROWS);
        let request = run.iter().position(|e| e.role == EntryRole::User);
        let answer = run.iter().rposition(|e| e.role == EntryRole::Assistant);
        if run.len() <= 2 {
            out.extend(run);
            continue;
        }
        match (request, answer) {
            (Some(request), Some(answer)) => {
                let answer_seq = run[answer].seq;
                let mut cells: Vec<Option<Entry>> = run.into_iter().map(Some).collect();
                let request = cells[request].take().expect("request present");
                let mut answer = cells[answer].take().expect("answer present");
                out.push(request);
                out.push(Entry::new(
                    answer_seq,
                    EntryRole::Handover,
                    handover.clone(),
                ));
                if recent {
                    clip_answer(&mut answer);
                    out.push(answer);
                }
            }
            _ => {
                let seq = run[0].seq;
                out.push(run.into_iter().next().expect("run is not empty"));
                out.push(Entry::new(seq, EntryRole::Handover, handover.clone()));
            }
        }
    }
    out
}

/// Keep a recent settled row's answer within a fixed character budget.
fn clip_answer(answer: &mut Entry) {
    let len = answer.content.chars().count();
    if len <= MAX_CARRIED_ANSWER_CHARS {
        return;
    }
    let head_chars = MAX_CARRIED_ANSWER_CHARS * 3 / 4;
    let tail_chars = MAX_CARRIED_ANSWER_CHARS - head_chars;
    let head: String = answer.content.chars().take(head_chars).collect();
    let tail: String = answer.content.chars().skip(len - tail_chars).collect();
    answer.content = format!(
        "{head}\n[... {} chars omitted from carried answer ...]\n{tail}",
        len - MAX_CARRIED_ANSWER_CHARS
    );
}

/// The pictures an entry put on the wire, and the names of any that could not
/// be read back. A missing file is said in the message rather than dropped in
/// silence: the model must know that `图1` names nothing.
pub(crate) fn image_parts(images: &[pearl_image::ImageRef]) -> (Vec<ImagePart>, Vec<String>) {
    let mut parts = Vec::new();
    let mut missing = Vec::new();
    for reference in images {
        match std::fs::read(&reference.path) {
            Ok(bytes) if reference.matches(&bytes) => parts.push(ImagePart::new(
                reference.label.clone(),
                reference.mime.as_str(),
                bytes,
            )),
            Ok(_) => missing.push(format!(
                "{} changed on disk since it was attached",
                reference.name
            )),
            Err(_) => missing.push(format!("{} is no longer on disk", reference.name)),
        }
    }
    (parts, missing)
}

fn wire_images(entry: &Entry) -> (Vec<ImagePart>, Vec<String>) {
    image_parts(&entry.images)
}

pub(crate) fn look_image(
    queue: &Queue,
    id: NodeId,
    args: &Value,
) -> Result<(String, Vec<pearl_image::ImageRef>, Vec<ImagePart>), String> {
    let label = args.get("label").and_then(Value::as_str);
    let name = args.get("name").and_then(Value::as_str);
    let found = queue.images(id).into_iter().find(|image| {
        label.is_some_and(|l| image.label == l) || name.is_some_and(|n| image.name == n)
    });
    let Some(reference) = found else {
        return Err(String::from(
            "no picture on this row has that label or name",
        ));
    };
    let bytes = std::fs::read(&reference.path)
        .map_err(|_| format!("{} is no longer on disk", reference.name))?;
    if !reference.matches(&bytes) {
        return Err(format!(
            "{} changed on disk since it was attached",
            reference.name
        ));
    }
    let said = format!("looked at 图{} {}", reference.label, reference.name);
    let part = ImagePart::new(reference.label.clone(), reference.mime.as_str(), bytes);
    Ok((said, vec![reference], vec![part]))
}

pub(crate) fn request_images(messages: &[ChatMessage]) -> u32 {
    messages
        .iter()
        .fold(0u32, |n, m| n.saturating_add(m.image_parts.len() as u32))
}

pub(crate) fn with_missing(content: String, missing: Vec<String>) -> String {
    if missing.is_empty() {
        return content;
    }
    let note = format!("[pictures not sent: {}]", missing.join("; "));
    if content.trim().is_empty() {
        note
    } else {
        format!("{content}\n{note}")
    }
}

/// What replay needs to know before it can build a single message: which
/// system entry is the current one, which tool calls were answered or asked,
/// and the parsed calls each entry carries. Parsing the JSON once here means
/// the message pass never parses it a second time, and the borrowed replay
/// path does not have to copy the whole history just to own its strings.
struct ReplayPlan {
    newest_system: Option<u64>,
    answered: HashSet<String>,
    asked: HashSet<String>,
    parsed: Vec<(usize, Vec<ToolCall>)>,
}

impl ReplayPlan {
    fn build(entries: &[Entry]) -> Self {
        let mut newest_system = None;
        let mut answered = HashSet::new();
        let mut asked = HashSet::new();
        let mut parsed = Vec::new();
        for (at, entry) in entries.iter().enumerate() {
            if entry.role == EntryRole::System {
                newest_system = Some(entry.seq);
            }
            if let Some(call) = &entry.call {
                answered.insert(call.clone());
            }
            if let Some(raw) = entry.calls.as_deref()
                && let Ok(calls) = serde_json::from_str::<Vec<ToolCall>>(raw)
            {
                for call in &calls {
                    asked.insert(call.id.clone());
                }
                if !calls.is_empty() {
                    parsed.push((at, calls));
                }
            }
        }
        Self {
            newest_system,
            answered,
            asked,
            parsed,
        }
    }
}

/// Whether an entry is human bookkeeping rather than conversation. Only the
/// newest system entry survives; an older one would compete with it.
fn skipped(entry: &Entry, newest_system: Option<u64>) -> bool {
    entry.role == EntryRole::Reasoning
        || entry.role == EntryRole::Queue
        || (entry.role == EntryRole::System && newest_system != Some(entry.seq))
}

/// Put every tool round on the wire the way an endpoint expects it: an
/// assistant message with calls is followed immediately by one tool message
/// per call, in call order. Results logged out of order are put back in order;
/// calls with no result, orphan results and duplicate results are dropped. An
/// assistant message whose calls all disappear keeps its prose as ordinary
/// text, and loses its calls.
///
/// The same normal form is applied to replayed history and to the messages
/// built while a round runs, so a line cannot be poisoned by a round whose
/// results landed in a different order from its calls.
pub(crate) fn normalize_tool_pairs(messages: Vec<ChatMessage>) -> Vec<ChatMessage> {
    // Most rounds carry no calls at all. Normalizing those would copy every
    // message into a second vector only to move it back unchanged.
    if messages
        .iter()
        .all(|message| message.role != Role::Tool && message.tool_calls.is_empty())
    {
        return messages;
    }
    let mut out = Vec::with_capacity(messages.len());
    let mut iter = messages.into_iter().peekable();
    while let Some(message) = iter.next() {
        if message.role == Role::Tool {
            // A tool result is meaningful only directly after the assistant
            // message that asked for it. Outside that place it is an orphan.
            continue;
        }
        if message.role != Role::Assistant || message.tool_calls.is_empty() {
            out.push(message);
            continue;
        }
        // The contiguous run of results that followed this assistant message.
        let mut results = HashMap::new();
        while iter.peek().is_some_and(|next| next.role == Role::Tool) {
            let next = iter.next().expect("peeked a tool message");
            if let Some(id) = next.tool_call_id.clone() {
                // Keep the first result for each id; a duplicate is noise.
                results.entry(id).or_insert(next);
            }
        }
        // Keep only the calls that have a result, in the order the assistant
        // asked for them, and answer them in that same order.
        let mut seen = HashSet::new();
        let mut calls = Vec::with_capacity(message.tool_calls.len());
        for call in message.tool_calls {
            if seen.insert(call.id.clone()) && results.contains_key(&call.id) {
                calls.push(call);
            }
        }
        if calls.is_empty() {
            if !message.content.trim().is_empty() {
                out.push(ChatMessage::new(message.role, message.content));
            }
            continue;
        }
        let mut assistant = ChatMessage::assistant_calls(calls.clone());
        assistant.content = message.content;
        // DeepSeek thinking mode requires `reasoning_content` on an assistant
        // tool-call turn. When a caller supplied it, keep it through the
        // normalization; when it is absent the provider fills the empty
        // string on the wire at no prompt cost.
        assistant.reasoning_content = message.reasoning_content;
        out.push(assistant);
        for call in calls {
            if let Some(result) = results.remove(&call.id) {
                out.push(result);
            }
        }
    }
    out
}

/// Replay a log slice into the wire messages a round sends. The slice is
/// borrowed, so the entries are not cloned wholesale; each surviving message
/// takes only the text it needs.
pub fn replay(entries: &[Entry]) -> Vec<ChatMessage> {
    let ReplayPlan {
        newest_system,
        answered,
        asked,
        parsed,
    } = ReplayPlan::build(entries);
    let mut parsed = parsed.into_iter().peekable();
    let mut messages = Vec::with_capacity(entries.len());
    for (at, entry) in entries.iter().enumerate() {
        let calls = parsed
            .next_if(|(index, _)| *index == at)
            .map(|(_, calls)| calls);
        if skipped(entry, newest_system) {
            continue;
        }
        if entry.role == EntryRole::Tool {
            let Some(call) = entry.call.as_deref() else {
                continue;
            };
            if asked.contains(call) {
                messages.push(tool_message(entry, call.to_owned()));
            }
            continue;
        }
        match calls.filter(|calls| !calls.is_empty()) {
            Some(calls) => {
                let calls: Vec<ToolCall> = calls
                    .into_iter()
                    .filter(|call| answered.contains(call.id.as_str()))
                    .collect();
                if calls.is_empty() {
                    if !entry.content.trim().is_empty() {
                        messages.push(ChatMessage::new(
                            provider_role(entry.role),
                            entry.content.clone(),
                        ));
                    }
                } else {
                    let mut assistant = ChatMessage::assistant_calls(calls);
                    assistant.content = entry.content.clone();
                    messages.push(assistant);
                }
            }
            None => {
                if let Some(message) =
                    plain_message(entry.role, &entry.images, entry.content.clone())
                {
                    messages.push(message);
                }
            }
        }
    }
    if asked.is_empty() {
        messages
    } else {
        normalize_tool_pairs(messages)
    }
}

/// The same replay, taking ownership of entries so their text moves into the
/// wire messages instead of being copied once more.
pub fn replay_owned(entries: Vec<Entry>) -> Vec<ChatMessage> {
    let ReplayPlan {
        newest_system,
        answered,
        asked,
        parsed,
    } = ReplayPlan::build(&entries);
    let mut parsed = parsed.into_iter().peekable();
    let mut messages = Vec::with_capacity(entries.len());
    for (at, entry) in entries.into_iter().enumerate() {
        let calls = parsed
            .next_if(|(index, _)| *index == at)
            .map(|(_, calls)| calls);
        if skipped(&entry, newest_system) {
            continue;
        }
        if entry.role == EntryRole::Tool {
            let Some(call) = entry.call.as_deref() else {
                continue;
            };
            if asked.contains(call) {
                messages.push(tool_message(&entry, call.to_owned()));
            }
            continue;
        }
        match calls.filter(|calls| !calls.is_empty()) {
            Some(calls) => {
                let calls: Vec<ToolCall> = calls
                    .into_iter()
                    .filter(|call| answered.contains(call.id.as_str()))
                    .collect();
                if calls.is_empty() {
                    if !entry.content.trim().is_empty() {
                        messages.push(ChatMessage::new(provider_role(entry.role), entry.content));
                    }
                } else {
                    let mut assistant = ChatMessage::assistant_calls(calls);
                    assistant.content = entry.content;
                    messages.push(assistant);
                }
            }
            None => {
                if let Some(message) = plain_message(entry.role, &entry.images, entry.content) {
                    messages.push(message);
                }
            }
        }
    }
    if asked.is_empty() {
        messages
    } else {
        normalize_tool_pairs(messages)
    }
}

/// One ordinary text message, with its pictures and the note for any picture
/// that is gone from disk. Empty text with no pictures is no message at all.
fn plain_message(
    role: EntryRole,
    images: &[pearl_image::ImageRef],
    content: String,
) -> Option<ChatMessage> {
    let (parts, missing) = if images.is_empty() {
        (Vec::new(), Vec::new())
    } else {
        image_parts(images)
    };
    let text = with_missing(content, missing);
    (!text.trim().is_empty() || !parts.is_empty())
        .then(|| ChatMessage::new(provider_role(role), text).with_images(parts))
}

/// A tool result answering `call`, truncated and carrying its pictures.
fn tool_message(entry: &Entry, call: String) -> ChatMessage {
    let (parts, missing) = if entry.images.is_empty() {
        (Vec::new(), Vec::new())
    } else {
        wire_images(entry)
    };
    ChatMessage::tool_result(call, with_missing(entry.content.clone(), missing)).with_images(parts)
}

fn provider_role(role: EntryRole) -> Role {
    match role {
        EntryRole::System => Role::System,
        EntryRole::User => Role::User,
        EntryRole::Note => Role::User,
        EntryRole::Assistant => Role::Assistant,
        EntryRole::Reasoning => Role::Assistant,
        EntryRole::Tool => Role::Tool,
        EntryRole::Launch => Role::System,
        EntryRole::Handover => Role::User,
        EntryRole::Queue | EntryRole::Bill | EntryRole::Usage => Role::System,
    }
}

#[cfg(test)]
mod image_replay_tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn given_a_logged_picture_when_the_history_is_replayed_then_the_request_carries_pixels() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("shot.png");
        std::fs::write(&path, b"Man").unwrap();
        let reference = pearl_image::ImageRef::new("1", &path, b"Man").unwrap();
        let entry = Entry::new(1, EntryRole::User, "why 图1?").with_images(vec![reference]);

        let messages = replay(&[entry]);

        assert_eq!(messages.len(), 1);
        assert_eq!(messages[0].content, "why 图1?");
        assert_eq!(messages[0].image_parts.len(), 1);
        assert_eq!(
            messages[0].image_parts[0].data_url(),
            "data:image/png;base64,TWFu"
        );
    }

    #[test]
    fn given_a_picture_on_the_row_when_the_model_looks_at_it_by_label_then_pixels_come_back() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("shot.png");
        std::fs::write(&path, b"Man").unwrap();
        let queue = Queue::new();
        let (id, _) = queue.append("look at this");
        let reference = pearl_image::ImageRef::new("1", &path, b"Man").unwrap();
        queue.attach_images(id, vec![reference]).unwrap();

        let (said, refs, parts) = look_image(&queue, id, &json!({"label":"1"})).unwrap();

        assert_eq!(said, "looked at 图1 shot.png");
        assert_eq!(refs.len(), 1);
        assert_eq!(parts[0].data_url(), "data:image/png;base64,TWFu");
    }

    #[test]
    fn given_a_picture_that_was_deleted_when_the_history_is_replayed_then_the_request_says_so() {
        let reference = pearl_image::ImageRef::new("1", "/no/such/shot.png", b"Man").unwrap();
        let entry = Entry::new(1, EntryRole::User, "why 图1?").with_images(vec![reference]);

        let messages = replay(&[entry]);

        assert_eq!(messages[0].image_parts.len(), 0);
        assert!(
            messages[0]
                .content
                .contains("shot.png is no longer on disk")
        );
    }
}

#[cfg(test)]
mod collapse_tests {
    use super::*;

    fn entry(seq: u64, role: EntryRole, task: &str, content: &str) -> Entry {
        let mut entry = Entry::new(seq, role, content);
        entry.task = Some(task.to_string());
        entry
    }

    #[test]
    fn given_interleaved_tasks_when_collapsed_then_each_task_collapses_whole() {
        let entries = vec![
            entry(1, EntryRole::User, "a", "task a"),
            entry(2, EntryRole::Assistant, "a", "calling"),
            entry(3, EntryRole::User, "b", "task b"),
            entry(4, EntryRole::Assistant, "b", "calling"),
            entry(5, EntryRole::Tool, "a", "output a"),
            entry(6, EntryRole::Assistant, "a", "answer a"),
            entry(7, EntryRole::Tool, "b", "output b"),
            entry(8, EntryRole::Assistant, "b", "answer b"),
        ];
        let mut handovers = HashMap::new();
        handovers.insert(String::from("a"), String::from("handover a"));
        handovers.insert(String::from("b"), String::from("handover b"));

        let collapsed = collapsed(entries, &handovers);

        assert!(
            collapsed.iter().all(|entry| entry.role != EntryRole::Tool),
            "interleaved raw rounds survived: {collapsed:?}"
        );
        assert_eq!(
            collapsed
                .iter()
                .filter(|entry| entry.role == EntryRole::Handover)
                .count(),
            2,
            "each task must collapse to one handover: {collapsed:?}"
        );
        assert!(collapsed.iter().any(|entry| entry.content == "answer a"));
        assert!(collapsed.iter().any(|entry| entry.content == "answer b"));
    }

    #[test]
    fn given_many_settled_rows_when_collapsed_then_old_answers_drop_and_recent_ones_clip() {
        let mut entries = Vec::new();
        let mut handovers = HashMap::new();
        let mut seq = 1u64;
        for n in 0..6u32 {
            let task = format!("task-{n}");
            let answer = if n == 5 {
                "x".repeat(MAX_CARRIED_ANSWER_CHARS * 2)
            } else {
                format!("answer {n}")
            };
            entries.push(entry(seq, EntryRole::User, &task, &format!("do {n}")));
            seq += 1;
            entries.push(entry(seq, EntryRole::Assistant, &task, "calling"));
            seq += 1;
            entries.push(entry(seq, EntryRole::Tool, &task, "output"));
            seq += 1;
            entries.push(entry(seq, EntryRole::Assistant, &task, &answer));
            seq += 1;
            handovers.insert(task, format!("handover {n}"));
        }

        let collapsed = collapsed(entries, &handovers);

        assert!(
            !collapsed
                .iter()
                .any(|entry| entry.content == "answer 0" || entry.content == "answer 1"),
            "the oldest answers were still carried: {collapsed:?}"
        );
        assert!(
            collapsed.iter().any(|entry| entry.content == "answer 2"),
            "a recent answer was dropped: {collapsed:?}"
        );
        let clipped = collapsed
            .iter()
            .find(|entry| entry.content.starts_with("xxxx"))
            .expect("the large recent answer was dropped");
        assert!(
            clipped
                .content
                .contains("chars omitted from carried answer"),
            "the large recent answer was not clipped"
        );
        assert!(
            clipped.content.chars().count() < MAX_CARRIED_ANSWER_CHARS + 200,
            "the clip did not bound the answer"
        );
    }
}
