//! Stories for the replay plan: one pass over the log, the same wire for a
//! borrowed and an owned history.

use pearl_gwt::gwt;
use pearl_log::{Entry, Role as LogRole};
use pearl_provider::Role;
use pearl_runner::runner::{replay, replay_owned};

gwt! {
    given "a logged conversation with stale bookkeeping and a tool round"
    when "the history is replayed both borrowed and owned"
    then "only the newest system, the answered call and its result reach the wire" {
        let calls = r#"[{"id":"c1","type":"function","function":{"name":"bash","arguments":"{}"}},{"id":"c2","type":"function","function":{"name":"bash","arguments":"{}"}}]"#;
        let entries = vec![
            Entry::new(1, LogRole::System, "old system"),
            Entry::new(2, LogRole::Reasoning, "hidden thought"),
            Entry::new(3, LogRole::Queue, "{}"),
            Entry::new(4, LogRole::System, "new system"),
            Entry::new(5, LogRole::User, "do it"),
            Entry::asked(6, calls, ""),
            Entry::answered(7, "c1", "tool output"),
            Entry::new(8, LogRole::Assistant, "   "),
        ];
        let borrowed = replay(&entries);
        let owned = replay_owned(entries);
        assert_eq!(borrowed, owned, "the borrowed and owned replays disagree");
        let roles: Vec<Role> = borrowed.iter().map(|m| m.role).collect();
        assert_eq!(roles, vec![Role::System, Role::User, Role::Assistant, Role::Tool]);
        assert_eq!(borrowed[0].content, "new system");
        assert_eq!(borrowed[2].tool_calls.len(), 1);
        assert_eq!(borrowed[2].tool_calls[0].id, "c1");
        assert_eq!(borrowed[3].tool_call_id.as_deref(), Some("c1"));
        assert_eq!(borrowed[3].content, "tool output");
    }
}

gwt! {
    given "an assistant message that asked for a call nobody answered, with prose beside it"
    when "the history is replayed"
    then "the prose survives and the unanswered call is dropped" {
        let calls = r#"[{"id":"c9","type":"function","function":{"name":"bash","arguments":"{}"}}]"#;
        let entries = vec![Entry::asked(1, calls, "let me check"), Entry::answered(2, "orphan", "not asked")];
        let messages = replay(&entries);
        assert_eq!(messages.len(), 1, "an orphan result or an unanswered call reached the wire: {messages:?}");
        assert_eq!(messages[0].role, Role::Assistant);
        assert_eq!(messages[0].content, "let me check");
        assert!(messages[0].tool_calls.is_empty());
    }
}
