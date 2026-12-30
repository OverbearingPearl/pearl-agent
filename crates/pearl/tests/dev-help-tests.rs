//! Stories for the developer help: hidden commands and flags stay out of the
//! public help, and one hidden flag prints the full launch surface.

use pearl_gwt::gwt;

fn args(words: &[&str]) -> Vec<String> {
    words.iter().map(|word| (*word).to_string()).collect()
}

gwt! {
    given "the public help"
    when "it is read"
    then "the hidden commands, flags and developer help itself are not shown" {
        let error = pearl_agent::plan(args(&["pearl", "--help"])).unwrap_err();
        let text = error.to_string();
        for hidden in [
            "--no-sandbox",
            "--dev-help",
            "Internal render check",
            "Internal key-usage report",
        ] {
            assert!(
                !text.contains(hidden),
                "`{hidden}` leaked into the public help: {text}"
            );
        }
    }
}

gwt! {
    given "a developer asking for the developer help"
    when "it is rendered"
    then "every launch command and flag is listed, hidden ones included" {
        assert_eq!(
            pearl_agent::plan(args(&["pearl", "--dev-help"])).unwrap(),
            pearl_agent::Plan::DevHelp
        );
        let text = pearl_agent::dev_help();
        for item in [
            "--dev-help",
            "--no-sandbox",
            "--allow-network",
            "--fresh",
            "run",
            "queue",
            "render",
            "usage",
            "compact",
            "price",
        ] {
            assert!(
                text.contains(item),
                "`{item}` is missing from the developer help: {text}"
            );
        }
        assert!(
            text.contains("PEARL_DEV=1"),
            "the developer help must say how to confirm --no-sandbox: {text}"
        );
    }
}
