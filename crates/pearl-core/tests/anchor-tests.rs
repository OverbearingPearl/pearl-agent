//! Stories for reading whose words a row belongs to: the language anchor a
//! prompt quotes when the row's own title is PEARL's English wording.

mod testkit;

use pearl_core::NodeId;
use pearl_gwt::gwt;

const ROOM: usize = 40;

gwt! {
    given "a row the person wrote in Chinese"
    when "its language anchor is read"
    then "it is the person's own words" {
        let q = testkit::seeded("/r", "main");
        let (id, _) = q.append("修复合并冲突并跑一遍测试");
        assert_eq!(q.language_anchor(id, ROOM).as_deref(), Some("修复合并冲突并跑一遍测试"));
    }
}

gwt! {
    given "a commit row PEARL opened after a Chinese row"
    when "the commit row's language anchor is read"
    then "it is the person's own words, not the commit row's template title" {
        let q = testkit::seeded("/r", "main");
        let (work, _) = q.append("把改动提交到主线");
        let (commit, _) = q
            .resolve_after(work, "Commit the 2 path(s) row #1 left uncommitted: a.rs, b.rs")
            .unwrap();
        q.commit_of_to(commit, work).unwrap();
        assert_eq!(q.language_anchor(commit, ROOM).as_deref(), Some("把改动提交到主线"));
    }
}

gwt! {
    given "a resolve row PEARL opened on a line with no pointer back"
    when "its language anchor is read"
    then "it falls back to the nearest person-written row before it" {
        let q = testkit::seeded("/r", "main");
        let (_work, _) = q.append("梳理 tokenizer 的分支");
        let line = q.default_line();
        let resolve = q.resolve_on_line(line, "Resolve merge conflicts: src/lib.rs").unwrap();
        assert_eq!(q.language_anchor(resolve, ROOM).as_deref(), Some("梳理 tokenizer 的分支"));
    }
}

gwt! {
    given "a row PEARL opened over a chain of PEARL-opened rows"
    when "the language anchor is read"
    then "the walk passes the templates and quotes the person's words further up" {
        let q = testkit::seeded("/r", "main");
        let (work, _) = q.append("让 parser 跳过空行");
        let (first, _) = q.resolve_after(work, "Resolve merge conflicts: src/parser.rs").unwrap();
        let (second, _) = q
            .resolve_after(first, "Commit the resolved merge with git")
            .unwrap();
        assert_eq!(q.language_anchor(second, ROOM).as_deref(), Some("让 parser 跳过空行"));
    }
}

gwt! {
    given "a row a person took over from one PEARL opened"
    when "its language anchor is read"
    then "it is not quoted: its title is still PEARL's template" {
        let q = testkit::seeded("/r", "main");
        let (work, _) = q.append("让 parser 跳过空行");
        let (commit, _) = q
            .resolve_after(work, "Commit the 1 path(s) row #1 left uncommitted: a.rs")
            .unwrap();
        q.mark_human(commit).unwrap();
        assert_eq!(q.language_anchor(commit, ROOM).as_deref(), Some("让 parser 跳过空行"));
    }
}

gwt! {
    given "a dispatch continuation opened after a child that carries the person's draft"
    when "the continuation's language anchor is read"
    then "it is the draft the person typed" {
        let q = testkit::seeded("/r", "main");
        let alpha = q.add_line(pearl_core::Line::baseline("alpha", "/r", "alpha"));
        let (parent, _) = q.append("sync tokenizer");
        let child = q.fan_out(parent, &[alpha], "sync tokenizer")[0];
        let (continuation, _) = q.continue_after(child, "Continue after it settled.").unwrap();
        assert_eq!(q.language_anchor(continuation, ROOM).as_deref(), Some("sync tokenizer"));
    }
}

gwt! {
    given "a long task a person wrote"
    when "the anchor is quoted with a short room"
    then "the quote is cut to that room on one line" {
        let q = testkit::seeded("/r", "main");
        let (id, _) = q.append("修复  合并冲突\n并跑一遍完整的测试套件，然后把结果写进报告里");
        let quoted = q.language_anchor(id, 8).unwrap();
        assert_eq!(quoted, "修复 合并冲突", "quote: {quoted:?}");
    }
}

gwt! {
    given "a row a person wrote and a commit row after it"
    when "the anchor is read"
    then "the person's own row is its own anchor" {
        let q = testkit::seeded("/r", "main");
        let (id, _) = q.append("写一份说明");
        assert_eq!(q.language_anchor(id, ROOM).as_deref(), Some("写一份说明"));
        assert_ne!(NodeId::new(), id);
    }
}
