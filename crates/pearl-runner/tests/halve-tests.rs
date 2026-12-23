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

gwt! {
    given "a logged round whose tool results came back in a different order from its calls"
    when "the history is replayed"
    then "each result follows its call in call order" {
        let calls = r#"[{"id":"c1","type":"function","function":{"name":"bash","arguments":"{}"}},{"id":"c2","type":"function","function":{"name":"surface","arguments":"{}"}}]"#;
        let entries = vec![
            Entry::new(1, LogRole::User, "do both"),
            Entry::asked(2, calls, ""),
            Entry::answered(3, "c2", "the surface"),
            Entry::answered(4, "c1", "the shell"),
        ];
        let borrowed = replay(&entries);
        let owned = replay_owned(entries);
        assert_eq!(borrowed, owned, "the borrowed and owned replays disagree");
        let roles: Vec<Role> = borrowed.iter().map(|m| m.role).collect();
        assert_eq!(roles, vec![Role::User, Role::Assistant, Role::Tool, Role::Tool]);
        let calls: Vec<&str> = borrowed[1]
            .tool_calls
            .iter()
            .map(|call| call.id.as_str())
            .collect();
        assert_eq!(calls, vec!["c1", "c2"], "the calls kept their order");
        let results: Vec<&str> = borrowed[2..]
            .iter()
            .map(|message| message.tool_call_id.as_deref().unwrap_or(""))
            .collect();
        assert_eq!(
            results,
            vec!["c1", "c2"],
            "the results were not put back in call order"
        );
        assert_eq!(borrowed[2].content, "the shell");
        assert_eq!(borrowed[3].content, "the surface");
    }
}

gwt! {
    given "a logged round with duplicate and orphan tool results"
    when "the history is replayed"
    then "only one result per call survives, in call order" {
        let calls = r#"[{"id":"c1","type":"function","function":{"name":"bash","arguments":"{}"}},{"id":"c2","type":"function","function":{"name":"bash","arguments":"{}"}}]"#;
        let entries = vec![
            Entry::new(1, LogRole::User, "do both"),
            Entry::asked(2, calls, ""),
            Entry::answered(3, "c2", "second"),
            Entry::answered(4, "c1", "first"),
            Entry::answered(5, "c1", "duplicate"),
            Entry::answered(6, "ghost", "orphan"),
        ];
        let messages = replay(&entries);
        let roles: Vec<Role> = messages.iter().map(|m| m.role).collect();
        assert_eq!(
            roles,
            vec![Role::User, Role::Assistant, Role::Tool, Role::Tool],
            "a duplicate or orphan result reached the wire: {messages:?}"
        );
        let results: Vec<(String, String)> = messages[2..]
            .iter()
            .map(|m| {
                (
                    m.tool_call_id.clone().unwrap_or_default(),
                    m.content.clone(),
                )
            })
            .collect();
        assert_eq!(
            results,
            vec![
                (String::from("c1"), String::from("first")),
                (String::from("c2"), String::from("second")),
            ]
        );
    }
}

gwt! {
    given "two interleaved conversations whose tool results landed after both calls"
    when "the history is replayed"
    then "no call is left unanswered and no result is left without its call" {
        let c1 = r#"[{"id":"c1","type":"function","function":{"name":"bash","arguments":"{}"}}]"#;
        let c2 = r#"[{"id":"c2","type":"function","function":{"name":"bash","arguments":"{}"}}]"#;
        let entries = vec![
            Entry::new(1, LogRole::User, "one"),
            Entry::asked(2, c1, ""),
            Entry::new(3, LogRole::User, "two"),
            Entry::asked(4, c2, ""),
            Entry::answered(5, "c1", "answer one"),
            Entry::answered(6, "c2", "answer two"),
        ];
        let messages = replay(&entries);
        let roles: Vec<Role> = messages.iter().map(|m| m.role).collect();
        assert_eq!(
            roles,
            vec![Role::User, Role::User, Role::Assistant, Role::Tool],
            "an interleaved round survived intact: {messages:?}"
        );
        assert_eq!(messages[2].tool_calls[0].id, "c2");
        assert_eq!(messages[3].tool_call_id.as_deref(), Some("c2"));
        assert_eq!(messages[3].content, "answer two");
    }
}
