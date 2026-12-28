use super::*;

fn binary(path:&Path, windows:bool) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let bytes=if windows { *b"MZ00" } else { [0xcf,0xfa,0xed,0xfe] };
    fs::write(path,bytes).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path,fs::Permissions::from_mode(0o755)).unwrap();
    }
}

#[test]
fn codex_cli_skips_scripts_and_finds_platform_packages_without_shell_path() {
    let dir=tempfile::tempdir().unwrap();
    let root=dunce::canonicalize(dir.path()).unwrap();
    let fake=root.join(".local/bin/codex");
    binary(&fake,false);
    fs::write(fake,b"#!/bin/sh\n").unwrap();
    assert!(user_install(&root,false).is_none());
    let cpu=if cfg!(target_arch="aarch64") {"aarch64"} else {"x86_64"};
    let arch=if cfg!(target_arch="aarch64") {"arm64"} else {"x64"};
    let nvm=root.join(format!(".nvm/versions/node/v22.4.1/lib/node_modules/@openai/codex/node_modules/@openai/codex-darwin-{arch}/vendor/{cpu}-apple-darwin/codex/codex"));
    binary(&nvm,false);
    assert_eq!(user_install(&root,false),Some(dunce::canonicalize(nvm).unwrap()));
    let volta=root.join(format!(".volta/tools/image/packages/@openai/codex/0.172.0/node_modules/@openai/codex/vendor/{cpu}-pc-windows-msvc/bin/codex.exe"));
    binary(&volta,true);
    assert_eq!(user_install(&root,true),Some(dunce::canonicalize(volta).unwrap()));
    let bun=root.join(".bun/bin/codex");
    binary(&bun,false);
    assert_eq!(user_install(&root,false),Some(dunce::canonicalize(bun).unwrap()));
}

#[test]
fn codex_bundle_in_user_applications_requires_a_native_cli() {
    let dir=tempfile::tempdir().unwrap();
    let apps=dunce::canonicalize(dir.path()).unwrap().join("Applications");
    let cli=apps.join("ChatGPT.app/Contents/Resources/codex");
    binary(&cli,false);
    assert!(mac_bundle(&apps).is_none());
    let mut info=plist::Dictionary::new();
    info.insert("CFBundleIdentifier".into(),"com.openai.codex".into());
    plist::Value::Dictionary(info).to_file_binary(apps.join("ChatGPT.app/Contents/Info.plist")).unwrap();
    assert_eq!(mac_bundle(&apps),Some(cli));
    let bundled=apps.join("Codex.app/Contents/Resources/codex");
    binary(&bundled,false);
    assert_eq!(mac_bundle(&apps),Some(bundled));
}

#[cfg(unix)]
#[test]
fn codex_ignores_non_executable_files_and_project_redirects() {
    use std::os::unix::fs::{PermissionsExt,symlink};
    let dir=tempfile::tempdir().unwrap();
    let root=dunce::canonicalize(dir.path()).unwrap();
    let path=root.join(".local/bin/codex");
    binary(&path,false);
    fs::set_permissions(&path,fs::Permissions::from_mode(0o644)).unwrap();
    assert!(user_install(&root,false).is_none());
    let redirected=root.join("project/codex");
    binary(&redirected,false);
    symlink(&redirected,path.parent().unwrap().join("redirected")).unwrap();
    assert!(native(&path.parent().unwrap().join("redirected"),path.parent().unwrap(),false).is_none());
}
