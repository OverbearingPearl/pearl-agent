//! flows --- the two agent loops, one per row kind.
//!
//! A normal (`a`/`i`) task row currently runs a FreeHand-derived loop: one
//! system prompt built from `prompt.md`, an editable `transcript.json`, bash
//! and the product's own tools, status lines after turns, and a reply with no
//! tool calls as the end. A oneshot (`o`) row currently runs a
//! mini-swe-agent-derived loop: one bash tool, the instance prompt, JSON
//! observations, format-error retries and the sentinel submission. The
//! upstream shape is the starting point, not a permanent contract.
//! Both share the queue, worktree and billing machinery and the fixed context
//! budget in `pearl_context`.

use crate::compaction;
use crate::facts;
use crate::ground;
use crate::oneshot;
use crate::progress::Reminder;
use crate::replay::{look_image, normalize_tool_pairs, request_images};
use crate::runner::{EMPTY_REPLY_DELAY_MS, MAX_NORMAL_TURNS, Runner, RunnerError, StreamTiming};
use crate::runner::{act, clip_said, outcome_of, retryable_provider_error, round_turns, work};
use pearl_context::{ContextBudget, SAFETY_TOKENS, estimate_text, window_from_overflow};
use pearl_core::NodeId;
use pearl_log::Role as EntryRole;
use pearl_provider::{
    ChatMessage, Completion, CompletionRequest, ImagePart, Provider, ProviderError, RefusalKind,
    Role, ToolSpec,
};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::time::Instant;

/// Counters for one row's status line and ceiling checks.
#[derive(Debug, Default, Clone)]
struct RowTotals {
    turns: usize,
    input: u64,
    cached: u64,
    output: u64,
    cost_nano_usd: Option<u64>,
    cost_known: bool,
    last_context: u32,
}

impl RowTotals {
    fn new() -> Self {
        Self {
            cost_known: true,
            ..Self::default()
        }
    }

    fn add(&mut self, usage: pearl_provider::Usage) {
        self.turns += 1;
        self.input = self.input.saturating_add(u64::from(usage.prompt_tokens));
        self.cached = self
            .cached
            .saturating_add(u64::from(usage.cached_tokens.min(usage.prompt_tokens)));
        self.output = self
            .output
            .saturating_add(u64::from(usage.completion_tokens));
        match usage.cost_nano_usd {
            Some(cost) => {
                self.cost_nano_usd = Some(self.cost_nano_usd.unwrap_or(0).saturating_add(cost));
            }
            None => self.cost_known = false,
        }
        self.last_context = usage.prompt_tokens;
    }

    fn cost_usd(&self) -> Option<f64> {
        (self.cost_known && self.cost_nano_usd.is_some())
            .then(|| self.cost_nano_usd.unwrap_or(0) as f64 / 1_000_000_000.0)
    }
}

/// What one normal-row tool call returned before it is put on the wire.
struct ToolResult {
    content: String,
    images: Vec<ImagePart>,
    /// Picture references written to the log beside the answer. The wire
    /// carries decoded parts; the log keeps only the references so a replay
    /// can send the same pixels without copying the file.
    log_images: Vec<pearl_image::ImageRef>,
    outcome: Option<pearl_cost::RoundOutcome>,
    notice: Option<String>,
    raw_for_log: Option<pearl_tools::ToolOutput>,
}

impl ToolResult {
    fn text(content: String) -> Self {
        Self {
            content,
            images: Vec::new(),
            log_images: Vec::new(),
            outcome: None,
            notice: None,
            raw_for_log: None,
        }
    }
}

impl<P: Provider + Sync> Runner<P> {
    /// Put one answered request on the row's bill.
    ///
    /// The two loops name their work differently (`work` for a normal round,
    /// a format-error line for a failed oneshot parse) and only a round that
    /// ran tools carries turns, but everything the bill itself is told -- the
    /// usage, the time it took, the model asked, the images in the request,
    /// the thought and the turns -- is read off the request and the
    /// completion the same way in both, so it is read here once.
    fn bill_round(
        &mut self,
        id: NodeId,
        request: &CompletionRequest,
        completion: &Completion,
        elapsed_ms: u64,
        timing: Option<StreamTiming>,
        note: String,
        turns: Vec<pearl_cost::Turn>,
    ) {
        self.learn(
            id,
            &request.messages,
            completion.usage,
            elapsed_ms,
            timing,
            note,
            &request.model,
            request_images(&request.messages),
            completion
                .reasoning
                .as_deref()
                .map(estimate_text)
                .unwrap_or(0),
            completion.reasoning.clone(),
            turns,
        );
    }

    /// The tools one request offers. A normal row keeps Pearl's product tools
    /// and host tools; a oneshot row exposes only the single bash tool
    /// (currently following mini-swe-agent).
    pub(crate) fn request_specs(&self) -> Vec<ToolSpec> {
        if self.row_oneshot.is_some() {
            vec![oneshot::bash_spec()]
        } else {
            self.all_specs()
        }
    }

    /// The system prompt for a normal row, frozen when the row starts so the
    /// static prefix stays byte-identical across the row's turns.
    fn normal_system(&self, root: &Path, transcript: &Path, specs: &[ToolSpec]) -> String {
        ground::words_for_tools(
            root,
            transcript,
            self.settings.dialect(),
            specs,
            self.surface_read().is_some(),
        )
    }

    /// The context estimate for one request, in the meter's scale.
    fn context_estimate(
        &self,
        system: Option<&str>,
        specs: &[ToolSpec],
        messages: &[ChatMessage],
    ) -> u32 {
        compaction::estimate_request(system, specs, messages, &self.meter)
    }

    /// Write `transcript.json` and return the exact bytes written, so the next
    /// turn can tell whether somebody edited the file through bash.
    fn write_transcript(
        &self,
        path: &Path,
        messages: &[ChatMessage],
    ) -> Result<Vec<u8>, RunnerError> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| RunnerError::Record(format!("transcript: {e}")))?;
        }
        let file = json!({
            "items": messages.iter().map(message_to_transcript).collect::<Vec<_>>(),
        });
        let mut raw = serde_json::to_vec_pretty(&file)
            .map_err(|e| RunnerError::Record(format!("transcript: {e}")))?;
        raw.push(b'\n');
        std::fs::write(path, &raw).map_err(|e| RunnerError::Record(format!("transcript: {e}")))?;
        Ok(raw)
    }

    /// Adopt an external edit to `transcript.json` before the next call. A
    /// malformed edit is said in a notice and the previous transcript is kept;
    /// the file is never overwritten before the model has had its next turn.
    fn adopt_transcript_edit(
        &mut self,
        id: NodeId,
        path: &Path,
        messages: &mut Vec<ChatMessage>,
        last_written: &mut Vec<u8>,
    ) {
        let Ok(raw) = std::fs::read(path) else {
            return;
        };
        if raw == *last_written {
            return;
        }
        match messages_from_transcript(&raw) {
            Ok(mut edited) => {
                // System prompt is always built fresh, not kept in the file.
                edited.retain(|message| message.role != Role::System);
                if edited.is_empty() {
                    let _ = self.noticed(
                        id,
                        0,
                        "transcript: the edit left no messages; the previous transcript is used",
                    );
                    *last_written = raw;
                    return;
                }
                let before = messages.len();
                let after = edited.len();
                *messages = edited;
                *last_written = raw;
                let _ = self.noticed(
                    id,
                    0,
                    format!(
                        "transcript: loaded your edited transcript.json ({before} -> {after} items)"
                    ),
                );
            }
            Err(why) => {
                let _ = self.noticed(
                    id,
                    0,
                    format!(
                        "transcript: transcript.json was edited but could not be loaded ({why}); the previous transcript is used"
                    ),
                );
                *last_written = raw;
            }
        }
    }

    /// Adopt an edit to the transcript made by a tool during the turn. The
    /// current turn's assistant call and tool results are appended after the
    /// edited history, so a model cannot edit away the answer it waits for.
    fn adopt_transcript_edit_mid_turn(
        &mut self,
        id: NodeId,
        path: &Path,
        messages: &mut Vec<ChatMessage>,
        last_written: &mut Vec<u8>,
        turn_start: usize,
    ) {
        let Ok(raw) = std::fs::read(path) else {
            return;
        };
        if raw == *last_written {
            return;
        }
        match messages_from_transcript(&raw) {
            Ok(mut edited) => {
                edited.retain(|message| message.role != Role::System);
                if edited.is_empty() {
                    let _ = self.noticed(
                        id,
                        0,
                        "transcript: the edit left no messages; the previous transcript is used",
                    );
                    *last_written = raw;
                    return;
                }
                let tail: Vec<ChatMessage> = messages.iter().skip(turn_start).cloned().collect();
                let before = messages.len();
                edited.extend(tail);
                *messages = edited;
                *last_written = raw;
                let _ = self.noticed(
                    id,
                    0,
                    format!(
                        "transcript: loaded your edited transcript.json ({before} -> {} items)",
                        messages.len()
                    ),
                );
            }
            Err(why) => {
                let _ = self.noticed(
                    id,
                    0,
                    format!(
                        "transcript: transcript.json was edited but could not be loaded ({why}); the previous transcript is used"
                    ),
                );
                *last_written = raw;
            }
        }
    }

    /// Notice and record that the fixed context threshold has been reached.
    fn context_alert(&mut self, id: NodeId, round: usize, tokens: u32, budget: &ContextBudget) {
        let pct = budget.percent(tokens);
        let _ = self.noticed(
            id,
            round,
            format!(
                "context: {tokens} of {} tokens ({pct}%) reached the fixed compression threshold (90% or window - 20k safety; compress at {} tokens)",
                budget.window, budget.compress_at
            ),
        );
        let _ = self.queue.note(
            id,
            format!("context {pct}%: reached the fixed compression threshold"),
        );
    }

    /// Keep the transcript archive the normal row writes before replacing
    /// history (currently following FreeHand).
    fn archive_transcript(
        &self,
        session: &Path,
        turn: usize,
        messages: &[ChatMessage],
    ) -> Option<PathBuf> {
        let dir = session.join("log").join("outputs");
        std::fs::create_dir_all(&dir).ok()?;
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .ok()?
            .as_nanos();
        let path = dir.join(format!("compaction-{turn:04}-{stamp}.json"));
        let file = json!({"items": messages.iter().map(message_to_transcript).collect::<Vec<_>>()});
        let raw = serde_json::to_vec_pretty(&file).ok()?;
        std::fs::write(&path, raw).ok()?;
        Some(path)
    }

    /// Summarize older normal-row history when the fixed threshold is reached.
    ///
    /// Returns the replacement transcript on success, `None` when there is
    /// nothing to compact or the summary did not reduce the request. The
    /// caller records the alert either way and keeps the original history when
    /// this returns `None`.
    #[allow(clippy::too_many_arguments)]
    async fn compact_normal_history(
        &mut self,
        id: NodeId,
        system: &str,
        specs: &[ToolSpec],
        messages: &[ChatMessage],
        budget: ContextBudget,
        session: &Path,
        turn: usize,
        model: &str,
        root: Option<&Path>,
    ) -> Result<Option<Vec<ChatMessage>>, RunnerError> {
        let keep = SAFETY_TOKENS.min(budget.window / 2);
        let Some(prepared) = compaction::prepare_normal_history(messages, keep, &self.meter) else {
            let _ = self.noticed(
                id,
                turn,
                "context: history is at the threshold but there is not enough old work to summarize yet",
            );
            return Ok(None);
        };
        let before = self.context_estimate(Some(system), specs, messages);
        let request_messages =
            compaction::normal_summary_request(system, prepared.summarized.clone(), prepared.split);
        let request = CompletionRequest {
            model: model.to_string(),
            messages: request_messages.clone(),
            tools: specs.to_vec(),
            effort: self.row_effort(self.is_commit_handoff(id)),
            summary: None,
            dialect: self.row_dialect(),
            window: budget.window,
        };
        let began = Instant::now();
        let (completion, timing, streamed) = match self.ask_with_retry(id, &request).await {
            Ok(answer) => answer,
            Err(error) => {
                let _ = self.noticed(
                    id,
                    turn,
                    format!("context: the summary request failed ({error}); keeping the original history"),
                );
                return Ok(None);
            }
        };
        self.keep_thinking(id, &completion, streamed.as_deref())?;
        let note = format!("context summary: {}", clip_said(&completion.content, 80));
        self.bill_round(
            id,
            &request,
            &completion,
            began.elapsed().as_millis() as u64,
            timing,
            note,
            Vec::new(),
        );
        let Some(summary) = compaction::usable_summary(&completion) else {
            let _ = self.noticed(
                id,
                turn,
                "context: the model returned no usable summary; keeping the original history",
            );
            return Ok(None);
        };
        let replacement = compaction::replace_normal_history(&summary, prepared.kept);
        let after = self.context_estimate(Some(system), specs, &replacement);
        if summary.trim().is_empty() || after >= before {
            let _ = self.noticed(
                id,
                turn,
                format!(
                    "context: the summary would not shrink the request ({before} -> {after} tokens); keeping the original history"
                ),
            );
            return Ok(None);
        }
        let archive = self.archive_transcript(session, turn, messages);
        let _ = self.noticed(
            id,
            turn,
            format!(
                "context: summarized {} messages into one summary ({before} -> {after} tokens){}",
                messages.len(),
                archive
                    .as_ref()
                    .map(|p| format!("; archived at {}", p.display()))
                    .unwrap_or_default()
            ),
        );
        let _ = root;
        Ok(Some(replacement))
    }

    /// Run a normal (`a`/`i`) task row in the normal-row loop: system prompt
    /// currently taken from FreeHand's `prompt.md`, editable transcript, tools,
    /// status lines and an answer-without-tools ending.
    pub(crate) async fn run_normal_row(
        &mut self,
        id: NodeId,
        title: &str,
        row_root: Option<&Path>,
    ) -> Result<(), RunnerError> {
        let root = row_root
            .map(Path::to_path_buf)
            .or_else(|| self.root.clone())
            .unwrap_or_else(|| PathBuf::from("."));
        let session = self.row_session_dir(id);
        let transcript_path = self.transcript_path(id);
        self.transcript = Some(transcript_path.clone());
        let specs = self.request_specs();
        let system = self.normal_system(&root, &transcript_path, &specs);
        let mut messages = self.seed_messages(id)?;
        // The task just written to the log is the last user turn; make sure
        // the transcript starts with it even when the view read did not yet
        // see the append.
        if !messages
            .iter()
            .rev()
            .any(|m| m.role == Role::User && m.content == title)
        {
            messages.push(ChatMessage::new(Role::User, title.to_string()));
        }
        let mut last_written = self.write_transcript(&transcript_path, &messages)?;
        let started = Instant::now();
        // FreeHand's progress updates are for a person watching the surface;
        // a headless launch gets neither the paragraph nor silence reminders.
        let live = self.surface_read().is_some();
        let mut progress = live.then(|| Reminder::new(started));
        let mut totals = RowTotals::new();
        let mut empty_replies = 0usize;
        let mut overflowed = false;
        let mut effort_taught = false;
        let mut turns = 0usize;
        let mut last_prompt = 0u32;

        loop {
            if turns >= MAX_NORMAL_TURNS {
                let said = format!("stopped: normal row max_turns={MAX_NORMAL_TURNS} reached");
                self.store.append(EntryRole::Assistant, said.clone())?;
                self.queue.fail(id, said)?;
                return Ok(());
            }
            if self.halted(id) {
                self.store.append(
                    EntryRole::User,
                    "[the human cancelled this task: everything above it is work in progress, not an answer]",
                )?;
                return Ok(());
            }
            for message in self.read_steering(id)? {
                messages.push(message);
            }
            self.adopt_transcript_edit(id, &transcript_path, &mut messages, &mut last_written);
            if let Some(progress) = progress.as_mut()
                && let Some(note) = progress.note(Instant::now())
            {
                messages.push(ChatMessage::new(Role::User, note));
                last_written = self.write_transcript(&transcript_path, &messages)?;
            }
            turns += 1;
            let budget = self.row_context_budget();
            let model = self.row_model();

            // The fixed policy: summarize at the earlier of 90% and the 20k
            // safety line, then send the compacted transcript.
            let mut estimate = self.context_estimate(Some(&system), &specs, &messages);
            if budget.reached(estimate) {
                self.context_alert(id, turns, estimate, &budget);
                if let Some(replacement) = self
                    .compact_normal_history(
                        id,
                        &system,
                        &specs,
                        &messages,
                        budget,
                        &session,
                        turns,
                        &model,
                        Some(&root),
                    )
                    .await?
                {
                    messages = replacement;
                    last_written = self.write_transcript(&transcript_path, &messages)?;
                    estimate = self.context_estimate(Some(&system), &specs, &messages);
                    if budget.over(estimate) {
                        let _ = self.noticed(
                            id,
                            turns,
                            format!(
                                "context: {estimate} tokens is still over the threshold after summarizing"
                            ),
                        );
                    }
                }
            }

            let mut request_messages = Vec::with_capacity(messages.len() + 1);
            request_messages.push(ChatMessage::new(Role::System, system.clone()));
            request_messages.extend(messages.iter().cloned());
            let request = CompletionRequest {
                model: model.clone(),
                messages: request_messages.clone(),
                tools: specs.clone(),
                effort: self.row_effort(self.is_commit_handoff(id)),
                summary: None,
                dialect: self.row_dialect(),
                window: budget.window,
            };
            let began = Instant::now();
            self.queue.round_began(id, began);
            let _ = self.queue.note(id, "asking the model");
            let (completion, timing, streamed) = match self.ask_with_retry(id, &request).await {
                Ok(answer) => answer,
                Err(ProviderError::Refused {
                    status,
                    kind: RefusalKind::ThinkingField | RefusalKind::ThinkingRung,
                    ..
                }) if !effort_taught => {
                    effort_taught = true;
                    // A oneshot row files its refusal against its own endpoint:
                    // the bar's ladder is not the one this row was refused on.
                    let said = if self.row_oneshot.is_some() {
                        self.settings.refuse_the_field_for_oneshot()
                    } else if self.row_effort(self.is_commit_handoff(id)).is_some() {
                        self.settings.refuse_the_field()
                    } else {
                        String::from("the endpoint refused the thinking field")
                    };
                    self.row_went_auto();
                    let _ = self
                        .queue
                        .note(id, format!("refused ({status}): {said}, retrying"));
                    turns = turns.saturating_sub(1);
                    continue;
                }
                Err(ProviderError::Refused {
                    status,
                    message,
                    kind: RefusalKind::ContextOverflow,
                    ..
                }) => {
                    if !overflowed {
                        overflowed = true;
                        if let Some(learned) = window_from_overflow(&message, budget.window) {
                            self.learned_window = Some(learned);
                        }
                        let _ = self.noticed(
                            id,
                            turns,
                            format!(
                                "context: the endpoint refused the request as too long ({status}); trying one forced summary"
                            ),
                        );
                        let forced_budget = self.row_context_budget();
                        if let Some(replacement) = self
                            .compact_normal_history(
                                id,
                                &system,
                                &specs,
                                &messages,
                                forced_budget,
                                &session,
                                turns,
                                &model,
                                Some(&root),
                            )
                            .await?
                        {
                            messages = replacement;
                            last_written = self.write_transcript(&transcript_path, &messages)?;
                            turns = turns.saturating_sub(1);
                            continue;
                        }
                    }
                    let window = self.row_context_budget().window;
                    let said = format!(
                        "the context no longer fits the model's window of {window} tokens (last request: {last_prompt} tokens before this turn)"
                    );
                    self.queue.fail(id, said)?;
                    return Ok(());
                }
                Err(error) => {
                    let said = format!("provider: {error}");
                    // A failure the ladder could not outlast is either the
                    // world's (a socket that never came back) or the endpoint's
                    // answer that this request will never get (ADR 237). Only
                    // the first goes on with the conversation; a refusal the
                    // endpoint meant starts over, because replaying it would
                    // only refuse again.
                    if retryable_provider_error(&error) {
                        self.queue.fail_environment(id, said)?;
                    } else {
                        self.queue.fail(id, said)?;
                    }
                    return Ok(());
                }
            };
            let elapsed_ms = began.elapsed().as_millis() as u64;
            let note = work(&completion, Some(&root));
            self.keep_thinking(id, &completion, streamed.as_deref())?;
            if self.halted(id) {
                self.store.append(
                    EntryRole::User,
                    "[the human cancelled this task while the model was answering: the answer above was not kept]",
                )?;
                return Ok(());
            }

            // A completed response with neither words nor calls is retried
            // without putting an empty assistant turn into the transcript.
            if completion.content.trim().is_empty() && completion.tool_calls.is_empty() {
                let mut prompt = request_messages.clone();
                prompt.push(ChatMessage::new(
                    Role::Assistant,
                    completion.content.clone(),
                ));
                self.bill_round(
                    id,
                    &request,
                    &completion,
                    elapsed_ms,
                    timing,
                    note,
                    Vec::new(),
                );
                totals.add(completion.usage);
                empty_replies += 1;
                if empty_replies >= 3 {
                    let said = String::from(
                        "the model returned no assistant text or tool calls in 3 consecutive responses; no final answer was received",
                    );
                    self.queue.fail(id, said)?;
                    return Ok(());
                }
                let _ = self.noticed(
                    id,
                    turns,
                    format!(
                        "model returned no assistant text or tool calls; retrying in {EMPTY_REPLY_DELAY_MS}ms ({empty_replies}/2)"
                    ),
                );
                tokio::time::sleep(std::time::Duration::from_millis(EMPTY_REPLY_DELAY_MS)).await;
                continue;
            }
            empty_replies = 0;
            if let Some(progress) = progress.as_mut() {
                progress.observe(&completion.content, Instant::now());
            }
            last_prompt = completion.usage.prompt_tokens;
            totals.add(completion.usage);
            self.bill_round(
                id,
                &request,
                &completion,
                elapsed_ms,
                timing,
                note,
                round_turns(&completion, Some(&root)),
            );

            if completion.tool_calls.is_empty() {
                let answer = completion.content.trim().to_string();
                messages.push(ChatMessage::new(
                    Role::Assistant,
                    completion.content.clone(),
                ));
                self.store
                    .append(EntryRole::Assistant, completion.content.clone())?;
                // The normal row appends the status line after every turn,
                // the last; it is saved in the transcript and not sent again.
                messages.push(ChatMessage::new(
                    Role::User,
                    normal_status(turns, &totals, budget.window, started.elapsed()),
                ));
                let _ = self.write_transcript(&transcript_path, &messages)?;
                self.queue.complete(id, answer)?;
                return Ok(());
            }

            // Pictures in the request just sent have now been seen. Clear
            // them before the next turn's tail is appended so one image is
            // not paid for on every later request; its label stays in the
            // text and `look` can attach the pixels again when needed.
            for message in &mut messages {
                message.image_parts.clear();
            }
            // The assistant's calls enter the transcript before their results,
            // exactly as the endpoint requires on the next request.
            let turn_start_len = messages.len();
            let mut assistant = ChatMessage::assistant_calls(completion.tool_calls.clone());
            assistant.content = completion.content.clone();
            // ADR 155: the provider fills an empty reasoning_content on
            // DeepSeek tool-call turns at no prompt cost. Replaying the whole
            // thought here would charge it on every later request.
            messages.push(assistant.clone());
            let calls_json = serde_json::to_string(&completion.tool_calls).unwrap_or_default();
            self.store
                .append_asked(calls_json, completion.content.clone())?;

            let tool_began = Instant::now();
            for (at, call) in completion.tool_calls.iter().enumerate() {
                if self.halted(id) {
                    break;
                }
                let args: Value =
                    serde_json::from_str(&call.function.arguments).unwrap_or(Value::Null);
                let _ = self
                    .queue
                    .note(id, act(&call.function.name, &args, Some(&root)));
                let result = self
                    .run_normal_tool(id, call, args.clone(), Some(&root))
                    .await?;
                let said = result.content.clone();
                self.gauge.note_tool_output(said.chars().count() as u64);
                if result.log_images.is_empty() {
                    self.store.append_answered(call.id.clone(), said.clone())?;
                } else {
                    self.store.append_answered_with_images(
                        call.id.clone(),
                        said.clone(),
                        result.log_images,
                    )?;
                }
                if let Some(output) = &result.raw_for_log
                    && let Some(outcome) = outcome_of(&call.function.name, output)
                {
                    self.queue.mark_round(id, outcome.clone());
                    self.log_round_failure(id, turns, &call.function.name, &args, output);
                }
                if let Some(outcome) = result.outcome.clone() {
                    self.queue.mark_round(id, outcome);
                }
                if let Some(notice) = &result.notice {
                    let _ = self.noticed(id, turns, notice.clone());
                }
                self.queue.heard_round(id, at, said.clone());
                messages.push(
                    ChatMessage::tool_result(call.id.clone(), said)
                        .with_images(result.images.clone()),
                );
            }
            self.queue
                .add_time(id, tool_began.elapsed().as_millis() as u64);
            self.name_topic_work(id);
            // A tool can edit transcript.json mid-turn, as the normal-row
            // prompt invites; adopt that edit while keeping the turn's own
            // output after it.
            self.adopt_transcript_edit_mid_turn(
                id,
                &transcript_path,
                &mut messages,
                &mut last_written,
                turn_start_len,
            );
            messages = normalize_tool_pairs(messages);
            messages.push(ChatMessage::new(
                Role::User,
                normal_status(turns, &totals, budget.window, started.elapsed()),
            ));
            last_written = self.write_transcript(&transcript_path, &messages)?;
            if self.halted(id) {
                self.store.append(
                    EntryRole::User,
                    "[the human cancelled this task while the tools were running]",
                )?;
                return Ok(());
            }
        }
    }

    /// Execute one normal-row/product tool by name.
    async fn run_normal_tool(
        &mut self,
        id: NodeId,
        call: &pearl_provider::ToolCall,
        args: Value,
        root: Option<&Path>,
    ) -> Result<ToolResult, RunnerError> {
        let name = call.function.name.as_str();
        let field = |key: &str| {
            args.get(key)
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string()
        };
        match name {
            "ask" => {
                let question = field("question");
                let said = if self.runs_without_a_human() {
                    self.self_answered(
                        id,
                        0,
                        "ask",
                        &question,
                        "this is ",
                        " with no human to ask: decide for yourself from what you have and keep going",
                    )
                } else {
                    self.wait_for_human(id, &question, "waiting for you").await
                };
                Ok(ToolResult::text(said))
            }
            "request_image" => {
                let reason = {
                    let r = field("reason");
                    if r.trim().is_empty() {
                        String::from("the pixels matter to this task")
                    } else {
                        r
                    }
                };
                let said = if self.runs_without_a_human() {
                    self.self_answered(
                        id,
                        0,
                        "request_image",
                        &reason,
                        "no picture can be attached to ",
                        ": proceed with what you have and name the missing picture if it matters",
                    )
                } else {
                    let question = format!(
                        "This task needs a picture: {reason}\nAttach it on this row with s, paste the picture path into the draft, and press Enter. You can answer with words instead if you have no picture."
                    );
                    self.wait_for_human(id, &question, "waiting for a picture")
                        .await
                };
                Ok(ToolResult::text(said))
            }
            "surface" => {
                let part = field("part");
                let part = if part.is_empty() { "all" } else { &part };
                let said = match self.surface_read() {
                    Some(read) => read(part).unwrap_or_else(|why| format!("surface: {why}")),
                    None => String::from("surface: no live surface is attached to this launch"),
                };
                Ok(ToolResult::text(said))
            }
            "skill" => {
                let name = field("name");
                let root = root.unwrap_or_else(|| Path::new("."));
                Ok(ToolResult::text(pearl_skills::answer(root, &name)))
            }
            "look" => {
                let (said, refs, parts) = match look_image(&self.queue, id, &args) {
                    Ok(found) => found,
                    Err(why) => (why, Vec::new(), Vec::new()),
                };
                if !refs.is_empty() {
                    let seen = self.images_logged.entry(id).or_default();
                    for image in &refs {
                        seen.insert((image.label.clone(), image.fingerprint));
                    }
                }
                Ok(ToolResult {
                    content: said,
                    images: parts,
                    log_images: refs,
                    outcome: None,
                    notice: None,
                    raw_for_log: None,
                })
            }
            _ => {
                let Some(tools) = self.tools.as_mut() else {
                    return Ok(ToolResult::text(format!(
                        "tool `{name}` was not run: no tool is available in this launch"
                    )));
                };
                let output = tools.call(name, args).await;
                Ok(ToolResult {
                    content: output.content.clone(),
                    images: Vec::new(),
                    log_images: Vec::new(),
                    outcome: outcome_of(name, &output),
                    notice: output.notice.clone(),
                    raw_for_log: Some(output),
                })
            }
        }
    }

    /// Run a oneshot (`o`) task row in the oneshot loop (currently modeled on
    /// mini-swe-agent): system and instance prompt, exactly one bash tool, JSON
    /// observations, format-error retries, context compaction and the sentinel.
    pub(crate) async fn run_oneshot_row(
        &mut self,
        id: NodeId,
        title: &str,
        row_root: Option<&Path>,
    ) -> Result<(), RunnerError> {
        let root = row_root
            .map(Path::to_path_buf)
            .or_else(|| self.root.clone())
            .unwrap_or_else(|| PathBuf::from("."));
        let model = self.row_model();
        let system = String::from(oneshot::SYSTEM_TEMPLATE);
        // mini-swe-agent's template says nothing about which language to write
        // in, so a oneshot row is told whenever the person's words are known --
        // even when they are the row's own task text (ADR 242).
        let sample = self
            .language_anchor(id)
            .filter(|sample| crate::prompts::usable_language_sample(sample));
        let instance = oneshot::instance_prompt(title, sample.as_deref());
        let mut messages = vec![
            ChatMessage::new(Role::System, system.clone()),
            ChatMessage::new(Role::User, instance),
        ];
        // `compact_start` is where the live tail begins; `messages[..2]` are
        // the system prompt and the original task and are always preserved.
        let mut compact_start = 2usize;
        let mut format_errors = 0usize;
        let mut model_calls = 0usize;
        let mut overflowed = false;
        let specs = vec![oneshot::bash_spec()];

        loop {
            if self.halted(id) {
                self.store.append(
                    EntryRole::User,
                    "[the human cancelled this task: everything above it is work in progress, not an answer]",
                )?;
                return Ok(());
            }
            let budget = self.row_context_budget();
            let mut context = vec![messages[0].clone(), messages[1].clone()];
            context.extend(messages[compact_start..].iter().cloned());

            // The same fixed 90% / 20k policy. The oneshot compact prompt
            // asks the model to write its own detailed summary.
            let estimate = self.context_estimate(None, &specs, &context);
            if budget.reached(estimate) {
                self.context_alert(id, model_calls, estimate, &budget);
                if let Some(summary) = self
                    .compact_oneshot_history(id, &specs, &context, &budget, &model)
                    .await?
                {
                    messages.push(summary);
                    compact_start = messages.len() - 1;
                }
            }

            model_calls += 1;
            let mut context = vec![messages[0].clone(), messages[1].clone()];
            context.extend(messages[compact_start..].iter().cloned());
            let request = CompletionRequest {
                model: model.clone(),
                messages: context.clone(),
                tools: specs.clone(),
                effort: self.row_effort(false),
                summary: None,
                dialect: self.row_dialect(),
                window: budget.window,
            };
            let began = Instant::now();
            self.queue.round_began(id, began);
            let _ = self.queue.note(id, "asking the model");
            let (completion, timing, streamed) = match self.ask_with_retry(id, &request).await {
                Ok(answer) => answer,
                Err(ProviderError::Refused {
                    status,
                    message,
                    kind: RefusalKind::ContextOverflow,
                    ..
                }) => {
                    if !overflowed {
                        overflowed = true;
                        if let Some(learned) = window_from_overflow(&message, budget.window) {
                            self.learned_window = Some(learned);
                        }
                        let forced = self.row_context_budget();
                        let _ = self.noticed(
                            id,
                            model_calls,
                            format!(
                                "context: the endpoint refused the request as too long ({status}); trying one forced summary"
                            ),
                        );
                        if let Some(summary) = self
                            .compact_oneshot_history(id, &specs, &context, &forced, &model)
                            .await?
                        {
                            messages.push(summary);
                            compact_start = messages.len() - 1;
                            model_calls = model_calls.saturating_sub(1);
                            continue;
                        }
                    }
                    let said = format!(
                        "the context no longer fits the model's window of {} tokens (last request: {} tokens before this turn)",
                        self.row_context_budget().window,
                        completion_usage_estimate(&self.meter, &context)
                    );
                    self.queue.fail(id, said)?;
                    return Ok(());
                }
                Err(error) => {
                    // A oneshot row keeps its conversation in this call, not in
                    // the log: a retry rebuilds it from the instance prompt. So
                    // there is nothing for `R` to go on with, and a lost socket
                    // is recorded as a failed attempt like any other (ADR 237).
                    self.queue.fail(id, format!("provider: {error}"))?;
                    return Ok(());
                }
            };
            let elapsed_ms = began.elapsed().as_millis() as u64;
            self.keep_thinking(id, &completion, streamed.as_deref())?;
            if self.halted(id) {
                self.store.append(
                    EntryRole::User,
                    "[the human cancelled this task while the model was answering: the answer above was not kept]",
                )?;
                return Ok(());
            }

            // Parse the oneshot action list (currently mini-swe-agent's). A
            // parse failure is billed, gets the oneshot format-error message,
            // and is not counted as a clean step; three consecutive failures
            // end the row.
            let actions = match oneshot::parse_actions(&completion) {
                Ok(actions) => {
                    format_errors = 0;
                    actions
                }
                Err(failure) => {
                    format_errors += 1;
                    self.bill_round(
                        id,
                        &request,
                        &completion,
                        elapsed_ms,
                        timing,
                        format!("format error: {}", clip_said(&failure.error, 80)),
                        round_turns(&completion, Some(&root)),
                    );
                    let error_text = oneshot::format_error(&failure.error);
                    messages.push(ChatMessage::new(Role::User, error_text));
                    if format_errors >= oneshot::MAX_FORMAT_ERRORS {
                        let said = String::from(
                            "RepeatedFormatError: the model sent 3 consecutive invalid tool-call responses",
                        );
                        self.store.append(EntryRole::Assistant, said.clone())?;
                        self.queue.fail(id, said)?;
                        return Ok(());
                    }
                    continue;
                }
            };
            // The round names its work the same way a normal round does: the
            // call it asked for, with the answer beside its calls, so the two
            // loops draw one kind of round line and `T` opens the same blocks.
            let note = work(&completion, Some(&root));
            self.bill_round(
                id,
                &request,
                &completion,
                elapsed_ms,
                timing,
                note,
                round_turns(&completion, Some(&root)),
            );

            let mut assistant = ChatMessage::assistant_calls(completion.tool_calls.clone());
            assistant.content = completion.content.clone();
            // ADR 155: do not replay the whole thought on later requests.
            messages.push(assistant);

            let mut submission = None;
            let tool_began = Instant::now();
            for (at, action) in actions.into_iter().enumerate() {
                if let Some(tools) = self.tools.as_mut() {
                    let args = serde_json::json!({ "command": action.command.clone() });
                    let _ = self.queue.note(id, act(oneshot::BASH, &args, Some(&root)));
                    let output = tools.oneshot_bash(&action.command).await;
                    if let Some(done) = oneshot::check_finished(&output.output, output.returncode) {
                        submission = Some(done);
                        break;
                    }
                    // The round's outcome goes onto its own bill, the way a
                    // normal row's does: a non-zero exit reads `✗ 101` at
                    // the head of the round's line.
                    if let Some(outcome) = oneshot::outcome(&output) {
                        self.queue.mark_round(id, outcome);
                    }
                    let observation = oneshot::render_observation(
                        output.returncode,
                        &output.output,
                        &output.exception_info,
                    );
                    let observation_chars = observation.chars().count() as u64;
                    self.gauge.note_tool_output(observation_chars);
                    self.store
                        .append_answered(action.tool_call_id.clone(), observation.clone())?;
                    // What came back joins the round's own turn, so `T` reads
                    // the call and its answer together as on a normal round.
                    self.queue.heard_round(id, at, observation.clone());
                    messages.push(ChatMessage::tool_result(
                        action.tool_call_id.clone(),
                        observation,
                    ));
                }
            }
            self.queue
                .add_time(id, tool_began.elapsed().as_millis() as u64);
            if let Some(done) = submission {
                let answer = done.trim().to_string();
                self.store.append(EntryRole::Assistant, answer.clone())?;
                self.queue.complete(id, answer)?;
                return Ok(());
            }
            let billed_rounds = self
                .queue
                .get(id)
                .map(|node| node.cost.rounds as usize)
                .unwrap_or(model_calls);
            if let Some(fallback) = self.oneshot_ceiling_reached(id, billed_rounds) {
                let answer = if completion.content.trim().is_empty() {
                    fallback
                } else {
                    completion.content.trim().to_string()
                };
                self.queue.complete(id, answer)?;
                return Ok(());
            }
        }
    }

    /// The oneshot compact context (currently following mini-swe-agent):
    /// replace everything after the system prompt and original task with one
    /// summary message.
    #[allow(clippy::too_many_arguments)]
    async fn compact_oneshot_history(
        &mut self,
        id: NodeId,
        specs: &[ToolSpec],
        context: &[ChatMessage],
        budget: &ContextBudget,
        model: &str,
    ) -> Result<Option<ChatMessage>, RunnerError> {
        let before = context_estimate_full(&self.meter, context);
        let mut request_messages = context.to_vec();
        request_messages.push(ChatMessage::new(
            Role::User,
            compaction::ONESHOT_SUMMARY_PROMPT,
        ));
        let request = CompletionRequest {
            model: model.to_string(),
            messages: request_messages.clone(),
            tools: specs.to_vec(),
            effort: self.row_effort(false),
            summary: None,
            dialect: self.row_dialect(),
            window: budget.window,
        };
        let began = Instant::now();
        let (completion, timing, streamed) = match self.ask_with_retry(id, &request).await {
            Ok(answer) => answer,
            Err(error) => {
                let _ = self.noticed(
                    id,
                    0,
                    format!("context: oneshot compaction request failed ({error}); keeping the original context"),
                );
                return Ok(None);
            }
        };
        self.keep_thinking(id, &completion, streamed.as_deref())?;
        self.bill_round(
            id,
            &request,
            &completion,
            began.elapsed().as_millis() as u64,
            timing,
            String::from("context compaction"),
            Vec::new(),
        );
        let Some(summary) = compaction::usable_summary(&completion) else {
            let _ = self.noticed(
                id,
                0,
                "context: the model returned an empty summary, skipping compaction",
            );
            return Ok(None);
        };
        let message = ChatMessage::new(Role::User, compaction::oneshot_summary_message(&summary));
        let compacted = vec![context[0].clone(), context[1].clone(), message.clone()];
        let after = context_estimate_full(&self.meter, &compacted);
        if after >= before {
            let _ = self.noticed(
                id,
                0,
                format!(
                    "context: the summary would not shrink the request ({before} -> {after} tokens); keeping the original context"
                ),
            );
            return Ok(None);
        }
        let _ = self.noticed(
            id,
            0,
            format!(
                "context: compacted {} messages into a summary ({before} -> {after} tokens)",
                context.len().saturating_sub(2)
            ),
        );
        Ok(Some(message))
    }
}

fn context_estimate_full(meter: &pearl_context::Meter, context: &[ChatMessage]) -> u32 {
    compaction::estimate_messages(context, meter)
}

fn completion_usage_estimate(meter: &pearl_context::Meter, context: &[ChatMessage]) -> u32 {
    compaction::estimate_messages(context, meter)
}

/// The normal-row status line, currently in FreeHand's exact shape.
fn normal_status(
    turn: usize,
    totals: &RowTotals,
    window: u32,
    elapsed: std::time::Duration,
) -> String {
    let context = totals.last_context;
    facts::status(
        turn as u32,
        context,
        Some(window),
        totals.input,
        totals.cached,
        totals.output,
        totals.cost_usd(),
        elapsed.as_secs_f64(),
    )
}

// ---- editable transcript ------------------------------------------------- //

fn message_to_transcript(message: &ChatMessage) -> Value {
    let mut item = serde_json::Map::new();
    let role = match message.role {
        Role::System => "system",
        Role::User => "user",
        Role::Assistant => "assistant",
        Role::Tool => "tool",
    };
    item.insert("role".into(), Value::String(role.into()));
    if message.image_parts.is_empty() {
        item.insert("content".into(), Value::String(message.content.clone()));
    } else {
        let mut parts = Vec::new();
        if !message.content.is_empty() {
            parts.push(json!({"type": "text", "text": message.content}));
        }
        for part in &message.image_parts {
            parts.push(json!({
                "type": "input_image",
                "label": part.label,
                "image_url": part.data_url(),
            }));
        }
        item.insert("content".into(), Value::Array(parts));
    }
    if !message.tool_calls.is_empty() {
        item.insert(
            "tool_calls".into(),
            serde_json::to_value(&message.tool_calls).unwrap_or(Value::Null),
        );
    }
    if let Some(call) = &message.tool_call_id {
        item.insert("tool_call_id".into(), Value::String(call.clone()));
    }
    if let Some(reasoning) = &message.reasoning_content {
        item.insert("reasoning_content".into(), Value::String(reasoning.clone()));
    }
    Value::Object(item)
}

fn messages_from_transcript(raw: &[u8]) -> Result<Vec<ChatMessage>, String> {
    let value: Value = serde_json::from_slice(raw).map_err(|e| e.to_string())?;
    let items = value
        .get("items")
        .and_then(Value::as_array)
        .or_else(|| value.as_array())
        .ok_or_else(|| String::from("expected {\"items\": [ ... ]}"))?;
    let mut messages = Vec::with_capacity(items.len());
    for (at, item) in items.iter().enumerate() {
        let object = item
            .as_object()
            .ok_or_else(|| format!("item {at} is not an object"))?;
        let role = match object.get("role").and_then(Value::as_str) {
            Some("system") => Role::System,
            Some("user") => Role::User,
            Some("assistant") => Role::Assistant,
            Some("tool") => Role::Tool,
            other => return Err(format!("item {at} has an unknown role {other:?}")),
        };
        let mut content = String::new();
        let mut images = Vec::new();
        match object.get("content") {
            Some(Value::String(text)) => content = text.clone(),
            Some(Value::Null) | None => {}
            Some(Value::Array(parts)) => {
                for part in parts {
                    let Some(part) = part.as_object() else {
                        continue;
                    };
                    match part.get("type").and_then(Value::as_str) {
                        Some("text") | Some("input_text") | Some("output_text") => {
                            if let Some(text) = part.get("text").and_then(Value::as_str) {
                                content.push_str(text);
                            }
                        }
                        Some("input_image") | Some("image_url") => {
                            let url = part
                                .get("image_url")
                                .and_then(|v| {
                                    v.as_str().or_else(|| v.get("url").and_then(Value::as_str))
                                })
                                .unwrap_or("");
                            if let Some(part) = decode_data_url(url, part) {
                                images.push(part);
                            }
                        }
                        _ => {}
                    }
                }
            }
            Some(other) => content = other.to_string(),
        }
        let tool_calls = object
            .get("tool_calls")
            .cloned()
            .map(serde_json::from_value)
            .transpose()
            .map_err(|e| format!("item {at} tool_calls: {e}"))?
            .unwrap_or_default();
        let tool_call_id = object
            .get("tool_call_id")
            .and_then(Value::as_str)
            .map(str::to_string);
        let reasoning_content = object
            .get("reasoning_content")
            .and_then(Value::as_str)
            .map(str::to_string);
        let mut message = ChatMessage::new(role, content).with_images(images);
        message.tool_calls = tool_calls;
        message.tool_call_id = tool_call_id;
        message.reasoning_content = reasoning_content;
        messages.push(message);
    }
    Ok(messages)
}

fn decode_data_url(url: &str, part: &serde_json::Map<String, Value>) -> Option<ImagePart> {
    let (mime, data) = url
        .strip_prefix("data:")
        .and_then(|rest| rest.split_once(";base64,"))
        .unwrap_or(("image/png", url));
    let bytes = base64_decode(data)?;
    let label = part
        .get("label")
        .and_then(Value::as_str)
        .unwrap_or("image")
        .to_string();
    Some(ImagePart::new(label, mime, bytes))
}

fn base64_decode(text: &str) -> Option<Vec<u8>> {
    fn value(byte: u8) -> Option<u8> {
        match byte {
            b'A'..=b'Z' => Some(byte - b'A'),
            b'a'..=b'z' => Some(byte - b'a' + 26),
            b'0'..=b'9' => Some(byte - b'0' + 52),
            b'+' => Some(62),
            b'/' => Some(63),
            _ => None,
        }
    }
    let bytes: Vec<u8> = text.bytes().filter(|b| !b.is_ascii_whitespace()).collect();
    if bytes.len() % 4 != 0 {
        return None;
    }
    let mut out = Vec::with_capacity(bytes.len() / 4 * 3);
    for chunk in bytes.chunks(4) {
        let a = value(chunk[0])?;
        let b = value(chunk[1])?;
        let c = if chunk[2] == b'=' {
            0
        } else {
            value(chunk[2])?
        };
        let d = if chunk[3] == b'=' {
            0
        } else {
            value(chunk[3])?
        };
        out.push((a << 2) | (b >> 4));
        if chunk[2] != b'=' {
            out.push((b << 4) | (c >> 2));
        }
        if chunk[3] != b'=' {
            out.push((c << 6) | d);
        }
    }
    Some(out)
}
