//! pearl-skills --- the skills a tree and pearl's home offer for the work.
//!
//! A skill is a directory holding a `SKILL.md`: a frontmatter between two `---`
//! lines naming the skill and saying what it does, and the words that say how
//! to do it. A tree keeps its skills under `.agents/skills/<name>/SKILL.md`;
//! pearl's home (`PEARL_HOME`, or `$HOME/.pearl`) keeps the ones that hold for
//! every project under `<home>/skills/<name>/SKILL.md`. A skill of the tree
//! wins over one of pearl's home where the two share a name.
//!
//! The ground carries only each skill's name and description: the body is
//! asked for by name through the `skill` tool when the work needs it.

use std::path::{Path, PathBuf};

/// The file a skill is written in.
pub const NAME: &str = "SKILL.md";

/// Where a tree keeps its skills, relative to the root the work stands in:
/// the repository's own convention, so a tree's skills sit beside its
/// `AGENTS.md` instructions.
const TREE_DIR: &str = ".agents/skills";

/// Where pearl's home keeps the skills for every project.
const HOME_DIR: &str = "skills";

/// How much of a skill file is read at most.
const MAX_BYTES: usize = 32 * 1024;

/// One skill as it was found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Skill {
    /// The name the skill is asked for by: the frontmatter `name`, or the
    /// directory name when the file does not give one.
    pub name: String,
    /// One line saying what the skill does, as the ground carries it.
    pub description: String,
    /// The words that say how to do it.
    pub body: String,
    /// Where the file stands: `~/.pearl/skills/<name>/SKILL.md` for a
    /// user-level skill, or `.agents/skills/<name>/SKILL.md` for the tree's.
    pub path: PathBuf,
}

/// Every skill on offer: pearl's home first, the tree's after it, so a tree
/// skill replaces a user-level one of the same name.
pub fn discover(home: Option<&Path>, root: &Path) -> Vec<Skill> {
    let mut skills = Vec::new();
    if let Some(home) = home {
        read_dir_skills(&home.join(HOME_DIR), true, &mut skills);
    }
    let mut tree = Vec::new();
    read_dir_skills(&root.join(TREE_DIR), false, &mut tree);
    for skill in tree {
        if let Some(at) = skills.iter().position(|s| s.name == skill.name) {
            skills[at] = skill;
        } else {
            skills.push(skill);
        }
    }
    skills.sort_by(|a, b| a.name.cmp(&b.name));
    skills
}

/// The block the ground carries: each skill by name and one line of what it
/// does, or nothing at all when neither place has one.
pub fn names_block(root: &Path) -> String {
    names_block_for(pearl_instructions::home().as_deref(), root)
}

/// The same block, with pearl's home named rather than looked up.
pub fn names_block_for(home: Option<&Path>, root: &Path) -> String {
    let skills = discover(home, root);
    if skills.is_empty() {
        return String::new();
    }
    let mut said = String::from(
        "\n\nSkills this work may call by name, each with what it does. They are not \
         part of the task until you ask for one: call the `skill` tool with `{\"name\": \
         \"...\"}` and its words come back in the tool's answer.",
    );
    for skill in &skills {
        if skill.description.is_empty() {
            said.push_str(&format!("\n- {} ({})", skill.name, skill.path.display()));
        } else {
            said.push_str(&format!(
                "\n- {}: {} ({})",
                skill.name,
                skill.description,
                skill.path.display()
            ));
        }
    }
    said
}

/// What the `skill` tool says when the model asks for one by name: the body of
/// the skill, or a line naming the ones that exist.
pub fn answer(root: &Path, name: &str) -> String {
    answer_for(pearl_instructions::home().as_deref(), root, name)
}

/// The same answer, with pearl's home named rather than looked up.
pub fn answer_for(home: Option<&Path>, root: &Path, name: &str) -> String {
    let skills = discover(home, root);
    let asked = name.trim();
    if let Some(skill) = skills.iter().find(|s| s.name == asked) {
        return if skill.body.is_empty() {
            format!("skill `{asked}` has no words beyond its description")
        } else {
            format!("# skill: {}\n\n{}", skill.name, skill.body)
        };
    }
    if skills.is_empty() {
        return format!("no skill goes by `{asked}`: this work has no skills on offer");
    }
    let known: Vec<&str> = skills.iter().map(|s| s.name.as_str()).collect();
    format!(
        "no skill goes by `{asked}`; the skills on offer are: {}",
        known.join(", ")
    )
}

/// Read `<base>/<name>/SKILL.md` for each directory under `base`.
fn read_dir_skills(base: &Path, user_level: bool, out: &mut Vec<Skill>) {
    let Ok(entries) = std::fs::read_dir(base) else {
        return;
    };
    let mut dirs: Vec<String> = entries
        .filter_map(|entry| entry.ok())
        .filter(|entry| {
            entry
                .file_type()
                .map(|kind| kind.is_dir() && !kind.is_symlink())
                .unwrap_or(false)
        })
        .filter_map(|entry| entry.file_name().into_string().ok())
        .filter(|name| !name.starts_with('.'))
        .collect();
    dirs.sort();
    for dir in dirs {
        let file = base.join(&dir).join(NAME);
        if let Some(skill) = read_skill(&file, &dir, user_level) {
            out.push(skill);
        }
    }
}

/// Read one `SKILL.md`: the frontmatter's `name` and `description`, and the
/// body after it. A file with neither a name (other than its directory's) nor
/// a description nor a body says nothing and is not a skill.
fn read_skill(file: &Path, dir: &str, user_level: bool) -> Option<Skill> {
    let raw = std::fs::read_to_string(file).ok()?;
    let raw = raw.trim_start_matches('\u{feff}').replace("\r\n", "\n");
    let (front, body) = split_frontmatter(&raw);
    let name = front
        .as_ref()
        .and_then(|f| field(f, "name"))
        .unwrap_or_else(|| dir.to_string());
    let description = front
        .as_ref()
        .and_then(|f| field(f, "description"))
        .unwrap_or_default();
    let body = clip(body.trim().to_string());
    if description.is_empty() && body.is_empty() {
        return None;
    }
    let path = if user_level {
        PathBuf::from(format!("~/.pearl/{HOME_DIR}/{dir}/{NAME}"))
    } else {
        PathBuf::from(format!("{TREE_DIR}/{dir}/{NAME}"))
    };
    Some(Skill {
        name,
        description,
        body,
        path,
    })
}

/// Split a file into its frontmatter (between two `---` lines at the top) and
/// the body after it. A file with no frontmatter has the whole of itself as
/// its body.
fn split_frontmatter(raw: &str) -> (Option<String>, &str) {
    let rest = match raw.strip_prefix("---\n") {
        Some(rest) => rest,
        None => return (None, raw),
    };
    let Some(end) = rest.find("\n---") else {
        return (None, raw);
    };
    let after = &rest[end + 4..];
    let body = after.strip_prefix('\n').unwrap_or(after);
    (Some(rest[..end].to_string()), body)
}

/// One `key: value` from the frontmatter, with surrounding quotes taken off.
fn field(front: &str, key: &str) -> Option<String> {
    for line in front.lines() {
        let Some(rest) = line.trim().strip_prefix(key) else {
            continue;
        };
        let Some(value) = rest.trim_start().strip_prefix(':') else {
            continue;
        };
        let value = value.trim().trim_matches('"').trim_matches('\'').trim();
        if !value.is_empty() {
            return Some(value.to_string());
        }
    }
    None
}

/// Cut a body at a character boundary, saying that it was cut.
fn clip(words: String) -> String {
    if words.len() <= MAX_BYTES {
        return words;
    }
    let mut cut = MAX_BYTES;
    while cut > 0 && !words.is_char_boundary(cut) {
        cut -= 1;
    }
    format!(
        "{}\n\n(the rest of this skill was not read: it is longer than the ground carries)",
        &words[..cut]
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use rstest::rstest;
    use tempfile::TempDir;

    fn write_skill(dir: &Path, name: &str, text: &str) {
        let path = dir.join(name);
        std::fs::create_dir_all(&path).unwrap();
        std::fs::write(path.join(NAME), text).unwrap();
    }

    #[rstest]
    fn given_no_skills_when_the_ground_is_written_then_nothing_is_said() {
        let home = TempDir::new().unwrap();
        let root = TempDir::new().unwrap();
        assert_eq!(names_block_for(Some(home.path()), root.path()), "");
        assert_eq!(names_block_for(None, root.path()), "");
    }

    #[rstest]
    fn given_a_tree_skill_and_a_user_skill_of_the_same_name_when_they_are_read_then_the_tree_one_wins()
     {
        let home = TempDir::new().unwrap();
        let root = TempDir::new().unwrap();
        write_skill(
            &home.path().join(HOME_DIR),
            "deploy",
            "---\nname: deploy\ndescription: user-level deploy\n---\nuser body\n",
        );
        write_skill(
            &root.path().join(TREE_DIR),
            "deploy",
            "---\nname: deploy\ndescription: tree deploy\n---\ntree body\n",
        );

        let skills = discover(Some(home.path()), root.path());

        assert_eq!(skills.len(), 1, "a skill was counted twice: {skills:?}");
        assert_eq!(skills[0].description, "tree deploy");
        assert_eq!(skills[0].body, "tree body");
    }

    #[rstest]
    fn given_a_skill_without_a_description_when_it_is_read_then_it_is_not_on_offer() {
        let home = TempDir::new().unwrap();
        let root = TempDir::new().unwrap();
        write_skill(
            &root.path().join(TREE_DIR),
            "empty",
            "---\nname: empty\n---\n",
        );

        assert!(discover(Some(home.path()), root.path()).is_empty());
    }

    #[rstest]
    fn given_a_skill_when_the_ground_is_written_then_the_name_is_said_and_the_body_is_kept_for_the_tool()
     {
        let home = TempDir::new().unwrap();
        let root = TempDir::new().unwrap();
        write_skill(
            &root.path().join(TREE_DIR),
            "commit",
            "---\nname: commit\ndescription: commit with named paths\n---\n\
             never use git commit -a\n",
        );

        let said = names_block_for(Some(home.path()), root.path());
        assert!(said.contains("commit"), "the skill is not named: {said}");
        assert!(
            said.contains("commit with named paths"),
            "the skill's description is not said: {said}"
        );
        assert!(
            !said.contains("never use git commit -a"),
            "the body was sent before it was asked for: {said}"
        );

        let answered = answer_for(Some(home.path()), root.path(), "commit");
        assert!(
            answered.contains("never use git commit -a"),
            "the skill tool did not return the body: {answered}"
        );
    }

    #[rstest]
    fn given_an_unknown_skill_name_when_it_is_asked_for_then_the_answer_names_the_ones_on_offer() {
        let home = TempDir::new().unwrap();
        let root = TempDir::new().unwrap();
        write_skill(
            &root.path().join(TREE_DIR),
            "commit",
            "---\nname: commit\ndescription: how to commit\n---\nbody\n",
        );

        let answered = answer_for(Some(home.path()), root.path(), "nope");

        assert!(answered.contains("no skill goes by `nope`"), "{answered}");
        assert!(answered.contains("commit"), "{answered}");
    }
}
