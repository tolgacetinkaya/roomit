//! Compare installed package directories across selected local projects.
use crate::{disk_usage, exclusions::ExclusionStore};
use roomit_core::Exclusions;
use serde::Serialize;
use std::{collections::{BTreeMap, BTreeSet, HashSet}, fs, io::Read, path::{Path, PathBuf}};

#[derive(Serialize)]
pub(crate) struct Group {
    name: String,
    version: String,
    projects: Vec<PathBuf>,
    bytes: String,
}

#[derive(Default, Serialize)]
pub(crate) struct Review {
    groups: Vec<Group>,
    skipped: usize,
    shared: usize,
    projects: usize,
}

#[derive(serde::Deserialize)]
struct Package { name: String, version: String }

fn manifest(path: &Path, policy: &Exclusions) -> Option<Package> {
    let path = path.join("package.json");
    if policy.contains(&path) { return None; }
    let meta = fs::symlink_metadata(&path).ok()?;
    if !meta.is_file() || disk_usage::protected(&meta) || meta.len() > 512 * 1024 { return None; }
    let file = fs::File::open(path).ok()?;
    let package: Package = serde_json::from_reader(file.take(512 * 1024)).ok()?;
    if package.name.is_empty() || package.name.len() > 214 || package.name.chars().any(char::is_control)
        || semver::Version::parse(&package.version).is_err() { return None; }
    Some(package)
}

fn children(path: &Path, policy: &Exclusions, skipped: &mut usize) -> Vec<PathBuf> {
    if !disk_usage::directory(path, policy, &mut 0) { *skipped += 1; return vec![]; }
    let Ok(entries) = fs::read_dir(path) else { *skipped += 1; return vec![]; };
    let mut paths = vec![];
    for entry in entries {
        let Ok(entry) = entry else { *skipped += 1; continue; };
        let path = entry.path();
        if policy.contains(&path) { *skipped += 1; continue; }
        let Ok(meta) = entry.metadata() else { *skipped += 1; continue; };
        if disk_usage::protected(&meta) { *skipped += 1; continue; }
        if meta.is_dir() { paths.push(path); }
    }
    paths
}

fn measure(root: &Path, policy: &Exclusions, links: &mut HashSet<(u64,u64)>, review: &mut Review) -> u128 {
    let mut total = 0;
    let mut stack = vec![root.to_path_buf()];
    while let Some(folder) = stack.pop() {
        if !disk_usage::directory(&folder, policy, &mut 0) { review.skipped += 1; continue; }
        let Ok(entries) = fs::read_dir(folder) else { review.skipped += 1; continue; };
        for entry in entries {
            let Ok(entry) = entry else { review.skipped += 1; continue; };
            let path = entry.path();
            if path.ends_with("node_modules") { continue; }
            if policy.contains(&path) { review.skipped += 1; continue; }
            let Ok(meta) = entry.metadata() else { review.skipped += 1; continue; };
            if disk_usage::protected(&meta) { review.skipped += 1; continue; }
            if meta.is_dir() { stack.push(path); }
            else if meta.is_file() {
                match disk_usage::measure(&path, &meta, links, false) {
                    Ok(Some((bytes,_))) => total += u128::from(bytes),
                    Ok(None) => review.shared += 1,
                    Err(_) => review.skipped += 1,
                }
            }
        }
    }
    total
}

fn compare(projects: Vec<PathBuf>, policy: &Exclusions) -> Review {
    let mut review = Review::default();
    let mut installed = BTreeMap::<(String,String), BTreeMap<PathBuf, Vec<PathBuf>>>::new();
    let mut visited = BTreeSet::new();
    for project in projects {
        if !disk_usage::directory(&project, policy, &mut 0) {
            review.skipped += 1;
            continue;
        }
        let Ok(project) = dunce::canonicalize(project) else { review.skipped += 1; continue; };
        let modules = project.join("node_modules");
        let manifest_file = project.join("package.json");
        if policy.contains(&project) || policy.contains(&manifest_file)
            || !fs::symlink_metadata(&manifest_file).is_ok_and(|m|m.is_file() && !disk_usage::protected(&m))
            || !disk_usage::directory(&modules, policy, &mut 0) {
            review.skipped += 1;
            continue;
        }
        if !visited.insert(project.clone()) { continue; }
        review.projects += 1;
        let mut roots = vec![modules.clone()];
        let store = modules.join(".pnpm");
        if disk_usage::directory(&store, policy, &mut 0) {
            for package in children(&store, policy, &mut review.skipped) {
                if !package.ends_with("node_modules") { roots.push(package.join("node_modules")); }
            }
        }
        for root in roots {
            for folder in children(&root, policy, &mut review.skipped) {
                let name = folder.file_name().unwrap_or_default().to_string_lossy();
                if name.starts_with('.') { continue; }
                let paths = if name.starts_with('@') {
                    children(&folder, policy, &mut review.skipped)
                } else { vec![folder] };
                for dir in paths {
                    let Some(pkg) = manifest(&dir, policy) else { review.skipped += 1; continue; };
                    installed.entry((pkg.name,pkg.version)).or_default()
                        .entry(project.clone()).or_default().push(dir);
                }
            }
        }
    }
    let mut links = HashSet::new();
    let mut ranked = vec![];
    for ((name,version), projects) in installed {
        if projects.len() < 2 { continue; }
        let bytes: u128 = projects.values().flatten().map(|path|measure(path,policy,&mut links,&mut review)).sum();
        ranked.push((bytes, Group {name,version,projects:projects.into_keys().collect(),bytes:bytes.to_string()}));
    }
    ranked.sort_by_key(|(bytes,_)|std::cmp::Reverse(*bytes));
    review.groups = ranked.into_iter().map(|(_,row)|row).collect();
    review
}

#[tauri::command]
pub(crate) async fn duplicate_packages(projects: Vec<PathBuf>, store: tauri::State<'_, ExclusionStore>) -> Result<Review,String> {
    if projects.len() < 2 { return Err("Choose at least two project folders.".into()); }
    let store = store.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let policy = crate::scan_policy(&store)?;
        Ok(compare(projects,&policy))
    }).await.map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compares_scoped_and_pnpm_installs_by_version_without_counting_shared_files_twice() {
        let temp = tempfile::tempdir().unwrap();
        let base = dunce::canonicalize(temp.path()).unwrap();
        let roots = [base.join("a"),base.join("b"),base.join("c")];
        let mut paths = vec![];
        for (i,root) in roots.iter().enumerate() {
            let prefix = if i==0 {"node_modules/.pnpm/pkg/node_modules"} else {"node_modules"};
            let pkg = root.join(prefix).join("@lib/test");
            fs::create_dir_all(&pkg).unwrap();
            fs::write(root.join("package.json"),"{}").unwrap();
            let version = if i==2 {"2.0.0"} else {"1.0.0"};
            fs::write(pkg.join("package.json"),serde_json::to_vec(&serde_json::json!({
                "name":"@lib/test","version":version
            })).unwrap()).unwrap();
            paths.push(pkg);
        }
        fs::write(paths[0].join("a.js"),"hello").unwrap();
        fs::hard_link(paths[0].join("a.js"), paths[1].join("a.js")).unwrap();
        let mut projects = roots.to_vec();
        projects.push(roots[0].clone());
        let review = compare(projects, &Exclusions::new(&[],false));
        assert_eq!(review.groups.len(),1);
        assert_eq!(review.groups[0].projects.len(),2);
        assert_eq!(review.shared,1);
        let expected = 5 + 2*fs::metadata(paths[0].join("package.json")).unwrap().len();
        assert_eq!(review.groups[0].bytes,expected.to_string());
        assert!(compare(roots.to_vec(),&Exclusions::new(&[roots[0].clone()],false)).groups.is_empty());
    }
}
