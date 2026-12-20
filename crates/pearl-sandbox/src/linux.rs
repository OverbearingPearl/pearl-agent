//! linux --- Landlock, the kernel's own unprivileged sandbox.
//!
//! Landlock lets a process restrict itself and every child it spawns, without
//! root. We build a ruleset in the parent and apply it in the child just
//! before exec: reads are allowed broadly, writes only under the workspace
//! root. No container, no daemon. The descriptors a shell opens for itself --
//! `/dev/fd`, `/dev/stdout`, `/dev/stderr` -- are the exception: they name the
//! child's descriptors rather than the parent's, so they are granted there.
//!
//! The network is the one thing this platform cannot say the way macOS says
//! it. Landlock's network rights are global and its port rules name a port
//! rather than an address, so "this machine only" has no spelling here: a
//! ruleset that handles the network denies every TCP bind and connect, the
//! loopback included (ADR 87). A launch nobody opened therefore has no
//! network at all, and `--allow-network` is what a command needs to reach
//! even a port on this machine.

use std::io;
use std::os::unix::process::CommandExt;
use std::process::Child;

use landlock::{
    ABI, Access, AccessFs, AccessNet, BitFlags, CompatLevel, Compatible, PathBeneath, PathFd,
    Ruleset, RulesetAttr, RulesetCreated, RulesetCreatedAttr,
};

use super::{Network, Policy};

/// What a launch is told when this kernel cannot shut the network.
///
/// A ruleset that cannot be built is a promise that cannot be kept, and the
/// one promise that must not degrade is the one that says the world is out: a
/// command that quietly runs with every socket open is worse than a command
/// that never starts.
const NO_NETWORK_CONFINEMENT: &str =
    "this kernel cannot confine the network (Landlock ABI 4 is required)";

/// The paths that name the descriptors of whoever opens them.
///
/// `/dev/fd`, `/dev/stdout` and `/dev/stderr` are the shell's own, and they
/// mean the child's rather than the parent's: a rule built here would name the
/// parent's pipe, which the kernel refuses, and would say nothing about the
/// descriptors the command actually runs with. So they are added in the child,
/// after its descriptors are in place.
const OWN_DESCRIPTORS: [&str; 3] = ["/dev/fd", "/dev/stdout", "/dev/stderr"];

/// The devices every policy may write: `2>/dev/null` writes nothing, so
/// refusing it fails a command that could not have changed anything.
const DEVICES: [&str; 2] = ["/dev/null", "/dev/zero"];

/// The ABI this launch's ruleset is built for.
///
/// A launch that shuts the network needs the ABI that learned about sockets;
/// one that leaves the network alone asks for nothing the kernel may lack.
fn abi_for(network: Network) -> ABI {
    match network {
        Network::Loopback => ABI::V4,
        Network::Any => ABI::V3,
    }
}

/// The network access rights this launch's ruleset handles.
///
/// Handling them and adding no rule is the whole of the decision on this
/// platform: every TCP bind and connect is then denied. An open launch
/// handles none of them, which leaves the network as the kernel has it.
pub fn net_access(network: Network) -> BitFlags<AccessNet> {
    match network {
        Network::Loopback => AccessNet::from_all(ABI::V4),
        Network::Any => BitFlags::EMPTY,
    }
}

/// The ruleset a command under `policy` and `network` is confined by.
///
/// Everything but the restriction itself is built here, in the parent, and
/// that is not a style choice: a `pre_exec` closure's error reaches the
/// parent as a bare `EINVAL`, because std sends the errno and drops the
/// words. A ruleset built in the child could refuse a launch and never say
/// what it refused, which is the one thing a refusal has to do.
fn confined(
    policy: Policy,
    network: Network,
    root: &str,
    scratch: Option<&std::path::Path>,
) -> io::Result<RulesetCreated> {
    // The filesystem half asks for what it has always asked for; the network
    // half asks for ABI 4, which is where Landlock learned about sockets.
    let abi = abi_for(network);
    let ruleset = Ruleset::default();
    // Hard requirement, and only for a launch that shuts the network: the
    // ruleset is then either the one this launch promised or an error, never a
    // quieter one that lets a command reach the world. An open launch asks
    // for nothing the kernel may lack, so it keeps the best effort it always
    // had.
    let ruleset = match network {
        Network::Loopback => ruleset.set_compatibility(CompatLevel::HardRequirement),
        Network::Any => ruleset,
    };
    // The network half first: on a kernel that has never heard of sockets it
    // is the half that cannot be kept, and the launch should say so rather
    // than whichever of the two halves the builder happened to reach first.
    let ruleset = if net_access(network).is_empty() {
        ruleset
    } else {
        ruleset
            .handle_access(net_access(network))
            .map_err(network_refused)?
    };
    // The filesystem half asks for what it has always asked for.
    let ruleset = ruleset
        .handle_access(AccessFs::from_all(abi))
        .map_err(to_io)?;
    let ruleset = ruleset.create().map_err(to_io)?;
    // Reads everywhere.
    let ruleset = ruleset
        .add_rule(PathBeneath::new(
            PathFd::new("/").map_err(to_io)?,
            AccessFs::from_read(abi),
        ))
        .map_err(to_io)?;
    // The null device, for every policy: `2>/dev/null` writes nothing, so
    // refusing it fails a command that could not have changed anything. The
    // descriptors a shell opens for itself are the child's to grant, and are
    // granted there.
    let mut ruleset = ruleset;
    for device in DEVICES {
        if let Ok(fd) = PathFd::new(device) {
            ruleset = ruleset
                .add_rule(PathBeneath::new(fd, rights_for(device, abi)))
                .map_err(to_io)?;
        }
    }
    // A scratch-only line gets the private root and nothing else. Landlock
    // has no notion of "root" here beyond the rule, so a command that tries
    // the trunk is refused by the kernel rather than by a command whitelist.
    let ruleset = if policy == Policy::ScratchOnly {
        let mut ruleset = ruleset;
        if let Some(dir) = scratch {
            if let Ok(fd) = PathFd::new(dir) {
                ruleset = ruleset
                    .add_rule(PathBeneath::new(fd, rights_for(dir, abi)))
                    .map_err(to_io)?;
            }
        }
        ruleset
    // Writes only under the workspace root, when the policy allows.
    } else if policy == Policy::WorkspaceWrite {
        let mut ruleset = ruleset
            .add_rule(PathBeneath::new(
                PathFd::new(root).map_err(to_io)?,
                rights_for(root, abi),
            ))
            .map_err(to_io)?;
        // A repository that lives outside the tree -- a submodule or a linked
        // worktree -- is where a commit writes.
        for dir in crate::repository_dirs(std::path::Path::new(root)) {
            if let Ok(fd) = PathFd::new(&dir) {
                ruleset = ruleset
                    .add_rule(PathBeneath::new(fd, rights_for(&dir, abi)))
                    .map_err(to_io)?;
            }
        }
        // Scratch space: a script, a log, a compiler's intermediate.
        for dir in crate::scratch_dirs() {
            if let Ok(fd) = PathFd::new(&dir) {
                ruleset = ruleset
                    .add_rule(PathBeneath::new(fd, rights_for(&dir, abi)))
                    .map_err(to_io)?;
            }
        }
        // The caches a commit hook's own tools write: pre-commit's patch, and
        // cargo's lock and registry.
        for dir in crate::cache_dirs() {
            if let Ok(fd) = PathFd::new(&dir) {
                ruleset = ruleset
                    .add_rule(PathBeneath::new(fd, rights_for(&dir, abi)))
                    .map_err(to_io)?;
            }
        }
        ruleset
    } else {
        ruleset
    };
    Ok(ruleset)
}

/// The ruleset the child restricts itself with, moved into `pre_exec`.
///
/// `pre_exec` asks for a closure that is `Send + Sync`, and the builder's
/// marker types do not say so about themselves. What it holds is a ruleset
/// descriptor and plain masks: it is moved into the child, used once, and
/// never shared, so the two markers say what is true of it.
struct ChildRuleset(Option<RulesetCreated>);

// SAFETY: the value owns a file descriptor and plain data, is moved into the
// child by `pre_exec`, and is consumed by the one call that uses it.
unsafe impl Send for ChildRuleset {}
// SAFETY: as above; nothing behind it is shared between threads.
unsafe impl Sync for ChildRuleset {}

/// Whether a rule can name `path` at all.
///
/// A rule the kernel refuses takes the ruleset down with it -- `add_rule`
/// consumes the ruleset it fails on -- so the question is asked of a ruleset
/// built only to answer it. The kernel refuses a path on an internal
/// filesystem with `EBADFD`: a pipe, a socket, the shell's own stdout while it
/// is being streamed. Such a descriptor needs no rule anyway: it is already
/// open, and Landlock judges a file by the path it was opened with.
fn nameable(path: &str, abi: ABI) -> bool {
    let Ok(fd) = PathFd::new(path) else {
        return false;
    };
    let Ok(probe) = Ruleset::default().handle_access(AccessFs::from_all(abi)) else {
        return false;
    };
    let Ok(probe) = probe.create() else {
        return false;
    };
    probe
        .add_rule(PathBeneath::new(fd, rights_for(path, abi)))
        .is_ok()
}

/// Spawn `program` under a Landlock ruleset applied in the child before exec.
pub fn spawn_confined(
    program: &str,
    args: &[String],
    policy: Policy,
    network: Network,
    root: &str,
    scratch: Option<&std::path::Path>,
    sink: super::Sink<'_>,
) -> io::Result<Child> {
    let root = root.to_string();
    // Built here so that a refusal is a sentence: see `confined`.
    let ruleset = confined(policy, network, &root, scratch)?;
    let abi = abi_for(network);
    let mut command = std::process::Command::new(program);
    command.args(args).current_dir(&root);
    // Named so a pearl inside this child does not try to apply a second
    // boundary, which Landlock cannot stack (ADR 128).
    command.env(crate::CONFINED_ENV, "1");
    super::stdio(&mut command, sink)?;
    let mut ruleset = ChildRuleset(Some(ruleset));
    unsafe {
        command.pre_exec(move || {
            let mut ruleset = ruleset
                .0
                .take()
                .expect("a ruleset restricts the one process it was made for");
            // The descriptors this process runs with, granted here because
            // they are this process's: see `OWN_DESCRIPTORS`.
            for path in OWN_DESCRIPTORS {
                if !nameable(path, abi) {
                    continue;
                }
                let Ok(fd) = PathFd::new(path) else {
                    continue;
                };
                ruleset = ruleset
                    .add_rule(PathBeneath::new(fd, rights_for(path, abi)))
                    .map_err(to_io)?;
            }
            ruleset.restrict_self().map_err(to_io)?;
            Ok(())
        });
    }
    command.spawn()
}

/// The rights a path may be granted.
///
/// A directory takes all of them; anything else takes the ones that mean
/// something for a file. Landlock refuses directory-only rights on a path
/// that is not a directory, and under a hard requirement that refusal is an
/// error rather than a quiet narrowing: `/dev/null` is a character device, and
/// asking it for `MakeReg` is asking for something that cannot be. The
/// best-effort half of this ruleset used to drop those rights without a word,
/// which is how the mistake survived until a launch that shuts the network
/// made the whole ruleset strict.
fn rights_for(path: impl AsRef<std::path::Path>, abi: ABI) -> BitFlags<AccessFs> {
    if path.as_ref().is_dir() {
        AccessFs::from_all(abi)
    } else {
        AccessFs::from_file(abi)
    }
}

/// The error a launch ends with when this kernel cannot shut the network.
///
/// A ruleset that cannot handle the network rights is a promise that cannot
/// be kept, and the one promise that must not degrade is the one that says
/// the world is out: a command that quietly runs with every socket open is
/// worse than a command that never starts. Only the network's own refusal
/// gets these words; a rule that could not be added says what it could not
/// add, because calling that a kernel problem would send the reader after the
/// wrong thing.
fn network_refused(e: impl std::fmt::Display) -> io::Error {
    io::Error::other(format!("{NO_NETWORK_CONFINEMENT}: {e}"))
}

fn to_io(e: impl std::fmt::Display) -> io::Error {
    io::Error::other(e.to_string())
}
