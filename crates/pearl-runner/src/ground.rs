//! ground --- the words a task is born with, and where its work is allowed.
//!
//! The words name the root, what the policy allows, what to do about a file
//! outside it, which tool each kind of work belongs to, and the two rules a
//! long task is lost without: the reads you already know you need belong in
//! one message, and the message is the whole task. The tool rules are here
//! because the log they were read from said the model reached for the shell
//! for what the tools were built for: nearly every command carried a cd
//! prefix the working directory had already made true, one command in three
//! was a grep or a sed the search and read tools answer without paying a
//! workspace baseline, and files were written by redirect when the write
//! tool records a before-snapshot of just that file.

use pearl_tools::sandbox::{Network, Policy};
use std::path::Path;

/// The words a task is born with.
pub fn words(root: &Path, policy: Policy, network: Network) -> String {
    format!(
        "{}{}\n\n\
         Every round sends this conversation again, so the reads you already \
         know you need belong in one message: `read` takes `paths` and answers \
         each file under its own name, so ten files are one round instead of \
         ten. Three asked for together cost one round, three asked one at a \
         time cost three.\n\n\
         The human's message is the whole task. Answer it, and stop. A message that \
         asks for no work -- a greeting, a question about this window -- is answered \
         in words, in one round, with no tool called. read, search and bash are for \
         work the message asks for, not for getting your bearings: nothing in this \
         directory is yours to fix, tidy or survey unless the message says so.\n\n\
         A picture on this row is named by a `📎` line in the report. Call `look` \
         with its label when you need the pixels again; a file path and a text \
         description are not the picture. If the picture left the window, `look` \
         brings it back as an image in the tool answer. If the row has no picture \
         and the pixels matter, call `request_image` with the reason and wait: the \
         human attaches one on this row, or answers with words. Never capture a \
         screen yourself.\n\n\
         Your first message is what the work will cost, not the work: no tool call, \
         one sentence naming the change you will make, then a block that opens with \
         ```plan, three lines -- rounds: 8, tokens: 150k, minutes: 1 -- and the \
         fence again. \
         Rounds are the requests the row will make. Tokens are the whole row's \
         bill, not one request -- every round re-sends the conversation, so N rounds \
         cost roughly N times one round's weight. Minutes are the row's own clock: \
         the wait for the model plus the tools it calls, not your sense of how long \
         the whole human task feels; a ten-round row usually takes about a minute. \
         The numbers are recorded, not a \
         gate: nothing waits on them and no key is pressed, and the row does the work \
         it was given. Talk yourself out of work \
         you do not need while you price it, \
         because the estimate is what the human will hold the row to: the report \
         beside it prints the promise and every round's bill, and the rows after this \
         one price their work against how far off it ran. Start from the price anchor \
         above unless this task is plainly smaller or larger, and say why in the \
         sentence before the block. A plan that runs out means \
         the next message is the change or the reason there is none. A plan is not an \
         answer: \
         the round after it is the work, so do not end on what you are about to do -- \
         do it, or write the answer, or say in one sentence what is blocking you.\n\n\
         Before you price, read the line above yours: it names the last rows on this \
         tree, what each promised and what it spent, and how far off it ran; the \
         anchor beside it says what to start from. A tree \
         with a history is a tree whose prices can be checked -- if rows like this one \
         ran to three times the rounds they named, say so in your numbers instead of \
         repeating the estimate they all made.{}",
        place(root, policy, network),
        hand_off(),
        moves(),
    )
}

/// The same for a child: the same ground, said without the tool it does not
/// have, and with the message that started it named as the whole task.
pub fn child_words(root: &Path, policy: Policy, network: Network) -> String {
    format!(
        "{}{}\n\n\
         You are a child task: the reading you do stays here, and only your answer \
         goes back to the tree that asked for it.\n\n\
         Every round sends this conversation again, so the reads you already \
         know you need belong in one message: `read` takes `paths` and answers \
         each file under its own name, so ten files are one round instead of \
         ten. Three asked for together cost one round, three asked one at a \
         time cost three.\n\n\
         The message that started you is the whole task. Answer it, and stop. \
         A message that asks for no work is answered in words, in one round, with \
         no tool called. read, search and bash are for work the message asks for, \
         not for getting your bearings: nothing here is yours to fix, tidy or \
         survey unless the message says so.\n\n\
         Your first message is what the work will cost, not the work: no tool call, \
         one sentence naming what you will find, then a block that opens with \
         ```plan, three lines -- rounds: 8, tokens: 150k, minutes: 1 -- and the \
         fence again.",
        place(root, policy, network),
        ""
    )
}

/// Where the work is and what the policy allows there.
fn place(root: &Path, policy: Policy, network: Network) -> String {
    let allows = match policy {
        Policy::Full => String::from("This launch may write anywhere."),
        Policy::ScratchOnly => String::from(
            "This line may write only in its own scratch; ask for the write lane before changing the tree.",
        ),
        Policy::ReadOnly => {
            String::from("This launch does not write files: treat everything as read-only.")
        }
        Policy::WorkspaceWrite => format!(
            "Writes land under {} and the scratch roots, and nowhere else; the \
             operating system refuses the rest.",
            root.display()
        ),
    };
    // Said only when a human opened it: a model told the world is out on
    // every launch would learn to reach for it, and the silence is the
    // default the sandbox actually keeps.
    let reach = if network == Network::Any {
        " This launch may reach the network."
    } else {
        ""
    };
    format!(
        "You work inside {}. {allows}{reach} To change a file outside that ground, say in your \
         answer what should change there instead of trying to save it.\n\n\
         Commands already run in that root: a cd prefix is never needed.\n\n\
         Reading a file and finding text belong to read and search: they skip the \
         workspace baseline every shell command pays, and a read of an unchanged file \
         answers in one line the second time. They also skip what git ignores, and a \
         recursive grep in the shell reads all of it -- build output, virtualenvs, \
         model weights, tens of gigabytes a row spends minutes on and gets one page \
         back. Writing a file belongs to write, not a shell redirect.\n\n\
         Other lines of work share this tree. When you commit, name the paths you \
         wrote with `git commit -- <paths>`; never use `git commit -a`, `git commit -am` \
         or `git add .`, which would carry another line's uncommitted files into your \
         commit. A commit that sweeps a file you did not write is named on your row.",
        root.display()
    )
}

/// How an answer a human will read ends: with the moves the model would make
/// next, in a block the surface reads out and offers one key at a time.
///
/// A child's answer is read by the tree that asked for it rather than by a
/// human, so a child is not asked for a block: three sentences of moves in a
/// parent's context would be chrome with nothing to press. That is why this
/// belongs to `words()` and not to `child_words()`.
fn moves() -> &'static str {
    "\n\nEnd every answer a human will read with three moves, one of each kind, and let \
     nothing follow them: a line that says ```next, then one move per line -- first the \
     move that finishes what this row promised, second the move that splits the row \
     when the work turned out to be more than one ask, third the move that stops and \
     hands the rest to someone else, naming what it waits on -- then a line that says \
     ```. Each move is a sentence the human could send as it stands: something you know \
     how to do now, not a menu of things you might. Do not rank them and do not mark \
     one recommended: the human is choosing what the row should be, not who is right, \
     and a row that says which of its own moves is best is a row asking to be believed \
     rather than read. The surface reads the block out of the answer, so the human \
     never reads it as words; every move it names gets a key, and the human presses one \
     to have that sentence in the line they send from -- or ignores all three and types \
     their own."
}

/// The move a task may make when the reading is wide: hand it to a child.
/// Said as the scene, not as a window threshold -- a model cannot feel its
/// window filling, and a conditional it cannot check becomes a gate it never
/// opens. A child has no `subagent` tool, so it is not offered one.
fn hand_off() -> String {
    String::from(
        "\n\nUse the subagent tool when a question asks for a wide search or a lot of \
         reading across files that do not depend on each other -- even when there is \
         only one part. Each child's reading stays out of this conversation and only \
         what it found comes back. What it changes lands in this tree as one undo \
         when it settles; a file you changed meanwhile is refused rather than \
         overwritten.",
    )
}
