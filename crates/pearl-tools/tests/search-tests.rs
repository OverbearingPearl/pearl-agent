//! Stories for finding a line without a shell: the narrowing a `grep
//! --include` was reached for, and the ignored paths it never saw.

use std::fs;
use std::path::Path;

use pearl_tools::scope::Scope;
use pearl_tools::search;

fn tree(root: &Path) {
    fs::create_dir(root.join("ci")).unwrap();
    fs::create_dir(root.join("src")).unwrap();
    fs::write(root.join("ci/release.yml"), "name: melpa\non: push\n").unwrap();
    fs::write(root.join("ci/notes.md"), "melpa is the archive\n").unwrap();
    fs::write(root.join("src/lib.rs"), "// melpa does not belong here\n").unwrap();
}

// The name a model reads out of `pwd` or a compiler error is an absolute path,
// and `read` has always taken it when it points inside the root. A search that
// refused it was the tool sending the model back to the shell for a name it had
// just been handed, so the one boundary now answers for both tools.
#[test]
fn given_a_root_inside_absolute_name_when_the_search_runs_then_it_is_the_same_tree_and_finds_the_hit()
 {
    let dir = tempfile::TempDir::new().unwrap();
    tree(dir.path());
    let inside = dir.path().join("ci");
    let spelled = inside.to_str().unwrap();

    let found = search::lines_with_scope(
        dir.path(),
        Some(spelled),
        "melpa",
        false,
        Some("*.yml"),
        &Scope::new(dir.path()),
    )
    .unwrap();

    assert_eq!(found.hits, vec!["ci/release.yml:1:name: melpa".to_string()]);
    assert_eq!(
        found.files, 1,
        "the narrowing is the whole of `ci` and not the tree above it"
    );
}

// A name that points outside is still refused, and the refusal has to carry the
// root: the model that spelled the wrong tree cannot guess its way back in a
// round it never gets to spend.
#[test]
fn given_a_name_outside_the_root_when_the_search_runs_then_it_is_refused_with_the_root_in_the_words()
 {
    let dir = tempfile::TempDir::new().unwrap();
    tree(dir.path());
    let elsewhere = tempfile::TempDir::new().unwrap();
    fs::write(elsewhere.path().join("lib.rs"), "// melpa\n").unwrap();

    let refused = search::lines(
        dir.path(),
        Some(elsewhere.path().to_str().unwrap()),
        "melpa",
        false,
    )
    .unwrap_err();

    let said = refused.to_string();
    assert!(
        said.contains("workspace root is ") && said.contains(dir.path().to_str().unwrap()),
        "the refusal has to name the root it measured against, and said: {said}"
    );
}

// The log this search was written from has a command asking for "melpa" in
// five kinds of file (`grep -rn --include=*.yml --include=*.md`), and it is
// the shape that sends a model back to the shell: the narrowing is the part
// the search could not do. A row that cannot narrow has to read everything,
// and reading everything is how a build directory of tens of gigabytes gets
// walked to answer a question about a workflow file.
#[test]
fn given_hits_in_several_kinds_of_file_when_the_search_names_one_glob_then_only_those_files_answer()
{
    let dir = tempfile::TempDir::new().unwrap();
    tree(dir.path());

    let found = search::lines_with_scope(
        dir.path(),
        None,
        "melpa",
        false,
        Some("*.yml"),
        &Scope::new(dir.path()),
    )
    .unwrap();

    assert_eq!(found.hits, vec!["ci/release.yml:1:name: melpa".to_string()]);
    assert_eq!(
        found.files, 1,
        "a narrowing that reads everything is not one"
    );
}

#[test]
fn given_a_star_that_stands_for_a_run_when_the_glob_is_matched_then_the_whole_name_is_read() {
    for (glob, want) in [
        ("*.md", "ci/notes.md"),
        ("notes.*", "ci/notes.md"),
        ("*notes*", "ci/notes.md"),
        ("*.rs", "src/lib.rs"),
    ] {
        let dir = tempfile::TempDir::new().unwrap();
        tree(dir.path());
        let found = search::lines_with_scope(
            dir.path(),
            None,
            "melpa",
            false,
            Some(glob),
            &Scope::new(dir.path()),
        )
        .unwrap();
        assert!(
            found.hits.iter().all(|hit| hit.starts_with(want)),
            "{glob} answered with {:?}",
            found.hits
        );
        assert!(
            !found.hits.is_empty(),
            "{glob} found nothing in a tree that has it"
        );
    }
}

#[test]
fn given_a_glob_that_matches_nothing_when_the_search_runs_then_it_says_so_rather_than_returning_the_tree()
 {
    let dir = tempfile::TempDir::new().unwrap();
    tree(dir.path());
    let found = search::lines_with_scope(
        dir.path(),
        None,
        "melpa",
        false,
        Some("*.toml"),
        &Scope::new(dir.path()),
    )
    .unwrap();
    assert!(found.hits.is_empty());
    assert_eq!(found.files, 0);
}

#[test]
fn given_a_cargo_target_dir_in_the_workspace_when_the_scope_is_read_then_the_build_output_is_hidden()
 {
    let dir = tempfile::TempDir::new().unwrap();
    fs::create_dir_all(dir.path().join(".cargo-check-target/debug")).unwrap();
    fs::create_dir_all(dir.path().join("src")).unwrap();
    fs::write(
        dir.path().join(".cargo-check-target/debug/fingerprint"),
        "melpa\n",
    )
    .unwrap();
    fs::write(dir.path().join("src/lib.rs"), "// melpa\n").unwrap();

    let scope = Scope::new(dir.path());
    assert!(scope.hidden(Path::new(".cargo-check-target/debug/fingerprint")));

    let found = search::lines_with_scope(dir.path(), None, "melpa", false, None, &scope).unwrap();
    assert_eq!(found.hits, vec!["src/lib.rs:1:// melpa".to_string()]);
}
