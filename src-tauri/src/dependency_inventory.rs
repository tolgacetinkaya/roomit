use serde::Deserialize;
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet},
    env, fs, io::{self, Read}, path::{Path, PathBuf},
};

pub struct Package {
    pub name: String,
    pub version: String,
    pub direct: bool,
}

pub struct Inventory {
    pub partial: bool,
    pub project_name: Option<String>,
    pub manager: String,
    pub packages: Vec<Package>,
    pub notes: Vec<String>,
}

const LOCK_LIMIT: u64 = 16 * 1024 * 1024;
pub(super) const LOCKFILES: [(&str, &str); 6] = [
    ("npm", "npm-shrinkwrap.json"), ("npm", "package-lock.json"), ("pnpm", "pnpm-lock.yaml"),
    ("yarn", "yarn.lock"), ("bun", "bun.lock"), ("bun", "bun.lockb"),
];
const GROUPS: [&str; 3] = ["dependencies", "devDependencies", "optionalDependencies"];

fn entries(value: &Value) -> impl Iterator<Item = (&String, &Value)> {
    value.as_object().into_iter().flatten()
}

fn regular_text(path: &Path, limit: u64) -> Result<String, String> {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let explain = |error: io::Error| match error.kind() {
        io::ErrorKind::NotFound => format!("{name} was not found at {}. Select the project folder again.", path.display()),
        io::ErrorKind::PermissionDenied => format!("Read access denied for {}. Check the file's permissions.", path.display()),
        _ => format!("Could not read {}: {error}", path.display()),
    };
    let meta = fs::symlink_metadata(path).map_err(explain)?;
    #[cfg(windows)]
    let linked = std::os::windows::fs::MetadataExt::file_attributes(&meta) & 0x400 != 0;
    #[cfg(not(windows))]
    let linked = meta.is_symlink();
    if linked || !meta.is_file() || meta.len() > limit {
        return Err(format!("{name} must be a regular file under {} MiB.", limit / 1024 / 1024));
    }
    let mut text = String::new();
    fs::File::open(path).and_then(|file| file.take(limit + 1).read_to_string(&mut text))
        .map_err(explain)?;
    if text.len() as u64 > limit { return Err(format!("{name} exceeds the size limit.")); }
    Ok(text)
}

fn public_url(value: &str) -> bool {
    ["https://registry.npmjs.org/", "https://registry.yarnpkg.com/"]
        .iter().any(|prefix| value.starts_with(prefix))
}

fn public_tarball(url: &str, name: &str) -> bool {
    public_url(url) && url.split_once("://").and_then(|(_, url)| url.split_once('/'))
        .and_then(|(_, path)| path.split_once("/-/")).is_some_and(|(package, _)| package == name)
}

// These formats often omit a registry hostname. An overridden registry makes that
// evidence ambiguous, and even asking a public service about a private name leaks it.
fn ambiguous_config(path: &Path) -> bool {
    match fs::symlink_metadata(path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return false,
        Err(_) => return true,
        Ok(_) => {}
    }
    let Ok(text) = regular_text(path, 1024 * 1024) else { return true; };
    text.lines().any(|line| {
        let line = line.trim().trim_start_matches("--").to_ascii_lowercase();
        if line.starts_with(['#', ';']) { return false; }
        line.contains("registry") || line.starts_with("[install.scopes") || line.starts_with("npmregistries")
    })
}

fn implicit_registry_allowed(root: &Path) -> bool {
    let mut dirs: Vec<PathBuf> = root.ancestors().map(Path::to_owned).collect();
    dirs.extend(env::var_os("HOME").map(PathBuf::from));
    dirs.extend(env::var_os("USERPROFILE").map(PathBuf::from));
    dirs.extend(env::var_os("XDG_CONFIG_HOME").map(PathBuf::from));
    let mut configs: BTreeSet<PathBuf> = dirs.iter().flat_map(|dir|
        [".npmrc", ".yarnrc", ".yarnrc.yml", "bunfig.toml", ".bunfig.toml", "pnpm-workspace.yaml"]
            .map(|file| dir.join(file))).collect();
    for (name, value) in env::vars_os() {
        let key = name.to_string_lossy().to_ascii_lowercase();
        match key.as_str() {
            "npm_config_userconfig" | "npm_config_globalconfig" | "yarn_rc_filename" => {
                let path = PathBuf::from(value);
                if !path.is_absolute() { return false; }
                configs.insert(path);
            }
            "npm_config_prefix" => { configs.insert(PathBuf::from(value).join("etc/npmrc")); }
            _ if key.contains("registry") && (key.starts_with("npm_") || key.starts_with("yarn_") ||
                key.starts_with("pnpm_") || key.starts_with("bun_")) => return false,
            _ => {}
        }
    }
    #[cfg(unix)]
    configs.extend(["/etc/npmrc", "/usr/local/etc/npmrc", "/opt/homebrew/etc/npmrc"].map(PathBuf::from));
    !configs.iter().any(|path| ambiguous_config(path))
}

#[derive(Default)]
struct Candidates {
    packages: BTreeMap<(String, String), bool>,
    skipped: usize,
}

impl Candidates {
    fn add(&mut self, name: &str, version: &str, direct: bool, eligible: bool) {
        // Scoped names can be private even on the default npm registry.
        let valid_name = !name.is_empty() && name.len() <= 214
            && name.as_bytes()[0].is_ascii_alphanumeric()
            && name.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"-._~".contains(&b));
        if !eligible || !valid_name || version.len() > 128 || semver::Version::parse(version).is_err() {
            self.skipped += 1;
            return;
        }
        *self.packages.entry((name.to_owned(), version.to_owned())).or_default() |= direct;
    }
}

type Direct<'a> = BTreeMap<&'a str, &'a str>;

fn manifest_direct(manifest: &Value) -> Direct<'_> {
    GROUPS.iter().flat_map(|group| entries(&manifest[group]))
        .filter_map(|(name, version)| Some((name.as_str(), version.as_str()?))).collect()
}

fn npm_old(rows: &Value, direct: &Direct, at_root: bool, out: &mut Candidates) {
    for (name, record) in entries(rows) {
        let resolved = record["resolved"].as_str().unwrap_or("");
        out.add(name, record["version"].as_str().unwrap_or(""), at_root && direct.contains_key(name.as_str()),
            public_tarball(resolved, name) && !record["bundled"].as_bool().unwrap_or(false));
        npm_old(&record["dependencies"], direct, false, out);
    }
}

fn npm(text: &str, direct: &Direct, implicit: bool, out: &mut Candidates) -> Result<(), String> {
    let lock: Value = serde_json::from_str(text).map_err(|_| "Cannot parse the npm lockfile.")?;
    match lock["lockfileVersion"].as_u64() {
        Some(1) => npm_old(&lock["dependencies"], direct, true, out),
        Some(2 | 3) if lock["packages"].is_object() => {
            for (path, record) in entries(&lock["packages"]) {
                if path.is_empty() { continue; }
                let Some((parent, key)) = path.rsplit_once("node_modules/") else { out.skipped += 1; continue; };
                let name = record["name"].as_str().unwrap_or(key);
                let public = record["resolved"].as_str().map(|url| public_tarball(url, name))
                    .unwrap_or(implicit && record["integrity"].is_string());
                out.add(name, record["version"].as_str().unwrap_or(""), parent.is_empty() && direct.contains_key(key),
                    public && record["link"] != true && record["inBundle"] != true);
            }
        }
        _ => return Err("Unsupported npm lockfile format.".into()),
    }
    Ok(())
}

fn pnpm_id(key: &str) -> Option<(&str, &str)> {
    let key = key.strip_prefix('/').unwrap_or(key).split('(').next()?;
    let (name, version) = key.rsplit_once('@').filter(|(name, _)| !name.is_empty())
        .or_else(|| key.rsplit_once('/'))?;
    Some((name, version.split('_').next()?))
}

fn pnpm(text: &str, implicit: bool, out: &mut Candidates) -> Result<(), String> {
    let mut count = 0;
    for document in serde_yaml_ng::Deserializer::from_str(text) {
        let lock = Value::deserialize(document).map_err(|_| "Cannot parse pnpm-lock.yaml.")?;
        let schema = &lock["lockfileVersion"];
        let schema = schema.as_str().map(String::from).unwrap_or_else(|| schema.to_string());
        if !matches!(schema.split('.').next(), Some("5" | "6" | "9")) {
            return Err("Unsupported pnpm lockfile format.".into());
        }
        count += 1;
        let importer = lock["importers"].get(".").unwrap_or(&lock);
        let mut direct = BTreeSet::new();
        for (name, entry) in GROUPS.iter().flat_map(|group| entries(&importer[group])) {
            let version = entry.as_str().or_else(|| entry["version"].as_str()).unwrap_or("");
            let identity = pnpm_id(version).or_else(|| Some((name.as_str(), version.split(['(', '_']).next()?)));
            if let Some(pair) = identity { direct.insert(pair); }
        }
        for (key, row) in entries(&lock["packages"]) {
            let Some((name, version)) = pnpm_id(key) else { out.skipped += 1; continue; };
            let resolved = &row["resolution"];
            let public = resolved["tarball"].as_str().map(|url| public_tarball(url, name))
                .unwrap_or(implicit && lock["registries"].is_null() && resolved["integrity"].is_string());
            out.add(name, version, direct.contains(&(name, version)), public && resolved["type"].is_null() && resolved["repo"].is_null() && resolved["directory"].is_null());
        }
    }
    if count == 0 { return Err("Empty pnpm lockfile.".into()); }
    Ok(())
}

fn yarn_direct(header: &str, name: &str, direct: &Direct) -> bool {
    let Some(spec) = direct.get(name) else { return false; };
    header.split(", ").any(|entry| {
        let selector = entry.trim_matches('"').strip_prefix(name).and_then(|s| s.strip_prefix('@'));
        selector.is_some_and(|req| req.strip_prefix("npm:").unwrap_or(req) == *spec)
    })
}

fn yarn(text: &str, direct: &Direct, implicit: bool, out: &mut Candidates) -> Result<(), String> {
    if text.lines().any(|line| line == "__metadata:") {
        let lock: Value = serde_yaml_ng::from_str(text).map_err(|_| "Cannot parse yarn.lock.")?;
        for (header, row) in entries(&lock) {
            if header == "__metadata" { continue; }
            let Some((name, version)) = row["resolution"].as_str().and_then(|s| s.rsplit_once("@npm:"))
                else { out.skipped += 1; continue; };
            out.add(name, version, yarn_direct(header, name, direct), implicit);
        }
        return Ok(());
    }
    if !text.lines().any(|line| line.trim() == "# yarn lockfile v1") {
        return Err("Unsupported Yarn lockfile format.".into());
    }
    let mut header = "";
    let mut version = "";
    let mut resolved = "";
    for line in text.lines().chain(std::iter::once("end:")) {
        if !line.starts_with(' ') && line.ends_with(':') {
            if !header.is_empty() {
                let first = header.split(", ").next().unwrap_or("").trim_matches('"');
                // The public tarball identifies the actual package behind npm aliases.
                let package = resolved.split_once("://").and_then(|(_, url)| url.split_once('/'))
                    .and_then(|(_, path)| path.split_once("/-/")).map(|(name, _)| name).unwrap_or("");
                let selector = first.trim_start_matches('@').split('@').next().unwrap_or("");
                out.add(package, version, yarn_direct(header, selector, direct), public_url(resolved));
            }
            header = line.trim_end_matches(':');
            version = "";
            resolved = "";
        } else if let Some(val) = line.strip_prefix("  version ") { version = val.trim_matches('"'); }
        else if let Some(val) = line.strip_prefix("  resolved ") { resolved = val.trim_matches('"'); }
    }
    Ok(())
}

fn bun(text: &str, direct: &Direct, implicit: bool, out: &mut Candidates) -> Result<(), String> {
    let lock: Value = json5::from_str(text).map_err(|_| "Cannot parse bun.lock.")?;
    if !matches!(lock["lockfileVersion"].as_u64(), Some(0 | 1)) || !lock["packages"].is_object() {
        return Err("Unsupported Bun lockfile format.".into());
    }
    for (key, row) in entries(&lock["packages"]) {
        let Some((name, version)) = row[0].as_str().and_then(|s| s.rsplit_once('@'))
            else { out.skipped += 1; continue; };
        let origin = row[1].as_str();
        let public = match origin {
            Some("") => implicit && row[3].is_string(),
            Some(url) => public_url(url),
            None => false,
        };
        out.add(name, version, direct.contains_key(key.as_str()), public);
    }
    Ok(())
}

fn read_inventory(root: &Path, implicit: bool) -> Result<Inventory, String> {
    let manifest: Value = serde_json::from_str(&regular_text(&root.join("package.json"), 2 * 1024 * 1024)?)
        .map_err(|_| "Cannot parse package.json.")?;
    let direct = manifest_direct(&manifest);
    let preferred = manifest["packageManager"].as_str().and_then(|s| s.split_once('@')).map(|(name, _)| name);
    let mut locks = BTreeMap::new();
    for (manager, file) in LOCKFILES {
        let path = root.join(file);
        match fs::symlink_metadata(&path) {
            Ok(_) => { locks.entry(manager).or_insert(file); },
            Err(e) if e.kind() == io::ErrorKind::NotFound => {},
            Err(_) => return Err(format!("Cannot inspect {file}.")),
        }
    }
    let (manager, file) = if let Some(manager) = preferred {
        locks.get_key_value(manager).ok_or("No matching lockfile for the declared package manager.")?
    } else if locks.len() == 1 { locks.first_key_value().unwrap() }
    else if locks.is_empty() { return Err("No supported lockfile in this folder. If the project shares a workspace lockfile, choose the workspace root.".into()); }
    else { return Err("Multiple package managers have lockfiles here, and package.json does not select one.".into()); };
    if *file == "bun.lockb" {
        return Err("This project uses binary bun.lockb. Dependency checks require a text bun.lock.".into());
    }
    let text = regular_text(&root.join(file), LOCK_LIMIT)?;
    let mut result = Candidates::default();
    match *manager {
        "npm" => npm(&text, &direct, implicit, &mut result)?,
        "pnpm" => pnpm(&text, implicit, &mut result)?,
        "yarn" => yarn(&text, &direct, implicit, &mut result)?,
        "bun" => bun(&text, &direct, implicit, &mut result)?,
        _ => unreachable!(),
    }
    let mut notes = Vec::new();
    if result.skipped > 0 {
        notes.push(format!("{} lockfile entries were excluded (scoped, private, local, or unverifiable source/version).", result.skipped));
    }
    if !implicit { notes.push("Registry configuration is overridden or unreadable. Entries with implicit registry origins are excluded.".into()); }
    if manifest.get("workspaces").is_some() || root.join("pnpm-workspace.yaml").is_file() {
        notes.push("This lockfile may include workspace packages. Direct dependencies refer to the selected root.".into());
    }
    let packages = result.packages.into_iter().map(|((name, version), direct)| Package { name, version, direct }).collect();
    let project_name = manifest["name"].as_str().map(str::trim)
        .filter(|name| !name.is_empty() && name.len() <= 214 && !name.chars().any(char::is_control))
        .map(str::to_owned);
    Ok(Inventory { project_name, manager: (*manager).into(), packages, notes, partial: result.skipped > 0 })
}

pub fn inventory(root: &Path) -> Result<Inventory, String> {
    read_inventory(root, implicit_registry_allowed(root))
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn missing_manifest_identifies_the_selected_folder() {
        let repo = tempdir().unwrap();
        let web = repo.path().join("frontend");
        fs::create_dir(&web).unwrap();
        fs::write(web.join("package.json"), "{}").unwrap();
        let error = read_inventory(repo.path(), false).err().unwrap();
        assert!(error.contains("package.json was not found"), "{error}");
        assert!(error.contains(&repo.path().display().to_string()), "{error}");
    }

    fn review(file: &str, lock: &str, implicit: bool) -> Result<Inventory, String> {
        let dir = tempdir().unwrap();
        fs::write(dir.path().join("package.json"), r#"{"dependencies":{"foo":"^1.0.0"}}"#).unwrap();
        fs::write(dir.path().join(file), lock).unwrap();
        read_inventory(dir.path(), implicit)
    }

    fn ids(result: &Inventory) -> Vec<(&str, &str, bool)> {
        result.packages.iter().map(|p| (p.name.as_str(), p.version.as_str(), p.direct)).collect()
    }

    #[test]
    fn configuration_notes_only_mark_partial_when_entries_were_skipped() {
        for (rows, partial) in [(r#"{"":{}}"#, false), (r#"{"node_modules/@scope/private":{"version":"1.0.0"}}"#, true)] {
            let lock = format!(r#"{{"lockfileVersion":3,"packages":{rows}}}"#);
            let inventory = review("package-lock.json", &lock, false).unwrap();
            let report = tauri::async_runtime::block_on(crate::dependency_advisories::check(inventory)).unwrap();
            assert!(!report.notes.is_empty());
            assert_eq!(report.partial, partial);
        }
    }

    #[test]
    fn npm_distinguishes_transitive_versions_and_filters_private_and_local_entries() {
        let lock = r#"{"lockfileVersion":3,"packages":{"":{},
          "node_modules/foo":{"version":"1.1.0","resolved":"https://registry.npmjs.org/foo/-/foo-1.1.0.tgz"},
          "node_modules/bar/node_modules/foo":{"version":"0.9.0","resolved":"https://registry.npmjs.org/foo/-/foo-0.9.0.tgz"},
          "node_modules/team-secret":{"version":"2.0.0","resolved":"https://registry.npmjs.org.example/test"},
          "node_modules/@team/internal":{"version":"1.0.0","resolved":"https://registry.npmjs.org/@team/internal"},
          "node_modules/local":{"link":true,"resolved":"../local"}
        }}"#;
        let r = review("package-lock.json", lock, false).unwrap();
        assert_eq!(ids(&r), [("foo", "0.9.0", false), ("foo", "1.1.0", true)]);
        assert!(r.notes.iter().any(|n| n.starts_with("3 ")));
    }

    #[test]
    fn pnpm_deduplicates_peer_snapshots_and_excludes_non_registry_sources() {
        let lock = "lockfileVersion: '9.0'\nimporters:\n  .:\n    dependencies:\n      foo: {specifier: ^1.0.0, version: 1.1.0(bar@2.0.0)}\npackages:\n  foo@1.1.0: {resolution: {integrity: sha512-public}}\n  bar@2.0.0: {resolution: {integrity: sha512-public}}\n  internal@3.0.0: {resolution: {tarball: 'https://private.example/pkg.tgz', integrity: sha512-private}}\nsnapshots:\n  foo@1.1.0(bar@2.0.0): {}\n";
        let r = review("pnpm-lock.yaml", lock, true).unwrap();
        assert_eq!(ids(&r), [("bar", "2.0.0", false), ("foo", "1.1.0", true)]);
        assert!(review("pnpm-lock.yaml", lock, false).unwrap().packages.is_empty());
    }

    #[test]
    fn yarn_classic_and_modern_require_registry_resolution() {
        let classic = "# yarn lockfile v1\n\nfoo@^1.0.0:\n  version \"1.1.0\"\n  resolved \"https://registry.yarnpkg.com/foo/-/foo-1.1.0.tgz#hash\"\n\nbar@^2:\n  version \"2.0.0\"\n  resolved \"git+https://example.org/bar.git\"";
        assert_eq!(ids(&review("yarn.lock", classic, true).unwrap()), [("foo", "1.1.0", true)]);
        let berry = "__metadata:\n  version: 8\n\"foo@npm:^1.0.0\":\n  version: 1.1.0\n  resolution: \"foo@npm:1.1.0\"\n\"project@workspace:.\":\n  resolution: \"project@workspace:.\"";
        assert_eq!(ids(&review("yarn.lock", berry, true).unwrap()), [("foo", "1.1.0", true)]);
        assert!(review("yarn.lock", berry, false).unwrap().packages.is_empty());
    }

    #[test]
    fn bun_reads_native_text_format_and_rejects_legacy_binary() {
        let lock = r#"{
          // Bun emits trailing commas.
          "lockfileVersion": 1,
          "packages": {
            "foo": ["foo@1.1.0", "", {}, "sha512-public"],
            "foo/bar": ["bar@2.0.0", "", {}, "sha512-public"],
            "internal": ["internal@1.0.0", "https://company.example/", {}, "sha512-private"],
          },
        }"#;
        assert_eq!(ids(&review("bun.lock", lock, true).unwrap()), [("bar", "2.0.0", false), ("foo", "1.1.0", true)]);
        assert!(review("bun.lockb", "binary", true).err().unwrap().contains("binary"));
    }

    #[test]
    fn requires_a_manager_when_competing_lockfiles_exist() {
        let dir = tempdir().unwrap();
        fs::write(dir.path().join("package.json"), "{}").unwrap();
        fs::write(dir.path().join("yarn.lock"), "# yarn lockfile v1").unwrap();
        fs::write(dir.path().join("bun.lock"), "{}").unwrap();
        assert!(read_inventory(dir.path(), false).err().unwrap().contains("Multiple"));
        fs::write(dir.path().join("package.json"), r#"{"packageManager":"yarn@1.22.22"}"#).unwrap();
        assert_eq!(read_inventory(dir.path(), false).unwrap().manager, "yarn");
    }

    #[test]
    fn project_registry_override_disables_implicit_origins() {
        let dir = tempdir().unwrap();
        fs::write(dir.path().join(".npmrc"), "registry=https://private.example").unwrap();
        assert!(!implicit_registry_allowed(dir.path()));
    }
}
