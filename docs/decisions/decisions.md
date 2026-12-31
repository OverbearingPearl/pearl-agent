# Decision records

| # | Title | Status |
|---|-------|--------|
| 0001 | [Record architecture decisions](0001-record-architecture-decisions.md) | Accepted |
| 0002 | [Why the queue is the core](0002-why-the-queue-is-the-core.md) | Accepted |
| 0003 | [Why Rust](0003-why-rust.md) | Accepted |
| 0004 | [Why no LSP](0004-why-no-lsp.md) | Accepted |
| 0005 | [Why the Windows sandbox is AppContainer and a Job Object](0005-why-the-windows-sandbox-is-appcontainer-and-a-job-object.md) | Accepted |
| 0007 | [Why folding is a projection](0007-why-folding-is-a-projection.md) | Accepted, amended by [16](0016-why-a-fold-writes-its-summary-to-the-log.md) |
| 0008 | [Why edits are anchored and revertible](0008-why-edits-are-anchored-and-revertible.md) | Accepted. Amended by [66](0066-why-the-row-is-the-unit-of-undo.md) |
| 0009 | [Why one provider interface](0009-why-one-provider-interface.md) | Superseded by [126](0126-why-stream-is-the-provider-s-one-method.md). |
| 0010 | [Why steering drains at the boundary](0010-why-steering-drains-at-the-boundary.md) | Accepted |
| 0011 | [Why the view is single-focus and flat](0011-why-the-view-is-single-focus-and-flat.md) | Accepted |
| 0012 | [Why non-core parts use existing crates](0012-why-non-core-parts-use-existing-crates.md) | Accepted |
| 0013 | [Why shell revert is a workspace baseline](0013-why-shell-revert-is-a-workspace-baseline.md) | Accepted. Amended by [31](0031-why-pearl-s-own-state-is-not-part-of-a-baseline.md), |
| 0014 | [Why an aside is not a queue node](0014-why-an-aside-is-not-a-queue-node.md) | Accepted |
| 0015 | [Why a fan-out copies the workspace](0015-why-a-fan-out-copies-the-workspace.md) | Superseded by [121](0121-why-the-prompt-is-short-and-the-workspace-single.md). |
| 0016 | [Why a fold writes its summary to the log](0016-why-a-fold-writes-its-summary-to-the-log.md) | Accepted, amended by [68](0068-why-the-row-writes-the-page-that-replaces-it.md) |
| 0017 | [Why the queue is a handle and the runner does not exit](0017-why-the-queue-is-a-handle-and-the-runner-does-not-exit.md) | Accepted |
| 0018 | [Why the sandbox bounds writes and not reads](0018-why-the-sandbox-bounds-writes-and-not-reads.md) | Accepted, amended by |
| 0019 | [Why the shell is the platform's own](0019-why-the-shell-is-the-platform-s-own.md) | Accepted |
| 0020 | [Why the encrypted authinfo is decrypted by the user's gpg](0020-why-the-encrypted-authinfo-is-decrypted-by-the-user-s-gpg.md) | Accepted |
| 0021 | [Why display width comes from unicode-width](0021-why-display-width-comes-from-unicode-width.md) | Accepted |
| 0022 | [Why the null device is writable under every policy](0022-why-the-null-device-is-writable-under-every-policy.md) | Amended by the note under "Decision" on Windows. |
| 0023 | [Why a launch begins a conversation](0023-why-a-launch-begins-a-conversation.md) | Accepted |
| 0024 | [Why the surface owns weight, not colours](0024-why-the-surface-owns-weight-not-colours.md) | Amended by [ADR 44](0044-why-an-example-underlines-the-part-the-human-types.md), |
| 0026 | [Why the draft is a buffer and not a line](0026-why-the-draft-is-a-buffer-and-not-a-line.md) | Accepted |
| 0027 | [Why the editors are crates of their own](0027-why-the-editors-are-crates-of-their-own.md) | Accepted |
| 0028 | [Why undo replays one operation instead of a tree](0028-why-undo-replays-one-operation-instead-of-a-tree.md) | Accepted. Amended by [66](0066-why-the-row-is-the-unit-of-undo.md) on the unit |
| 0029 | [Why the queue is a projection of the log](0029-why-the-queue-is-a-projection-of-the-log.md) | Accepted. Amended by [33](0033-why-a-snapshot-carries-the-list-and-not-the-work.md): |
| 0030 | [Why a topic scopes the conversation and not the files](0030-why-a-topic-scopes-the-conversation-and-not-the-files.md) | Accepted |
| 0031 | [Why pearl's own state is not part of a baseline](0031-why-pearl-s-own-state-is-not-part-of-a-baseline.md) | Amended by ADR 46 |
| 0032 | [Why a before-image waits on disk](0032-why-a-before-image-waits-on-disk.md) | Accepted. Amended by [66](0066-why-the-row-is-the-unit-of-undo.md): |
| 0033 | [Why a snapshot carries the list and not the work](0033-why-a-snapshot-carries-the-list-and-not-the-work.md) | Accepted |
| 0034 | [Why search matches text and not a pattern](0034-why-search-matches-text-and-not-a-pattern.md) | Accepted, amended by [166](0166-why-search-stays-text-and-ripgrep-stays-in-the-shell.md), and amended by [253](0253-search-regex-context-and-file-names-without-closing-bash.md): search now accepts an explicit `regex: true` and no longer refuses regex syntax. |
| 0035 | [Why an unchanged file is recognised by its timestamp](0035-why-an-unchanged-file-is-recognised-by-its-timestamp.md) | Accepted |
| 0036 | [Why an older tool output is a line and not a summary](0036-why-an-older-tool-output-is-a-line-and-not-a-summary.md) | Superseded by [121](0121-why-the-prompt-is-short-and-the-workspace-single.md). |
| 0037 | [Why the fold point is three eighths of the window](0037-why-the-fold-point-is-three-eighths-of-the-window.md) | Superseded by [121](0121-why-the-prompt-is-short-and-the-workspace-single.md). |
| 0038 | [Why the runner is not an agent](0038-why-the-runner-is-not-an-agent.md) | Accepted |
| 0039 | [Why the record is a log and not a session](0039-why-the-record-is-a-log-and-not-a-session.md) | Accepted |
| 0040 | [Why nothing is called a turn](0040-why-nothing-is-called-a-turn.md) | Accepted |
| 0041 | [Why folding is the only word for a shorter context](0041-why-folding-is-the-only-word-for-a-shorter-context.md) | Accepted, amended by [68](0068-why-the-row-writes-the-page-that-replaces-it.md) |
| 0042 | [Why a deployment is named by its vendor's domain](0042-why-a-deployment-is-named-by-its-vendor-s-domain.md) | Accepted |
| 0043 | [Why an endpoint is read when it is typed](0043-why-an-endpoint-is-read-when-it-is-typed.md) | Accepted |
| 0044 | [Why an example underlines the part the human types](0044-why-an-example-underlines-the-part-the-human-types.md) | Amended by [ADR 63](0063-why-the-cursor-holds-column-0-and-a-topic-wears-a-cross.md) |
| 0046 | [Why a torn tail is put right at open](0046-why-a-torn-tail-is-put-right-at-open.md) | Accepted |
| 0047 | [Why a Windows grant names a program and not a tree](0047-why-a-windows-grant-names-a-program-and-not-a-tree.md) | Accepted, completed by |
| 0048 | [Why accepting work is an undo, not a review](0048-why-accepting-work-is-an-undo-not-a-review.md) | Accepted. Amended by [89](0089-why-a-topic-is-a-work-line.md): a lane's |
| 0049 | [Why a landing is computed against the copy the child was given](0049-why-a-landing-is-computed-against-the-copy-the-child-was-given.md) | Superseded by [121](0121-why-the-prompt-is-short-and-the-workspace-single.md). |
| 0050 | [Why the suite is a command the human names](0050-why-the-suite-is-a-command-the-human-names.md) | Accepted |
| 0052 | [Why the usage report asks the terminal nothing](0052-why-the-usage-report-asks-the-terminal-nothing.md) | Accepted |
| 0053 | [Why a story is written with a macro](0053-why-a-story-is-written-with-a-macro.md) | Accepted. Supersedes [6](superseded/0006-why-tests-are-rstest-stories.md). |
| 0054 | [Why the family's crates live in repositories of their own](0054-why-the-family-s-crates-live-in-repositories-of-their-own.md) | Accepted |
| 0055 | [Why a run may bind a loopback port](0055-why-a-run-may-bind-a-loopback-port.md) | Accepted. Amended by [87](0087-why-a-launch-may-reach-the-network.md). |
| 0056 | [Why a settled row leaves a line, not its rounds](0056-why-a-settled-row-leaves-a-line.md) | Accepted |
| 0057 | [Why a refusal moves the fold point](0057-why-a-refusal-moves-the-fold-point.md) | Accepted. Amended by [147](0147-why-the-fold-point-is-fixed-at-three-eighths-of-the-window.md). |
| 0058 | [Why the loop may add a round mark to a tool answer](0058-why-the-loop-may-add-a-round-mark-to-a-tool-answer.md) | Accepted |
| 0059 | [Default scope honors gitignore](0059-default-scope-honors-gitignore.md) | Accepted. Amended 2026-12-25: `X` takes a path back out when it is prefixed |
| 0060 | [Why a request stops at the row in hand](0060-why-a-request-stops-at-the-row-in-hand.md) | Accepted. Amended by [165](0165-why-a-forked-line-carries-the-history-it-was-forked-from.md) |
| 0061 | [Why a paused child keeps its copy and its before-image](0061-why-a-paused-child-keeps-its-copy-and-its-before-image.md) | Superseded by [121](0121-why-the-prompt-is-short-and-the-workspace-single.md). |
| 0062 | [Why the answer ends by naming three moves, and why taking one is not sending it](0062-why-a-move-is-offered-and-not-sent.md) | Superseded by [121](0121-why-the-prompt-is-short-and-the-workspace-single.md). |
| 0063 | [Why the cursor holds column 0 and a topic wears a cross](0063-why-the-cursor-holds-column-0-and-a-topic-wears-a-cross.md) | Accepted |
| 0064 | [Why a repository outside the tree is inside the write root](0064-why-a-repository-outside-the-tree-is-inside-the-write-root.md) | Accepted |
| 0066 | [Why the row is the unit of undo](0066-why-the-row-is-the-unit-of-undo.md) | Accepted. Amends [8](0008-why-edits-are-anchored-and-revertible.md), |
| 0067 | [Why a row that reads drunk opens the row after it](0067-why-a-row-that-reads-drunk-opens-the-row-after-it.md) | Superseded by [121](0121-why-the-prompt-is-short-and-the-workspace-single.md). |
| 0068 | [Why the row writes the page that replaces it](0068-why-the-row-writes-the-page-that-replaces-it.md) | Accepted, amends [7](0007-why-folding-is-a-projection.md) and |
| 0069 | [Why a topic's row wears no style of its own](0069-why-a-topic-s-row-wears-no-style-of-its-own.md) | Accepted, amended by [78](0078-why-a-topic-has-no-state-of-its-own.md): a |
| 0070 | [Why the level is said as well as read](0070-why-the-level-is-said-as-well-as-read.md) | Accepted |
| 0071 | [Why the key that moves a row also stops it](0071-why-the-key-that-moves-a-row-also-stops-it.md) | Superseded by [76](0076-why-take-refuses-work-in-flight.md): `t` no longer |
| 0072 | [Why a move gives the run back](0072-why-a-move-gives-the-run-back.md) | Superseded by [77](0077-why-a-kept-row-stays-stopped.md): a landed row keeps |
| 0073 | [Why a row a human writes waits](0073-why-a-row-a-human-writes-waits.md) | Accepted, and it takes back the premise of [72](0072-why-a-move-gives-the-run-back.md) |
| 0074 | [Why the row leads with the row's keys](0074-why-the-row-leads-with-the-rows-keys.md) | Accepted, and it settles the cost [73](0073-why-a-row-a-human-writes-waits.md) |
| 0075 | [Why a page leaves the last few rounds readable](0075-why-a-page-leaves-the-last-few-rounds-readable.md) | Accepted, amends [68](0068-why-the-row-writes-the-page-that-replaces-it.md) and |
| 0076 | [Why take refuses work in flight](0076-why-take-refuses-work-in-flight.md) | Superseded by [80](0080-why-a-lift-changes-a-place-and-not-a-state.md). |
| 0077 | [Why a kept row stays stopped](0077-why-a-kept-row-stays-stopped.md) | Superseded by [80](0080-why-a-lift-changes-a-place-and-not-a-state.md). |
| 0078 | [Why a topic has no state of its own](0078-why-a-topic-has-no-state-of-its-own.md) | Accepted |
| 0079 | [Why a folded line can be asked for again](0079-why-a-folded-line-can-be-asked-for-again.md) | Accepted, amends [36](0036-why-an-older-tool-output-is-a-line-and-not-a-summary.md) |
| 0080 | [Why a lift changes a place and not a state](0080-why-a-lift-changes-a-place-and-not-a-state.md) | Accepted |
| 0081 | [Why a row typed into a line waits like every other row](0081-why-a-row-typed-into-a-line-waits-like-every-other-row.md) | Accepted |
| 0082 | [Why the work in hand is bounded by weight](0082-why-the-work-in-hand-is-bounded-by-weight.md) | Superseded by [121](0121-why-the-prompt-is-short-and-the-workspace-single.md). |
| 0083 | [Why a call written in words is not an answer](0083-why-a-call-written-in-words-is-not-an-answer.md) | Superseded by [121](0121-why-the-prompt-is-short-and-the-workspace-single.md). |
| 0084 | [Why a fold is counted on the row](0084-why-a-fold-is-counted-on-the-row.md) | Accepted. |
| 0085 | [Why a full window folds before it drops a round](0085-why-a-full-window-folds-before-it-drops-a-round.md) | Superseded by [121](0121-why-the-prompt-is-short-and-the-workspace-single.md). |
| 0086 | [Why an unanswered call is dropped from a request](0086-why-an-unanswered-call-is-dropped-from-a-request.md) | Accepted |
| 0087 | [Why a launch may reach the network](0087-why-a-launch-may-reach-the-network.md) | Accepted. Amends [55](0055-why-a-run-may-bind-a-loopback-port.md). |
| 0088 | [Why a shell undo restores only the paths the command changed](0088-why-a-shell-undo-restores-only-the-paths-the-command-changed.md) | Accepted. Amends [13](0013-why-shell-revert-is-a-workspace-baseline.md), |
| 0089 | [Why a topic is a work line](0089-why-a-topic-is-a-work-line.md) | Accepted |
| 0090 | [Why a line may write only its own scratch](0090-why-a-line-may-write-only-its-own-scratch.md) | Superseded by [132](0132-why-every-topic-owns-a-git-worktree.md). |
| 0091 | [Why the next row gets a price anchor](0091-why-the-next-row-gets-a-price-anchor.md) | Superseded by [121](0121-why-the-prompt-is-short-and-the-workspace-single.md). |
| 0092 | [Why an unpriced answer is asked again](0092-why-an-unpriced-answer-is-asked-again.md) | Superseded by [121](0121-why-the-prompt-is-short-and-the-workspace-single.md). |
| 0093 | [Why the next row also hears the clock](0093-why-the-next-row-also-hears-the-clock.md) | Superseded by [121](0121-why-the-prompt-is-short-and-the-workspace-single.md). |
| 0094 | [Why the report counts the round in hand](0094-why-the-report-counts-the-round-in-hand.md) | Accepted |
| 0095 | [Why a topic can work in its own tree](0095-why-a-topic-can-work-in-its-own-tree.md) | Superseded by [121](0121-why-the-prompt-is-short-and-the-workspace-single.md). |
| 0096 | [Why the product is named pearl-agent](0096-why-the-product-is-named-pearl-agent.md) | Accepted |
| 0097 | [Why editor search has one lite pattern dialect](0097-why-editor-search-has-one-lite-pattern-dialect.md) | Accepted |
| 0098 | [Why money on the status line names an interval](0098-why-money-on-the-status-line-names-an-interval.md) | Accepted. Amended 2026-12-13: windows are spoken as money alone and stay |
| 0099 | [Why a rate card is a snapshot with conditions](0099-why-a-rate-card-is-a-snapshot-with-conditions.md) | Accepted. Amended 2026-12-13: a card now belongs to a house and is read from |
| 0100 | [Why money is an adapter and an aside is a surface state](0100-why-money-is-an-adapter-and-an-aside-is-a-surface-state.md) | Accepted |
| 0101 | [Why a price belongs to the house, not the model name](0101-why-a-price-belongs-to-the-house-not-the-model-name.md) | Accepted. Amends [99](0099-why-a-rate-card-is-a-snapshot-with-conditions.md). |
| 0102 | [Why both status rows share one punctuation](0102-why-both-status-rows-share-one-punctuation.md) | Accepted. Amended 2026-12-13: the meter joined the header, `≈` is tight |
| 0103 | [Why the surface owns the edges](0103-why-the-surface-owns-the-edges.md) | Accepted. Amends [102](0102-why-both-status-rows-share-one-punctuation.md): |
| 0104 | [Multimodal evidence lives in its own core crate](0104-multimodal-evidence-lives-in-its-own-core-crate.md) | Accepted |
| 0105 | [A fold never summarizes a picture](0105-a-fold-never-summarizes-a-picture.md) | Accepted |
| 0106 | [Pictures are staged on the draft](0106-pictures-are-staged-on-the-draft.md) | Accepted |
| 0107 | [A model asks for a picture, it never captures one](0107-a-model-asks-for-a-picture-it-never-captures-one.md) | Accepted |
| 0108 | [Read a picture from the system clipboard on the human's key](0108-read-a-picture-from-the-system-clipboard-on-the-human-s-key.md) | Accepted; amended by ADR 110. The dedicated picture key stays, but a picture |
| 0109 | [Take an attached picture back off the draft](0109-take-an-attached-picture-back-off-the-draft.md) | Accepted |
| 0110 | [Share one clipboard between the OS and every editor's paste key](0110-share-one-clipboard-between-the-os-and-every-editor-s-paste-key.md) | Accepted. Amended 2026-12-14 by |
| 0111 | [A copy fills the same clipboard as a kill](0111-a-copy-fills-the-same-clipboard-as-a-kill.md) | Accepted. Amends [110](0110-share-one-clipboard-between-the-os-and-every-editor-s-paste-key.md). |
| 0112 | [The clipboard is complete only when the platform can answer](0112-the-clipboard-is-complete-only-when-the-platform-can-answer.md) | Accepted. Amends [108](0108-read-a-picture-from-the-system-clipboard-on-the-human-s-key.md) |
| 0113 | [A host pages the draft, and Emacs's `C-v` spends the key](0113-a-host-pages-the-draft-and-emacs-c-v-spends-the-key.md) | Accepted. Extends [27](0027-why-the-editors-are-crates-of-their-own.md); |
| 0114 | [A host verb lets the editor name recentering](0114-a-host-verb-lets-the-editor-name-recentering.md) | Accepted. Extends [27](0027-why-the-editors-are-crates-of-their-own.md) and |
| 0115 | [Why business crates see only the provider contract](0115-why-business-crates-see-only-the-provider-contract.md) | Accepted |
| 0116 | [Why Gemini starts with generateContent](0116-why-gemini-starts-with-generatecontent.md) | Superseded by [125](0125-why-answers-stream-and-the-wait-is-read-as-ttft-and-tpot.md). |
| 0117 | [Why price and balance are separate crates](0117-why-price-and-balance-are-separate-crates.md) | Accepted |
| 0118 | [The terminal lease is shared and the loop waits on events](0118-the-terminal-lease-is-shared-and-the-loop-waits-on-events.md) | Accepted. Extends [27](0027-why-the-editors-are-crates-of-their-own.md) in |
| 0119 | [Why context policy and runtime coordination are crates of their own](0119-why-context-policy-and-runtime-coordination-are-crates-of-their-own.md) | Accepted |
| 0120 | [Why a worktree landing remembers what crossed](0120-why-a-worktree-landing-remembers-what-crossed.md) | Superseded by [121](0121-why-the-prompt-is-short-and-the-workspace-single.md). |
| 0121 | [Why the prompt is short and the workspace is single](0121-why-the-prompt-is-short-and-the-workspace-single.md) | Accepted. Amended by [132](0132-why-every-topic-owns-a-git-worktree.md). Supersedes [15](0015-why-a-fan-out-copies-the-workspace.md), |
| 0122 | [Why the embedding face is a crate in this workspace](0122-why-the-embedding-face-is-a-crate-in-this-workspace.md) | Accepted |
| 0123 | [Why the working budget, safe folds and retries are runtime guarantees](0123-why-the-working-budget-safe-folds-and-retries-are-runtime-guarantees.md) | Accepted. Amends [121](0121-why-the-prompt-is-short-and-the-workspace-single.md). Amended by [124](0124-why-a-row-states-a-price-without-a-gate.md), [147](0147-why-the-fold-point-is-fixed-at-three-eighths-of-the-window.md) and [233](0233-wait-a-minute-out-before-a-lost-network-fails-a-row.md). |
| 0124 | [Why a row states a price without a gate](0124-why-a-row-states-a-price-without-a-gate.md) | Accepted. Amends [121](0121-why-the-prompt-is-short-and-the-workspace-single.md). |
| 0125 | [Why answers stream and the wait is read as ttft and tpot](0125-why-answers-stream-and-the-wait-is-read-as-ttft-and-tpot.md) | Accepted. Supersedes [116](0116-why-gemini-starts-with-generatecontent.md). Amended by [126](0126-why-stream-is-the-provider-s-one-method.md), and by [247](0247-retry-a-mid-stream-break-once-and-bill-the-round-it-lost.md) on the failure after the first delta: that one is asked again once. |
| 0126 | [Why stream is the provider's one method](0126-why-stream-is-the-provider-s-one-method.md) | Accepted. Amends [125](0125-why-answers-stream-and-the-wait-is-read-as-ttft-and-tpot.md); supersedes [9](0009-why-one-provider-interface.md). |
| 0127 | [A task reads the live surface and a new build replays it](0127-a-task-reads-the-live-surface-and-a-new-build-replays-it.md) | Accepted |
| 0128 | [Why a commit hook's own caches are inside the write root and a sandbox is never nested](0128-why-a-commit-hook-s-own-caches-are-inside-the-write-root-and-a-sandbox-is-never-nested.md) | Accepted |
| 0129 | [Why the round limit opens the row the answer named, and why PEARL's own rows are drawn dim](0129-why-the-round-limit-opens-the-row-the-answer-named-and-why-pearl-s-own-rows-are-drawn-dim.md) | Accepted. Amended by [186](0186-make-aggressive-run-without-a-human-and-let-a-oneshot-row-finish-inside-itself.md). |
| 0130 | [Why a wait on the write lane is ended by the human and not by a clock](0130-why-a-wait-on-the-write-lane-is-ended-by-the-human-and-not-by-a-clock.md) | Superseded by [132](0132-why-every-topic-owns-a-git-worktree.md). |
| 0131 | [Why a next block has to name its gap, and why each move wears a kind](0131-why-a-next-block-names-its-gap-and-each-move-wears-a-kind.md) | Accepted. Amends |
| 0132 | [Why every topic owns a git worktree](0132-why-every-topic-owns-a-git-worktree.md) | Accepted. Supersedes [90](0090-why-a-line-may-write-only-its-own-scratch.md) |
| 0133 | [Why every badge is a glyph an ambiguous-width terminal cannot widen](0133-why-every-badge-is-a-glyph-an-ambiguous-width-terminal-cannot-widen.md) | Accepted. Amends [24](0024-why-the-surface-owns-weight-not-colours.md), which |
| 0134 | [Why the queue keeps a journal of its own](0134-why-the-queue-keeps-a-journal-of-its-own.md) | Accepted. Amends [29](0029-why-the-queue-is-a-projection-of-the-log.md) and |
| 0135 | [Why the list window is fixed and rows are cached one at a time](0135-why-the-list-window-is-fixed-and-rows-are-cached-one-at-a-time.md) | Accepted. Amends [37](0037-why-the-fold-point-is-three-eighths-of-the-window.md)'s |
| 0136 | [Why undo is git's job and a question never takes the line](0136-why-undo-is-git-s-job-and-a-question-never-takes-the-line.md) | Accepted. Supersedes [66](0066-why-the-row-is-the-unit-of-undo.md) and the key |
| 0137 | [Why there is no before-image ledger and no revert tool](0137-why-there-is-no-before-image-ledger-and-no-revert-tool.md) | Accepted. Supersedes [28](0028-why-undo-replays-one-operation-instead-of-a-tree.md), |
| 0138 | [Why rows are flat and a line is a fixed worktree](0138-why-rows-are-flat-and-a-line-is-a-fixed-worktree.md) | Accepted. Supersedes [11](0011-why-the-view-is-single-focus-and-flat.md), |
| 0139 | [Why there is no merge queue, no resolve row and no drop check](0139-why-there-is-no-merge-queue-and-no-drop-check.md) | Accepted. Supersedes [89](0089-why-a-topic-is-a-work-line.md) |
| 0140 | [Why the generic TUI toolkit is a repository of its own](0140-why-the-generic-tui-toolkit-is-a-repository-of-its-own.md) | Accepted. Amends [27](0027-why-the-editors-are-crates-of-their-own.md). |
| 0141 | [Why the side question is gone and the surface is two panes](0141-why-the-side-question-is-gone-and-the-surface-is-two-panes.md) | Accepted. Supersedes [14](0014-why-an-aside-is-not-a-queue-node.md). |
| 0142 | [Why a line may write the main working tree it merges back into](0142-why-a-line-may-write-the-main-working-tree-it-merges-into.md) | Accepted. Amends [138](0138-why-rows-are-flat-and-a-line-is-a-fixed-worktree.md) |
| 0143 | [Why replay reads the log in one plan](0143-why-replay-reads-the-log-in-one-plan.md) | Accepted |
| 0144 | [Why a log entry is packed only when the stored form is shorter](0144-why-a-log-entry-is-packed-only-when-the-stored-form-is-shorter.md) | Accepted |
| 0145 | [Why a node id is minted from a process-local seed](0145-why-a-node-id-is-minted-from-a-process-local-seed.md) | Accepted |
| 0146 | [Why the surface paints cells directly on its hot path](0146-why-the-surface-paints-cells-directly-on-its-hot-path.md) | Accepted |
| 0147 | [Why the fold point is fixed at three eighths of the window](0147-why-the-fold-point-is-fixed-at-three-eighths-of-the-window.md) | Accepted. Amends [57](0057-why-a-refusal-moves-the-fold-point.md) and [123](0123-why-the-working-budget-safe-folds-and-retries-are-runtime-guarantees.md). |
| 0148 | [Why the fold point is the only context threshold](0148-why-the-fold-point-is-the-only-context-threshold.md) | Accepted. Extends [147](0147-why-the-fold-point-is-fixed-at-three-eighths-of-the-window.md). |
| 0149 | [Let the queue cursor rest on line headers](0149-let-the-queue-cursor-rest-on-line-headers.md) | Accepted. Amends [135](0135-why-the-list-window-is-fixed-and-rows-are-cached-one-at-a-time.md) |
| 0150 | [Read a small log view in one pass](0150-read-a-small-log-view-in-one-pass.md) | Accepted. Extends [143](0143-why-replay-reads-the-log-in-one-plan.md) from |
| 0151 | [Trust a row's own commit when settling](0151-trust-a-row-s-own-commit-when-settling.md) | Accepted. |
| 0152 | [Let `a` land on the line the cursor named](0152-let-a-land-on-the-line-the-cursor-named.md) | Accepted. Amends [149](0149-let-the-queue-cursor-rest-on-line-headers.md) on |
| 0153 | [Show the latest round's cache share on the status row](0153-show-the-latest-round-s-cache-share-on-the-status-row.md) | Accepted. Amended by [224](0224-alert-the-cache-share-on-the-minute-s-average-not-its-worst-sample.md): |
| 0154 | [Keep the commit prompt and status wording off the wire](0154-keep-the-commit-prompt-and-status-wording-off-the-wire.md) | Accepted. |
| 0155 | [Speak DeepSeek reasoning without replaying its cost](0155-speak-deepseek-reasoning-without-replaying-its-cost.md) | Accepted. |
| 0156 | [Price each tool result once against the fold point](0156-price-each-tool-result-once-against-the-fold-point.md) | Accepted. |
| 0157 | [Keep commit messages and instructions off hidden model calls and off the repeated prompt](0157-keep-commit-messages-and-instructions-off-hidden-model-calls-and-off-the-repeated-prompt.md) | Accepted. |
| 0158 | [Cap the live line count while the fleet keeps its workers](0158-cap-the-live-line-count-while-the-fleet-keeps-its-workers.md) | Accepted. |
| 0159 | [Point a repeated read at the entry that already answered it](0159-point-a-repeated-read-at-the-entry-that-already-answered-it.md) | Accepted. |
| 0160 | [Shorten historical call ids and keep reasoning to the next call](0160-shorten-historical-call-ids-and-keep-reasoning-to-the-next-call.md) | Accepted. |
| 0161 | [Draw the line header and overview for a single line too](0161-draw-the-line-header-and-overview-for-a-single-line-too.md) | Accepted. Amends [138](0138-why-rows-are-flat-and-a-line-is-a-fixed-worktree.md) |
| 0162 | [Keep the repeat memory across read-only shells and match search globs by path](0162-keep-the-repeat-memory-across-read-only-shells-and-match-search-globs-by-path.md) | Accepted. Amends [159](0159-point-a-repeated-read-at-the-entry-that-already-answered-it.md) |
| 0163 | [Drop the upper-case effort and window pickers](0163-drop-the-upper-case-effort-and-window-pickers.md) | Accepted |
| 0164 | [Keep the first move of a repeated kind instead of refusing the whole block](0164-keep-the-first-move-of-a-repeated-kind-instead-of-refusing-the-whole-block.md) | Accepted. Amends |
| 0165 | [Why a forked line carries the history it was forked from](0165-why-a-forked-line-carries-the-history-it-was-forked-from.md) | Accepted. Amended by |
| 0166 | [Why search stays text and ripgrep stays in the shell](0166-why-search-stays-text-and-ripgrep-stays-in-the-shell.md) | Superseded by |
| 0167 | [Ping-pong between the default baseline and submodule baselines](0167-ping-pong-between-the-default-baseline-and-submodule-baselines.md) | Accepted. Amended by [181](0181-cap-the-ping-pong-at-a-fixed-number-of-rounds.md), |
| 0168 | [Say in the ground which language the answer speaks](0168-say-in-the-ground-which-language-the-answer-speaks.md) | Accepted. The clause this record put in the ground was dropped when the port |
| 0169 | [Bound a row at 32 rounds and continue only at the hard limit or dispatch](0169-bound-a-row-at-32-rounds-and-continue-only-at-the-hard-limit-or-dispatch.md) | Accepted. Amends [129](0129-why-the-round-limit-opens-the-row-the-answer-named-and-why-pearl-s-own-rows-are-drawn-dim.md) |
| 0170 | [Point a repeated shell read at the entry that already answered it](0170-point-a-repeated-shell-read-at-the-entry-that-already-answered-it.md) | Accepted. Amends [159](0159-point-a-repeated-read-at-the-entry-that-already-answered-it.md) |
| 0171 | [Keep the answer to a few sentences](0171-keep-the-answer-to-a-few-sentences.md) | Accepted |
| 0172 | [Hand a finished row its names and what it established](0172-hand-a-finished-row-its-names-and-what-it-established.md) | Accepted. Amends [124](0124-why-a-row-states-a-price-without-a-gate.md) and |
| 0173 | [Give a row its own tree's instructions and keep nested checkouts out of the launch ground](0173-give-a-row-its-own-tree-s-instructions-and-keep-nested-checkouts-out-of-the-launch-ground.md) | Accepted. Amends [157](0157-keep-commit-messages-and-instructions-off-hidden-model-calls-and-off-the-repeated-prompt.md) |
| 0174 | [Read the launch tree once before the first frame](0174-read-the-launch-tree-once-before-the-first-frame.md) | Accepted. Extends [167](0167-ping-pong-between-the-default-baseline-and-submodule-baselines.md) |
| 0175 | [Price each bill once and hold the spend line for a second](0175-price-each-bill-once-and-hold-the-spend-line-for-a-second.md) | Accepted. Extends [98](0098-why-money-on-the-status-line-names-an-interval.md) and |
| 0176 | [Share the snapshot's documents and let an idle screen park](0176-share-the-snapshot-s-documents-and-let-an-idle-screen-park.md) | Accepted. |
| 0177 | [Cap nextest workers on Windows and serialize the sandbox stories](0177-cap-nextest-workers-on-windows-and-serialize-the-sandbox-stories.md) | Accepted. |
| 0178 | [Read the ignore file before starting git](0178-read-the-ignore-file-before-starting-git.md) | Accepted. Amends [174](0174-read-the-launch-tree-once-before-the-first-frame.md): |
| 0179 | [Read the bills off the log after the first frame](0179-read-the-bills-off-the-log-after-the-first-frame.md) | Accepted. Amends [174](0174-read-the-launch-tree-once-before-the-first-frame.md): |
| 0180 | [Why a fork stops at the row under the cursor](0180-why-a-fork-stops-at-the-row-under-the-cursor.md) | Accepted. Amends |
| 0181 | [Cap the ping-pong at a fixed number of rounds](0181-cap-the-ping-pong-at-a-fixed-number-of-rounds.md) | Accepted. Amends |
| 0182 | [Put the reply before the next block so prose after it loses no keys](0182-put-the-reply-before-the-next-block-so-prose-after-it-loses-no-keys.md) | Accepted |
| 0183 | [Refuse a commit that repeats the subject on top](0183-refuse-a-commit-that-repeats-the-subject-on-top.md) | Accepted |
| 0184 | [Why the surface measures glyphs by the terminal's width mode](0184-why-the-surface-measures-glyphs-by-the-terminal-s-width-mode.md) | Accepted. Amends [133](0133-why-every-badge-is-a-glyph-an-ambiguous-width-terminal-cannot-widen.md) |
| 0185 | [Why the files list is read from the queue on every frame](0185-why-the-files-list-is-read-from-the-queue-on-every-frame.md) | Accepted. Amends [137](0137-why-there-is-no-before-image-ledger-and-no-revert-tool.md). |
| 0186 | [Make aggressive run without a human and let a oneshot row finish inside itself](0186-make-aggressive-run-without-a-human-and-let-a-oneshot-row-finish-inside-itself.md) | Accepted. Amends [129](0129-why-the-round-limit-opens-the-row-the-answer-named-and-why-pearl-s-own-rows-are-drawn-dim.md) |
| 0187 | [Keep the soft nudge and hand the row back at the hard limit](0187-keep-the-soft-nudge-and-hand-the-row-back-at-the-hard-limit.md) | Accepted. Amends [186](0186-make-aggressive-run-without-a-human-and-let-a-oneshot-row-finish-inside-itself.md). |
| 0188 | [Budget an aggressive chain instead of capping each row](0188-budget-an-aggressive-chain-instead-of-capping-each-row.md) | Accepted. Amends [187](0187-keep-the-soft-nudge-and-hand-the-row-back-at-the-hard-limit.md). |
| 0189 | [Let the coordinator own a dispatch member's next move](0189-let-the-coordinator-own-a-dispatch-member-s-next-move.md) | Accepted. Amends [181](0181-cap-the-ping-pong-at-a-fixed-number-of-rounds.md) |
| 0190 | [Dispatch along the repository hierarchy](0190-dispatch-along-the-repository-hierarchy.md) | Accepted. Amends [167](0167-ping-pong-between-the-default-baseline-and-submodule-baselines.md). |
| 0191 | [Stream the reopen reads from the last launch](0191-stream-the-reopen-reads-from-the-last-launch.md) | Accepted. Amends [179](0179-read-the-bills-off-the-log-after-the-first-frame.md): |
| 0192 | [Let the line that dispatched own its continuation](0192-let-the-line-that-dispatched-own-its-continuation.md) | Accepted. Amends [190](0190-dispatch-along-the-repository-hierarchy.md). |
| 0193 | [Stamp each log entry with the time it was written](0193-stamp-each-log-entry-with-the-time-it-was-written.md) | Accepted |
| 0194 | [Bound a ping-pong chain by its uplink budget and name the continuation's boundary](0194-bound-a-ping-pong-chain-by-its-uplink-budget-and-name-the-continuation-s-boundary.md) | Accepted. Amended by |
| 0195 | [Let the origin checkout's own paths stay on the origin line](0195-let-the-origin-checkout-s-own-paths-stay-on-the-origin-line.md) | Accepted. Amends [190](0190-dispatch-along-the-repository-hierarchy.md). |
| 0196 | [Leave a row's uncommitted paths to the next row on its line](0196-leave-a-row-s-uncommitted-paths-to-the-next-row-on-its-line.md) | Accepted. Extends [151](0151-trust-a-row-s-own-commit-when-settling.md). |
| 0197 | [Retry a rejected push on a row after the one that lost the race](0197-retry-a-rejected-push-on-a-row-after-the-one-that-lost-the-race.md) | Accepted. |
| 0198 | [Weigh a carry page on the wire it will be sent as](0198-weigh-a-carry-page-on-the-wire-it-will-be-sent-as.md) | Accepted. |
| 0199 | [Let dispatch batches outlive member lines and account for every member](0199-let-dispatch-batches-outlive-member-lines-and-account-for-every-member.md) | Accepted. Amends [189](0189-let-the-coordinator-own-a-dispatch-member-s-next-move.md): |
| 0200 | [Make an aggressive chain budget-aware and keep it moving](0200-make-an-aggressive-chain-budget-aware-and-keep-it-moving.md) | Accepted. Amends [186](0186-make-aggressive-run-without-a-human-and-let-a-oneshot-row-finish-inside-itself.md) |
| 0201 | [Only a workline is never a dispatch target](0201-only-a-workline-is-never-a-dispatch-target.md) | Accepted. Amends |
| 0202 | [Let a settled dispatch wake its continuation and refuse a repeated failed action](0202-let-a-settled-dispatch-wake-its-continuation-and-refuse-a-repeated-failed-action.md) | Accepted. Amends |
| 0203 | [Let a developer launch turn the sandbox off and stop a row that keeps hitting it](0203-let-a-developer-launch-turn-the-sandbox-off-and-stop-a-row-that-keeps-hitting-it.md) | Accepted |
| 0204 | [Let a next block say whether its move is needed](0204-let-a-next-block-say-whether-its-move-is-needed.md) | Accepted. Amends |
| 0205 | [Keep one spare row below the queue cursor while the list continues](0205-keep-one-spare-row-below-the-queue-cursor-while-the-list-continues.md) | Accepted. Amends [135](0135-why-the-list-window-is-fixed-and-rows-are-cached-one-at-a-time.md)'s |
| 0206 | [Read the status row from the last minute's worst and default to cautious flow](0206-read-the-status-row-from-the-last-minute-s-worst-and-default-to-cautious-flow.md) | Accepted. Amends [186](0186-make-aggressive-run-without-a-human-and-let-a-oneshot-row-finish-inside-itself.md)'s |
| 0207 | [Why the ceiling continues a row and an answer does not](0207-why-the-ceiling-continues-a-row-and-an-answer-does-not.md) | Accepted. Supersedes the next-block parts of |
| 0208 | [Why a commit row opens no continuation](0208-why-a-commit-row-opens-no-continuation.md) | Accepted. Amends [207](0207-why-the-ceiling-continues-a-row-and-an-answer-does-not.md) |
| 0209 | [Why both flows share one round budget](0209-why-both-flows-share-one-round-budget.md) | Accepted. Amends [186](0186-make-aggressive-run-without-a-human-and-let-a-oneshot-row-finish-inside-itself.md), |
| 0210 | [Let a merge-commit row run the commit hand-off](0210-let-a-merge-commit-row-run-the-commit-hand-off.md) | Accepted. Amends [196](0196-leave-a-row-s-uncommitted-paths-to-the-next-row-on-its-line.md) |
| 0211 | [Halve the repeated context budgets](0211-halve-the-repeated-context-budgets.md) | Accepted. Amended by |
| 0212 | [Name a continuation after its chain root and settle the cut row first](0212-name-a-continuation-after-its-chain-root-and-settle-the-cut-row-first.md) | Accepted. Amends [207](0207-why-the-ceiling-continues-a-row-and-an-answer-does-not.md), |
| 0213 | [Remove flow modes and port FreeHand and mini-swe-agent verbatim](0213-remove-flow-modes-and-port-freehand-and-mini-swe-agent-verbatim.md) | Accepted. Supersedes the aggressive/cautious split of |
| 0214 | [Make context compression fixed and model-derived, and split line and submodule modules](0214-make-context-compression-fixed-and-model-derived-and-split-line-and-submodule-modules.md) | Accepted. Amends |
| 0215 | [Keep every system prompt in one module, locked by golden tests and an ADR](0215-keep-every-system-prompt-in-one-module-locked-by-golden-tests-and-an-adr.md) | Accepted. Amends |
| 0216 | [Keep request prefixes cache-stable and bound carried context](0216-keep-request-prefixes-cache-stable-and-bound-carried-context.md) | Accepted. Amends |
| 0217 | [Add a hidden developer help that lists hidden launch items](0217-add-a-hidden-developer-help-that-lists-hidden-launch-items.md) | Accepted |
| 0218 | [Remove the per-window spend notice](0218-remove-the-per-window-spend-notice.md) | Accepted. |
| 0219 | [Write the badge legend on the queue frame's bottom rule](0219-write-the-badge-legend-on-the-queue-frame-s-bottom-rule.md) | Accepted. Amends |
| 0220 | [Match the oneshot instance prompt to mini-swe-agent's rendered whitespace](0220-match-the-oneshot-instance-prompt-to-mini-swe-agent-s-rendered-whitespace.md) | Accepted. Amends [213](0213-remove-flow-modes-and-port-freehand-and-mini-swe-agent-verbatim.md). |
| 0221 | [Name the real tools in the normal row prompt and bound file inspection](0221-name-the-real-tools-in-the-normal-row-prompt-and-bound-file-inspection.md) | Accepted. Amends [213](0213-remove-flow-modes-and-port-freehand-and-mini-swe-agent-verbatim.md) |
| 0222 | [Blink a flash three times and wake on each edge](0222-blink-a-flash-three-times-and-wake-on-each-edge.md) | Accepted. Amends [176](0176-share-the-snapshot-s-documents-and-let-an-idle-screen-park.md)'s |
| 0223 | [Give each blink a full second and let the flash grow](0223-give-each-blink-a-full-second-and-let-the-flash-grow.md) | Accepted. Amends [222](0222-blink-a-flash-three-times-and-wake-on-each-edge.md). |
| 0224 | [Alert the cache share on the minute's average, not its worst sample](0224-alert-the-cache-share-on-the-minute-s-average-not-its-worst-sample.md) | Accepted. Amends |
| 0225 | [Alert the decode rate on a time-weighted minute rate, not its worst sample](0225-alert-the-decode-rate-on-a-time-weighted-minute-rate-not-its-worst-sample.md) | Accepted. Amends |
| 0226 | [Bound shell output and guide paths in the normal prompt](0226-bound-shell-output-and-guide-paths-in-the-normal-prompt.md) | Accepted. Amends [221](0221-name-the-real-tools-in-the-normal-row-prompt-and-bound-file-inspection.md) |
| 0227 | [Keep the act on hand to one row and unfold it with T](0227-keep-the-act-on-hand-to-one-row-and-unfold-it-with-t.md) | Accepted |
| 0228 | [Start a retried row with a fresh conversation](0228-start-a-retried-row-with-a-fresh-conversation.md) | Accepted. Amended by [237](0237-retry-a-lost-network-by-going-on-and-a-failed-task-by-starting-over.md): |
| 0229 | [Materialize submodules in a superproject worktree](0229-materialize-submodules-in-a-superproject-worktree.md) | Accepted. Complements [190](0190-dispatch-along-the-repository-hierarchy.md) |
| 0230 | [Send a oneshot row's model to the endpoint its candidate names](0230-send-a-oneshot-row-s-model-to-the-endpoint-its-candidate-names.md) | Accepted |
| 0231 | [Tell the human what a normal row is doing](0231-tell-the-human-what-a-normal-row-is-doing.md) | Accepted. Amended by |
| 0232 | [Split a typed draft into the rows it names](0232-split-a-typed-draft-into-the-rows-it-names.md) | Accepted. Amended by |
| 0233 | [Wait a minute out before a lost network fails a row](0233-wait-a-minute-out-before-a-lost-network-fails-a-row.md) | Accepted. Amended by [247](0247-retry-a-mid-stream-break-once-and-bill-the-round-it-lost.md) |
| 0234 | [Clip a working round's line beside its bill and frame its progress sentence](0234-clip-a-working-round-s-line-beside-its-bill-and-frame-its-progress-sentence.md) | Accepted |
| 0235 | [Record a oneshot row's rounds the way a normal row's are recorded](0235-record-a-oneshot-row-s-rounds-the-way-a-normal-row-s-are-recorded.md) | Accepted |
| 0236 | [Ask the human before a draft is split or a row is dispatched](0236-ask-the-human-before-a-draft-is-split-or-a-row-is-dispatched.md) | Accepted. Amends |
| 0237 | [Retry a lost network by going on and a failed task by starting over](0237-retry-a-lost-network-by-going-on-and-a-failed-task-by-starting-over.md) | Accepted. |
| 0238 | [Tell a fanned-out child which line it owns](0238-tell-a-fanned-out-child-which-line-it-owns.md) | Accepted. Amends |
| 0239 | [Give a rule's keys the accent hue and its border the terminal's own dim](0239-give-a-rule-s-keys-the-accent-hue-and-its-border-the-terminal-s-own-dim.md) | Accepted. Amends |
| 0240 | [Drop a mouse escape tail in a focused draft](0240-drop-a-mouse-escape-tail-in-a-focused-draft.md) | Accepted. Extends |
| 0241 | [Read a draft's split before it is committed and cut joins whole](0241-read-a-draft-s-split-before-it-is-committed-and-cut-joins-whole.md) | Accepted. Amends |
| 0242 | [Quote the person's own words so a row answers in their language](0242-quote-the-person-s-own-words-so-a-row-answers-in-their-language.md) | Accepted. Amends |
| 0243 | [Why a confined Windows row reads its toolchain and not its drive](0243-why-a-confined-windows-row-reads-its-toolchain-and-not-its-drive.md) | Accepted. Amends |
| 0244 | [Hold the row on a dispatch question and never route a row PEARL wrote](0244-hold-the-row-on-a-dispatch-question-and-never-route-a-row-pearl-wrote.md) | Accepted. Amends |
| 0245 | [Keep the line of a row waiting on an answer in the running view](0245-keep-the-line-of-a-row-waiting-on-an-answer-in-the-running-view.md) | Accepted. Amends |
| 0246 | [Give a Windows row its own read grant, a cmd shim editor and a lockless status poll](0246-give-a-windows-row-its-own-read-grant-a-cmd-shim-editor-and-a-lockless-status-poll.md) | Accepted. Amends |
| 0247 | [Retry a mid-stream break once and bill the round it lost](0247-retry-a-mid-stream-break-once-and-bill-the-round-it-lost.md) | Accepted. Amends [125](0125-why-answers-stream-and-the-wait-is-read-as-ttft-and-tpot.md) |
| 0248 | [Paint the words on a border with the bottom row's own dim](0248-paint-the-words-on-a-border-with-the-bottom-row-s-own-dim.md) | Accepted. Amends |
| 0249 | [Keep a oneshot row's effort its own and walk the whole ladder](0249-keep-a-oneshot-row-s-effort-its-own-and-walk-the-whole-ladder.md) | Accepted. Amends |
| 0250 | [Keep the question on the line while the answer is typed](0250-keep-the-question-on-the-line-while-the-answer-is-typed.md) | Accepted. Amends |
| 0251 | [Keep progress updates interactive and language rules on visible prose](0251-keep-progress-updates-interactive-and-language-rules-on-visible-prose.md) | Accepted. Amends |
| 0252 | [Ask before splitting on a joining word](0252-ask-before-splitting-on-a-joining-word.md) | Accepted. Amends |
| 0253 | [Search regex, context and file names without closing bash](0253-search-regex-context-and-file-names-without-closing-bash.md) | Accepted. Amends |

