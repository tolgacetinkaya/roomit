//! Working-directory evidence for local analytics. None of these types enter
//! the live snapshot, the process table, or MCP responses.
use crate::{computer, gpu, inventory::Tool, locations, workspaces};
use roomit_core::Exclusions;
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, HashMap},
    path::Path,
};
use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Project {
    pub(crate) id: String,
    pub(crate) name: String,
}

pub(crate) struct Group {
    pub(crate) tool: Option<String>,
    pub(crate) project: Option<Project>,
    pub(crate) pids: Vec<u32>,
    pub(crate) gpu: gpu::Reading,
}

pub(crate) fn project(cwd: &Path, policy: &locations::Policy<'_>) -> Option<Project> {
    let local = policy.resolve(cwd).ok()?;
    let root = workspaces::project_folder(&local, policy.excluded, false)?;
    project_label(&root, policy.home)
}

// The storage index already identifies a root. Use the same opaque key as the
// live sampler without searching for a different parent after the scan.
pub(crate) fn project_label(root: &Path, home: &Path) -> Option<Project> {
    if home.starts_with(root) || root.components().any(|c| {
        c.as_os_str().to_str().is_some_and(|s| s.eq_ignore_ascii_case("node_modules"))
    }) {
        return None;
    }
    let name = root.file_name()?.to_str()?;
    if name.chars().any(char::is_control) { return None; }
    let path = root.to_str()?;
    let key = if cfg!(windows) { path.to_lowercase() } else { path.to_owned() };
    Some(Project {
        id: format!("{:x}", Sha256::digest(key.as_bytes())),
        name: name.chars().take(80).collect(),
    })
}

// A shared server or desktop application can handle many workspaces at once.
// Only match fixed switches and service tokens. Never resolve a path from
// command text, which may include a prompt or an unrelated file argument.
fn ambiguous_args<'a>(args: impl Iterator<Item=&'a str>) -> bool {
    args.take_while(|arg| *arg != "--").any(|arg| {
        let flag = arg.split_once('=').map_or(arg, |(name,_)| name);
        matches!(flag, "app-server" | "mcp-server" | "serve" | "server" | "web" |
            "daemon" | "remote-control" | "attach" | "--remote" | "--type" |
            "--cd" | "--cwd" | "--directory" | "--worktree" | "-w" | "--project")
            || flag.starts_with("-C")
    })
}

fn eligible(tool: &Tool, exe: &str, mode: &str) -> bool {
    if !tool.kind.contains("CLI") { return false; }
    let path = exe.replace('\\', "/").to_lowercase();
    if path.contains(".app/") || path.contains("/openai.codex_") ||
        path.contains("/windowsapps/") || path.contains("/resources/app/") ||
        path.contains("/programs/opencode/") || path.contains("/programs/codex/") {
        return false;
    }
    // OpenCode accepts a positional project directory independent of cwd.
    if tool.id == "opencode" && !mode.is_empty() && mode != "run" && !mode.starts_with('-') {
        return false;
    }
    !ambiguous_args(std::iter::once(mode))
}

pub(super) fn resolve(
    system: &System,
    direct: &HashMap<u32, String>,
    tools: &[Tool],
    excluded: &Exclusions,
) -> HashMap<u32, Project> {
    let candidates: Vec<_> = direct.iter().filter_map(|(&id, owner)| {
        let pid = Pid::from_u32(id);
        let process = system.process(pid)?;
        let tool = tools.iter().find(|tool| tool.id == *owner)?;
        if process.start_time() == 0 || process.cmd().is_empty() { return None; }
        let name = process.name().to_str()?.to_ascii_lowercase();
        let script = matches!(name.trim_end_matches(".exe"), "node" | "nodejs" | "bun");
        if !script && !tool.commands.iter().any(|c| c == name.trim_end_matches(".exe")) {
            return None;
        }
        let offset = if script { 2 } else { 1 };
        let args = process.cmd().get(offset..)?;
        if args.iter().any(|arg| arg.to_str().is_none())
            || ambiguous_args(args.iter().filter_map(|arg| arg.to_str())) {
            return None;
        }
        let mode = args.first().and_then(|s| s.to_str()).unwrap_or_default();
        eligible(tool, process.exe()?.to_str()?, mode).then_some(pid)
    }).collect();
    if candidates.is_empty() { return HashMap::new(); }
    let Some(home) = computer::user_home() else { return HashMap::new() };
    let policy = locations::Policy { home: &home, excluded };

    // A failed macOS cwd read can leave the old value on an existing process.
    // Use a fresh, filtered probe so missing evidence never reuses old paths
    // or disturbs the main sampler's CPU and memory baselines.
    let mut probe = System::new();
    probe.refresh_processes_specifics(
        ProcessesToUpdate::Some(&candidates),
        true,
        ProcessRefreshKind::nothing().with_cwd(UpdateKind::Always)
            .with_exe(UpdateKind::Always).without_tasks(),
    );
    let mut by_folder = HashMap::new();
    candidates.into_iter().filter_map(|pid| {
        let before = system.process(pid)?;
        let current = probe.process(pid)?;
        if before.start_time() != current.start_time() || before.exe() != current.exe() {
            return None;
        }
        let cwd = current.cwd()?;
        let owner = by_folder.entry(cwd).or_insert_with(|| project(cwd, &policy));
        Some((pid.as_u32(), owner.clone()?))
    }).collect()
}

pub(super) fn groups(
    owners: &HashMap<u32, String>,
    projects: &HashMap<u32, Project>,
    gpu_reading: impl Fn(&[u32]) -> gpu::Reading,
) -> Vec<Group> {
    let mut buckets = BTreeMap::<_, Vec<u32>>::new();
    for (&pid, tool) in owners {
        let project = projects.get(&pid).cloned();
        buckets.entry((project.clone(), None)).or_default().push(pid);
        buckets.entry((project, Some(tool.clone()))).or_default().push(pid);
    }
    buckets.into_iter().map(|((project, tool), mut pids)| {
        pids.sort_unstable();
        Group { project, tool, gpu: gpu_reading(&pids), pids }
    }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gpu::{EngineSample, Frame};
    use std::fs;

    #[test]
    fn service_and_desktop_processes_do_not_claim_the_launch_directory() {
        assert!(ambiguous_args(["exec","--cd","other"].into_iter()));
        assert!(ambiguous_args(["--profile","work","app-server"].into_iter()));
        assert!(!ambiguous_args(["exec","--","--directory"].into_iter()));
        let tools = crate::inventory::catalog();
        let tool = |id: &str| tools.iter().find(|t| t.id == id).unwrap();
        for cli in ["codex", "claude-code", "gemini", "opencode"] {
            assert!(eligible(tool(cli), "/usr/local/bin/cli", ""));
        }
        for service in ["ollama", "lmstudio", "chatgpt", "cursor", "claude"] {
            assert!(!eligible(tool(service), "/usr/local/bin/daemon", ""));
        }
        assert!(!eligible(tool("codex"), "/Applications/Codex.app/Contents/MacOS/Codex", ""));
        assert!(!eligible(tool("codex"), r"C:\WindowsApps\OpenAI.Codex_1\codex.exe", ""));
        assert!(!eligible(tool("opencode"), "opencode", "../other-project"));
        for mode in ["app-server", "serve", "mcp-server", "--cwd=/another", "-C", "--type=gpu-process"] {
            assert!(!eligible(tool("codex"), "codex", mode));
        }
    }

    #[test]
    fn resolves_nearest_project_and_keeps_equal_folder_names_distinct() {
        let tmp = tempfile::tempdir().unwrap();
        let home = dunce::canonicalize(tmp.path()).unwrap();
        let left = home.join("first/repo");
        let right = home.join("second/repo");
        for root in [&left, &right] {
            fs::create_dir_all(root.join("src")).unwrap();
            fs::write(root.join("Cargo.toml"), "").unwrap();
        }
        fs::create_dir(home.join(".git")).unwrap();
        let excluded = Exclusions::new(&[], false);
        let policy = locations::Policy { home: &home, excluded: &excluded };
        let first = project(&left.join("src"), &policy).unwrap();
        let second = project(&right, &policy).unwrap();
        assert_eq!(first.name, "repo");
        assert_eq!(first.name, second.name);
        assert_ne!(first.id, second.id);
        assert_eq!(first, project(&left, &policy).unwrap());
        assert!(project(&home.join("second"), &policy).is_none());
        assert!(project(Path::new("//host/share"), &policy).is_none());
        let blocked = Exclusions::new(std::slice::from_ref(&left), false);
        let restricted = locations::Policy { home: &home, excluded: &blocked };
        assert!(project(&left.join("src"), &restricted).is_none());
    }

    #[test]
    fn mixed_tools_and_unknown_processes_partition_each_scope_and_use_group_gpu() {
        let app = Project { id: "1".into(), name: "app".into() };
        let owners = HashMap::from([
            (1, "codex".into()), (2, "claude-code".into()),
            (3, "codex".into()), (4, "lmstudio".into()),
        ]);
        let projects = HashMap::from([(1, app.clone()), (2, app.clone())]);
        let frame = Frame::ready(vec![
            EngineSample { pid: 1, engine: "A".into(), percent: 40. },
            EngineSample { pid: 2, engine: "B".into(), percent: 20. },
        ], Default::default());
        let stable = [1, 2].into_iter().collect();
        let rows = groups(&owners, &projects, |pids| frame.reading(pids, &stable));
        for filtered in [false, true] {
            let mut pids: Vec<_> = rows.iter().filter(|row| row.tool.is_some() == filtered)
                .flat_map(|row| row.pids.iter().copied()).collect();
            pids.sort_unstable();
            assert_eq!(pids, [1, 2, 3, 4]);
        }
        let total = rows.iter().find(|r| r.project.as_ref() == Some(&app) && r.tool.is_none()).unwrap();
        assert_eq!(total.pids, [1, 2]);
        assert_eq!(total.gpu.percent, Some(40.));
        let unknown = rows.iter().find(|r| r.project.is_none() && r.tool.is_none()).unwrap();
        assert_eq!(unknown.pids, [3, 4]);
        assert_eq!(unknown.gpu.percent, None);
    }
}
