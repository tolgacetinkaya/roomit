// Product identity only; generic Java/Python/Node processes are not assumed to
// be development tools. Paths remain in the native process sampler.
pub(crate) fn installer(name: &str, path: &str) -> bool {
    let name = name.to_ascii_lowercase();
    let name = name.trim_end_matches(".exe");
    let path = path.replace('\\', "/").to_ascii_lowercase();
    name.contains("setup") || name.contains("installer") || name.contains("updater")
        || matches!(name, "update" | "uninstall" | "squirrel" | "unins000")
        || path.split('/').any(|s| matches!(s, "setup" | "installer" | "updater" | "squirreltemp")
            || s.starts_with("vscode-inno-updater-") || s.starts_with("vscodeusersetup-")
            || s.starts_with("vscodesetup-") || s.starts_with("is-") && s.ends_with(".tmp"))
}

fn product_folder(key: &str, folders: &[&str]) -> bool {
    let key = key.strip_prefix("jetbrains ").unwrap_or(key);
    folders.iter().any(|folder| {
        key == *folder || key.strip_prefix(folder).is_some_and(|suffix|
            suffix.starts_with(' ') && suffix.trim_start().starts_with(|c:char| c.is_ascii_digit()))
    })
}

pub(crate) fn identity(name: &str, path: &str) -> Option<(String, String)> {
    if installer(name,path) { return None; }
    let binary = name.to_lowercase();
    let binary = binary.trim_end_matches(".exe");
    let path = path.replace('\\', "/");
    let path = if cfg!(windows) { path.to_lowercase() } else { path };
    let products: &[(&str, &[&str], &[&str])] = &[
        ("Visual Studio Code", &["code", "code - insiders", "code-insiders"], &["microsoft vs code", "microsoft vs code insiders", "visual studio code.app", "visual studio code - insiders.app"]),
        ("Android Studio", &["studio64", "studio"], &["android studio", "android studio.app"]),
        ("IntelliJ IDEA", &["idea64", "idea"], &["intellij idea", "intellij idea community edition", "intellij idea.app", "intellij idea ce.app"]),
        ("PyCharm", &["pycharm64", "pycharm"], &["pycharm", "pycharm community edition", "pycharm.app", "pycharm ce.app"]),
        ("WebStorm", &["webstorm64", "webstorm"], &["webstorm", "webstorm.app"]),
        ("Rider", &["rider64", "rider"], &["rider", "rider.app", "rider eap", "rider eap.app"]),
        ("CLion", &["clion64", "clion"], &["clion", "clion.app"]),
        ("RustRover", &["rustrover64", "rustrover"], &["rustrover", "rustrover.app"]),
        ("GoLand", &["goland64", "goland"], &["goland", "goland.app"]),
        ("PhpStorm", &["phpstorm64", "phpstorm"], &["phpstorm", "phpstorm.app"]),
        ("DataGrip", &["datagrip64", "datagrip"], &["datagrip", "datagrip.app"]),
        ("Visual Studio", &["devenv"], &["microsoft visual studio"]),
        ("Xcode", &["xcode"], &["xcode.app", "xcode-beta.app"]),
        ("Zed", &["zed"], &["zed", "zed.app"]),
        ("Sublime Text", &["sublime_text"], &["sublime text", "sublime text.app"]),
        ("Notepad++", &["notepad++"], &["notepad++"]),
        ("Docker Desktop", &["docker desktop", "com.docker.backend", "com.docker.build", "com.docker.proxy", "vpnkit"], &["docker.app"]),
    ];
    let lower = path.to_ascii_lowercase();
    let helper = ["fsnotifier", "fsnotifier64", "jcef_helper", "chrome_crashpad_handler", "crashpad_handler"].contains(&binary)
        || (matches!(binary,"java"|"javaw") && ["/jbr/","/jre/"].iter().any(|dir| lower.contains(dir)))
        || (matches!(binary,"node"|"electron") && lower.contains("/resources/app/"))
        || (binary=="electron" && lower.ends_with(".app/contents/macos/electron"))
        || binary.ends_with(" helper") || binary.ends_with(" helper (renderer)") || binary.ends_with(" helper (gpu)") || binary.ends_with(" helper (plugin)");
    for &(label, binaries, folders) in products {
        let launcher = binaries.contains(&binary);
        let xcode_helper = label == "Xcode" && ["sourcekitservice", "sourcekit-lsp",
            "xcbuildservice", "swiftbuildservice"].contains(&binary);
        let backend = match label {
            "Rider" => rider_backend(binary) && !lower.contains("/rider/r2r/"),
            "Visual Studio" => binary.starts_with("servicehub.") || matches!(binary,"devenv.servicehub"|"microsoft.servicehub.controller"),
            "Sublime Text" => binary.starts_with("plugin_host-") || binary == "sublime_text_helper",
            _ => false,
        };
        if !launcher && !helper && !xcode_helper && !backend { continue; }
        let mut end = 0;
        for segment in path.split('/') {
            end += segment.len();
            let key = segment.to_lowercase();
            if product_folder(&key,folders) {
                // Separate Visual Studio editions installed under the same vendor folder.
                if label == "Visual Studio" {
                    let mut segments = path[end..].split('/').skip(1);
                    if let (Some(year),Some(edition)) = (segments.next(),segments.next()) {
                        if year.chars().all(|c|c.is_ascii_digit()) && !edition.is_empty() {
                            end += year.len()+edition.len()+2;
                        }
                    }
                }
                return Some((path[..end].into(), label.into()));
            }
            end += 1;
        }
        // Known launcher names support portable/custom installations. Without
        // a recognized install root, helpers are deliberately not attributed.
        if launcher { return Some((path.clone(), label.into())); }
    }
    None
}

pub(crate) fn rider_backend(binary: &str) -> bool {
    matches!(binary,"rider.backendhost" | "jetbrains.rider.backendhost" | "jetbrains.resharper.host"
        | "jetbrains.roslyn.worker" | "jetbrains.ijent.sidecar" | "jetbrains.rider.backend.environmentanalyzer")
        || binary.starts_with("jetbrains.debugger.worker")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rider_backends_are_install_specific_and_installers_never_join() {
        let root="C:/Program Files/JetBrains/JetBrains Rider 2025.1.2";
        let app=identity("rider64.exe",&format!("{root}/bin/rider64.exe")).unwrap();
        for dir in ["lib/ReSharperHost","lib/ReSharperHost/windows-x64"] {
            assert_eq!(identity("Rider.BackendHost.exe",&format!("{root}/{dir}/Rider.BackendHost.exe")),Some(app.clone()));
        }
        assert_eq!(identity("fsnotifier.exe",&format!("{root}/bin/fsnotifier.exe")),Some(app.clone()));
        assert!(identity("Rider.BackendHost.exe","D:/repo/Rider.BackendHost.exe").is_none());
        assert!(identity("dotnet.exe",&format!("{root}/lib/ReSharperHost/dotnet.exe")).is_none());
        assert!(identity("Rider.BackendHost.exe","C:/JetBrains/Rider/r2r/cache/Rider.BackendHost.exe").is_none());
        assert!(identity("VSCodeUserSetup-x64.exe","C:/Microsoft VS Code/VSCodeUserSetup-x64.exe").is_none());
        assert!(identity("Code.exe","C:/Temp/is-a1.tmp/Code.exe").is_none());
        assert!(identity("Code.exe","C:/Temp/vscode-inno-updater-123/Code.exe").is_none());
        assert!(identity("node.exe","C:/PyCharm/project/node.exe").is_none());
        assert_eq!(identity("pycharm64.exe","C:/apps/PyCharm 2024.3.1/bin/pycharm64.exe"),
            identity("fsnotifier.exe","C:/apps/PyCharm 2024.3.1/bin/fsnotifier.exe"));
    }

    #[test]
    fn ide_helpers_share_the_installation_but_unrelated_runtimes_do_not() {
        let main=identity("studio64.exe","C:/Apps/Android Studio/bin/studio64.exe").unwrap();
        assert_eq!(main,identity("java.exe","C:/Apps/Android Studio/jbr/bin/java.exe").unwrap());
        assert!(identity("java.exe","C:/Java/bin/java.exe").is_none());
        assert!(identity("chrome.exe","C:/Apps/Android Studio/chrome.exe").is_none());
        assert!(identity("node.exe","C:/projects/microsoft vs code-fake/node.exe").is_none());
        assert_eq!(identity("Electron","/Applications/Visual Studio Code.app/Contents/MacOS/Electron").unwrap().1,"Visual Studio Code");
        assert_eq!(identity("Code Helper (Renderer)","/Applications/Visual Studio Code.app/Contents/Frameworks/Code Helper (Renderer).app/x").unwrap().1,"Visual Studio Code");
        assert_eq!(identity("java","/apps/JetBrains/PyCharm 2026.2/jbr/bin/java").unwrap().1,"PyCharm");
        assert_eq!(identity("Code.exe","D:/portable/editor/Code.exe").unwrap().1,"Visual Studio Code");
        assert_eq!(identity("XCBuildService","/Applications/Xcode.app/Contents/Developer/XCBuildService").unwrap().1,"Xcode");
        assert!(identity("XCBuildService","/usr/bin/XCBuildService").is_none());
        assert_ne!(main.0,identity("studio64.exe","D:/Android Studio/bin/studio64.exe").unwrap().0);
    }
}
