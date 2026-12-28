//! Stories for the merge row a finished submodule workline asks for: where
//! that row is read back once the submodule's own baseline is provisioned at
//! launch.

use pearl_core::{NodeState, Queue};
use pearl_gwt::gwt;

gwt! {
    given "a submodule workline whose merge row stands on it for want of a baseline"
    when "a launch discovers the submodule and provisions its baseline"
    then "the merge row is read back on the submodule baseline line, ahead of that line's rows" {
        let queue = Queue::new();
        queue.set_default_line("/repo", "/repo", "main", "abc");
        let work = queue.add_line(
            pearl_core::Line::workline(
                "pearl-agent-2",
                "/repo/pearl-agent",
                "/repo/.pearl-line-pearl-agent-2",
                "pearl/pearl-agent-2",
                "abc",
            )
            .owned()
            .submodule(),
        );
        assert!(
            queue.request_merge(work),
            "the workline could not ask for a merge"
        );
        let merge = queue
            .merge_row_for(work)
            .expect("the request did not create a merge row");
        assert_eq!(
            queue.line_of(merge),
            Some(work),
            "with no baseline yet the merge row should stand on the workline itself"
        );
        assert_eq!(queue.get(merge).unwrap().state, NodeState::Queued);

        let repos = vec![
            (String::from("rust"), std::path::PathBuf::from("/repo")),
            (
                String::from("pearl-agent"),
                std::path::PathBuf::from("/repo/pearl-agent"),
            ),
        ];
        assert_eq!(pearl_agent::auto_lines(&queue, &repos), 1);
        let baseline = queue
            .baseline_for_repo("/repo/pearl-agent")
            .expect("the launch did not provision a baseline for the submodule");

        assert_eq!(
            queue.line_of(merge),
            Some(baseline.id),
            "the merge row stayed behind on the workline after its baseline appeared"
        );
        let rows = pearl_ui::list_lines(&queue, 100);
        assert!(
            rows.iter()
                .any(|row| row.contains("Merge pearl/pearl-agent-2 into main")),
            "the list no longer shows the merge row: {rows:?}"
        );
        let order = queue.view_ids();
        let at = order
            .iter()
            .position(|id| *id == merge)
            .expect("the moved merge row is not shown");
        let before = order[..at]
            .iter()
            .filter(|id| queue.line_of(**id) == Some(baseline.id))
            .count();
        assert_eq!(
            before, 0,
            "the merge row is not the first row read back on its new baseline line"
        );
        assert_eq!(
            queue.get(merge).unwrap().title,
            "Merge pearl/pearl-agent-2 into main",
            "the moved row is the same request, not a new one"
        );
    }
}
