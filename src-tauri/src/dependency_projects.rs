use crate::dependency_inventory::LOCKFILES;
use roomit_core::Exclusions;
use serde::Serialize;
use std::{collections::VecDeque, fs, io, path::{Path, PathBuf}};

#[derive(Default, Serialize)]
pub(crate) struct Projects {
    pub paths: Vec<PathBuf>,
    unlocked: Vec<PathBuf>,
    notes: Vec<String>,
}

/// A lockfile is needed for online checks only.
pub(crate) fn find(root: &Path, exclusions: &Exclusions) -> Result<Projects, String> {
    const MAX_DEPTH: usize = 5;
    const MAX_DIRECTORIES: usize = 512;
    const MAX_ENTRIES: usize = 20_000;
    let mut result = Projects::default();
    let mut queue = VecDeque::from([(root.to_owned(), 0)]);
    let mut directories = 1;
    let mut entries = 0;
    let mut limited = false;
    let mut read_error = None;
    while let Some((folder, depth)) = queue.pop_front() {
        let inspect = |name: &str| {
            let path = folder.join(name);
            if exclusions.contains(&path) { return Ok(false); }
            match fs::symlink_metadata(&path) {
                Ok(meta) => Ok(meta.is_file() && !crate::disk_usage::protected(&meta)),
                Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
                Err(error) => Err(format!("Could not inspect {}: {error}", path.display())),
            }
        };
        let locked_project = (|| {
            if !inspect("package.json")? { return Ok(false); }
            for (_, file) in LOCKFILES {
                if inspect(file)? { return Ok(true); }
            }
            result.unlocked.push(folder.clone());
            result.paths.push(folder.clone());
            Ok(false)
        })();
        match locked_project {
            Ok(true) => { result.paths.push(folder); continue; }
            Err(error) if folder == root => return Err(error),
            Err(error) => { read_error.get_or_insert(error); continue; }
            Ok(false) => {}
        }
        let children = match fs::read_dir(&folder) {
            Ok(children) => children,
            Err(e) => {
                let error = format!("Could not list {}: {e}", folder.display());
                if folder == root { return Err(error); }
                read_error.get_or_insert(error);
                continue;
            }
        };
        for child in children {
            if entries >= MAX_ENTRIES { limited = true; break; }
            entries += 1;
            let child = match child {
                Ok(child) => child,
                Err(error) => { read_error.get_or_insert(error.to_string()); continue; }
            };
            let name = child.file_name();
            let name = name.to_string_lossy();
            if name.starts_with('.') || matches!(name.as_ref(), "node_modules" | "vendor" | "dist" | "build" | "target" | "coverage" | "Pods" | "venv") { continue; }
            let path = child.path();
            if exclusions.contains(&path) { continue; }
            let is_dir = child.file_type().and_then(|ty| {
                if !ty.is_dir() { return Ok(false); }
                #[cfg(windows)]
                {
                    use std::os::windows::fs::MetadataExt;
                    return child.metadata().map(|meta| meta.file_attributes() & 0x400 == 0);
                }
                #[cfg(not(windows))]
                Ok(true)
            });
            match is_dir {
                Ok(true) if depth < MAX_DEPTH && directories < MAX_DIRECTORIES => {
                    directories += 1;
                    queue.push_back((path, depth + 1));
                }
                Ok(true) => limited = true,
                Err(error) => { read_error.get_or_insert(format!("Could not inspect {}: {error}", path.display())); }
                Ok(false) => {}
            }
        }
    }
    result.paths.sort();
    if result.paths.is_empty() {
        result.notes.push("No JavaScript project found. Choose a folder containing package.json.".into());
    }
    if limited { result.notes.push("The local folder search reached its limit. Select a more specific folder to search further.".into()); }
    if let Some(error) = read_error { result.notes.push(error); }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn add_project(root: &Path) {
        fs::create_dir_all(root).unwrap();
        fs::write(root.join("package.json"), "{}").unwrap();
        fs::write(root.join("package-lock.json"), r#"{"lockfileVersion":3,"packages":{}}"#).unwrap();
    }

    #[test]
    fn manifest_alone_allows_offline_review_and_does_not_hide_locked_children() {
        let repo = tempfile::tempdir().unwrap();
        let web = repo.path().join("web");
        add_project(&web);
        fs::write(repo.path().join("package.json"), "{}").unwrap();
        let projects = find(repo.path(), &Exclusions::new(&[], false)).unwrap();
        assert_eq!(projects.paths, vec![repo.path().to_owned(), web]);
        assert_eq!(projects.unlocked, vec![repo.path().to_owned()]);
    }

    #[test]
    fn selected_repo_resolves_to_web_and_can_be_reviewed() {
        let repo = tempfile::tempdir().unwrap();
        let web = repo.path().join("web");
        add_project(&web);
        let policy = Exclusions::new(&[], false);
        for input in [repo.path(), web.as_path()] {
            let projects = find(input, &policy).unwrap();
            assert_eq!(projects.paths, vec![web.clone()]);
            assert_eq!(crate::dependency_inventory::inventory(&projects.paths[0]).unwrap().manager, "npm");
        }
    }

    #[test]
    fn discovery_keeps_sibling_choices_separate_and_respects_exclusions() {
        let repo = tempfile::tempdir().unwrap();
        for name in ["web", "apps/api", "node_modules/internal", "excluded"] {
            add_project(&repo.path().join(name));
        }
        let policy = Exclusions::new(&[repo.path().join("excluded")], false);
        assert_eq!(find(repo.path(), &policy).unwrap().paths,
            vec![repo.path().join("apps/api"), repo.path().join("web")]);
        add_project(repo.path());
        assert_eq!(find(repo.path(), &policy).unwrap().paths, vec![repo.path().to_owned()]);
    }

    #[test]
    #[ignore = "set ROOMIT_PROJECT_PICK and ROOMIT_EXPECTED_PROJECT to check a local folder"]
    fn resolve_local_project_without_network() {
        let root = PathBuf::from(std::env::var_os("ROOMIT_PROJECT_PICK").unwrap());
        let expected = PathBuf::from(std::env::var_os("ROOMIT_EXPECTED_PROJECT").unwrap());
        let projects = find(&root, &Exclusions::new(&[], false)).unwrap();
        assert!(projects.paths.contains(&expected), "{:?}", projects.paths);
        fs::File::open(expected.join("package.json")).unwrap();
    }
}
