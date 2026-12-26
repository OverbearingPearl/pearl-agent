# pearl-skills

The skills a tree and pearl's home offer to the work, read from `SKILL.md` files.

A skill is a directory holding a `SKILL.md`: a frontmatter between two `---`
lines naming the skill and saying what it does, and the words that say how to do
it. A tree keeps its skills under `.agents/skills/<name>/SKILL.md`; pearl's home
(`PEARL_HOME`, or `$HOME/.pearl`) keeps the ones for every project under
`<home>/skills/<name>/SKILL.md`. A skill of the tree wins over one of pearl's
home where the two share a name.

`discover(home, root)` reads both places. `names_block(home, root)` turns them
into the few lines the ground carries -- each skill's name and description, never
its body. `answer(home, root, name)` is what the `skill` tool says when the model
asks for one by name: the body, or why no skill goes by that name.

## In the family

- **Built on:** `pearl-instructions`.
- **Used by:** `pearl-runner`.
