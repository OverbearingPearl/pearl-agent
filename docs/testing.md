# Testing

Every test is a Given-When-Then story written with `gwt!` from `pearl-gwt`, in
`crates/<unit>/tests/`. The clauses are said, and the name is derived from them
— `given_<state>_when_<action>_then_<outcome>` — so the words in the report are
the words the author wrote and cannot drift from the body (ADR 53). A story
that touches the machine says what it touches before it touches it:
`effects(process);`, `effects(home);`, `effects(env);`.

`rstest` stays for fixtures and `#[case]` tables; a story parametrized by case
keeps a hand-written name.

The stories are the requirement document and the prose is its summary:
`README.md`, `README.zh-CN.md`, `docs/architecture.md` and `docs/roadmap.md` may
only claim what a story names. A story is written to be read as a requirement
by someone who will never open the file:

- **It starts where the person is** — a screen, a keystroke, a command line, a
  file on disk — never where the struct is. A story beginning "given a queue"
  is a unit test wearing a story's name: it can pass while no human can place
  anything.
- **The `when` is exactly one action.** Two actions are two stories, and the
  second is the one that gets forgotten.
- **It ends in what the person observes**: text on the screen, a badge that
  changed colour, a line in the log, an exit code. `Done` is a state; the
  observation is what that state puts in front of the eye.
- **It asserts the whole promise, not its first half** — not only that the work
  was done, but that the person can tell it was and read what came of it.
- **It fails without the feature.** An acceptance names what is true after the
  feature and what was true before it, and the story tells the two apart.

## Levels

The surface is tested at two levels: `crates/pearl-runner/tests/` drives the
queue as a program, and `crates/pearl/tests/` drives the product — a key
pressed, a screen rendered, a line read back — because an assertion on a node
state cannot fail when the render forgets to draw it. A capability with no story
at the second level is one nobody has promised the human.
