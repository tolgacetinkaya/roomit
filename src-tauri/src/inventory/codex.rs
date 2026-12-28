//! Limits can launch only native binaries at known installation locations.
//! Inventory PATH evidence (including wrappers) never authorizes execution.
use std::{fs, io::Read, path::{Path, PathBuf}};

fn native(path: &Path, root: &Path, windows: bool) -> Option<PathBuf> {
    // Check the installation boundary after symlink resolution. Homebrew
    // can legitimately redirect bin/codex into its own Caskroom.
    if !super::local(path) || !path.is_file() { return None; }
    let target = dunce::canonicalize(path).ok()?;
    // Compare long local Windows paths without confusing verbatim drives with network shares.
    #[cfg(windows)]
    let comparable = match target.components().next()? {
        std::path::Component::Prefix(p) if matches!(p.kind(),std::path::Prefix::VerbatimDisk(_)) => Path::new(target.to_str()?.get(4..)?),
        _ => target.as_path(),
    };
    #[cfg(not(windows))]
    let comparable = target.as_path();
    if !super::local(comparable) || !comparable.starts_with(root) { return None; }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if fs::metadata(&target).ok()?.permissions().mode() & 0o111 == 0 { return None; }
    }
    // Skip JS launchers and shell shims, including ones without an extension.
    let mut magic = [0u8; 4];
    fs::File::open(&target).ok()?.read_exact(&mut magic).ok()?;
    let compatible = if windows {
        magic.starts_with(b"MZ") && target.extension()?.eq_ignore_ascii_case("exe")
    } else {
        matches!(u32::from_be_bytes(magic), 0xcffaedfe | 0xfeedfacf | 0xcafebabe | 0xcafebabf)
    };
    compatible.then_some(target)
}

fn package(modules: &Path, windows: bool) -> Option<PathBuf> {
    let openai = modules.join("@openai");
    let package = openai.join("codex");
    if !package.is_dir() { return None; }
    let (arch, cpu) = if cfg!(target_arch="aarch64") { ("arm64","aarch64") } else { ("x64","x86_64") };
    let (platform, triple, exe) = if windows {
        ("win32", "pc-windows-msvc", "codex.exe")
    } else {
        ("darwin", "apple-darwin", "codex")
    };
    let dep = format!("codex-{platform}-{arch}");
    let nested = package.join("node_modules/@openai").join(&dep);
    for base in [nested, openai.join(dep), package] {
        let vendor = base.join(format!("vendor/{cpu}-{triple}"));
        for bin in ["bin","codex"] {
            if let Some(file) = native(&vendor.join(bin).join(exe), &openai, windows) {
                return Some(file);
            }
        }
    }
    None
}

fn versions(dir: &Path, windows: bool, volta: bool) -> Option<PathBuf> {
    let mut entries: Vec<_> = fs::read_dir(dir).ok()?.flatten().filter_map(|entry| {
        if !entry.file_type().ok()?.is_dir() { return None; }
        let name = entry.file_name();
        let version = semver::Version::parse(name.to_str()?.trim_start_matches('v')).ok()?;
        Some((version,entry.path()))
    }).collect();
    entries.sort_unstable_by(|a,b| b.0.cmp(&a.0));
    entries.into_iter().find_map(|(_,root)| {
        let modules = if windows || volta { "node_modules" } else { "lib/node_modules" };
        package(&root.join(modules), windows)
    })
}

fn user_install(home: &Path, windows: bool) -> Option<PathBuf> {
    let exe = if windows { "codex.exe" } else { "codex" };
    for dir in [".local/bin", ".cargo/bin", ".bun/bin"] {
        let bin = home.join(dir);
        if let Some(path) = native(&bin.join(exe), &bin, windows) { return Some(path); }
    }
    for dir in [".bun/install/global/node_modules", ".npm-global/lib/node_modules", ".local/lib/node_modules"] {
        if let Some(path) = package(&home.join(dir), windows) { return Some(path); }
    }
    versions(&home.join(".nvm/versions/node"),windows,false)
        .or_else(||versions(&home.join(".volta/tools/image/packages/@openai/codex"),windows,true))
}

#[cfg(any(target_os="macos",test))]
fn mac_bundle(applications: &Path) -> Option<PathBuf> {
    for name in ["Codex.app", "OpenAI Codex.app", "ChatGPT.app"] {
        let bundle = applications.join(name);
        if name=="ChatGPT.app" && !super::is_unified_chatgpt(&bundle) { continue; }
        let resources = bundle.join("Contents/Resources");
        for file in ["codex","codex-cli"] {
            if let Some(path) = native(&resources.join(file), &resources, false) { return Some(path); }
        }
    }
    None
}

pub(crate) fn executable(home: &Path) -> Option<PathBuf> {
    if !super::local(home) { return None; }
    #[cfg(windows)]
    if let Some(path) = dirs::config_dir().and_then(|base|
        package(&base.join("npm/node_modules"),true)
            .or_else(||versions(&base.join("nvm"),true,false))) { return Some(path); }
    if let Some(path) = user_install(home, cfg!(windows)) { return Some(path); }
    #[cfg(windows)]
    {
        if let Some(base) = dirs::data_local_dir() {
            if let Some(path) = versions(&base.join("Volta/tools/image/packages/@openai/codex"),true,true) {
                return Some(path);
            }
            if let Some(path) = versions(&base.join("nvm"),true,false) { return Some(path); }
        }
        // A store package can supply the standalone CLI even without npm.
        if let Some(programs) = std::env::var_os("ProgramFiles").map(PathBuf::from) {
            let apps=programs.join("WindowsApps");
            for id in super::store_packages(home, &mut Vec::new()) {
                if id.starts_with("OpenAI.Codex_") && id.bytes().all(|b|b.is_ascii_alphanumeric() || b"._-".contains(&b)) {
                    if let Some(path) = native(&apps.join(id).join("app/resources/codex.exe"), &apps, true) {
                        return Some(path);
                    }
                }
            }
        }
    }
    #[cfg(target_os="macos")]
    {
        for prefix in [Path::new("/opt/homebrew"),Path::new("/usr/local")] {
            if let Some(path) = native(&prefix.join("bin/codex"),prefix,false)
                .or_else(||package(&prefix.join("lib/node_modules"),false)) { return Some(path); }
        }
        return mac_bundle(Path::new("/Applications")).or_else(||mac_bundle(&home.join("Applications")));
    }
    #[cfg(not(target_os="macos"))]
    None
}

#[cfg(test)]
mod tests;
