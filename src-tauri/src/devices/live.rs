use super::{key, udid};
use crate::gpu::Reading;
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use sysinfo::System;

#[derive(Clone, Serialize)]
pub(crate) struct Group {
    id: String,
    pids: Vec<u32>,
    gpu: Reading,
}

struct Process {
    pid: u32,
    parent: Option<u32>,
    start: u64,
    android: Option<String>,
    launcher: bool,
    apple: HashSet<String>,
}

fn android_id(name: &str, exe: &str, args: &[&str]) -> Option<String> {
    let lower = name.to_ascii_lowercase();
    let name = lower.trim_end_matches(".exe");
    if name != "emulator" && !name.starts_with("qemu-system-") { return None; }
    let exe = exe.replace('\\', "/").to_ascii_lowercase();
    if !exe.contains("/emulator/qemu/") && !exe.ends_with("/emulator/emulator.exe")
        && !exe.ends_with("/emulator/emulator") { return None; }
    let mut names = HashSet::new();
    for (index, arg) in args.iter().enumerate() {
        if *arg == "-qemu" { break; }
        if matches!(*arg, "-list-avds" | "-version" | "-help") { return None; }
        let id = if *arg == "-avd" { args.get(index + 1).copied() }
            else { arg.strip_prefix('@').or_else(|| arg.strip_prefix("-avd=")) };
        if let Some(id) = id.filter(|v| !v.is_empty() && !v.contains(['/', '\\'])) {
            names.insert(key("android", id));
        }
    }
    (names.len() == 1).then(|| names.into_iter().next().unwrap())
}

fn apple_id(value: &str) -> Option<String> {
    let id = value.split_once("/CoreSimulator/Devices/")?.1.split('/').next()?;
    udid(id).then(|| key("apple", &id.to_ascii_uppercase()))
}

fn identities(rows: &[Process]) -> HashMap<String, Vec<u32>> {
    let mut groups = HashMap::<String,Vec<u32>>::new();
    let mut children = HashMap::<u32,Vec<&Process>>::new();
    for row in rows {
        if let Some(id) = &row.android { groups.entry(id.clone()).or_default().push(row.pid); }
        if let Some(parent) = row.parent { children.entry(parent).or_default().push(row); }
    }
    for launcher in rows.iter().filter(|r| r.launcher) {
        let mut stack = vec![launcher];
        let mut ids = HashSet::new();
        let mut members = HashSet::new();
        while let Some(p) = stack.pop() {
            if !members.insert(p.pid) { continue; }
            ids.extend(p.apple.iter().cloned());
            if let Some(kids) = children.get(&p.pid) {
                stack.extend(kids.iter().copied().filter(|k| !k.launcher && k.android.is_none()
                    && p.start > 0 && k.start >= p.start));
            }
        }
        if ids.len() == 1 {
            groups.entry(ids.into_iter().next().unwrap()).or_default().extend(members);
        }
    }
    groups
}

pub(crate) fn sample(system: &System, reading: impl Fn(&[u32]) -> Reading) -> Vec<Group> {
    let mut rows = Vec::new();
    for (pid, p) in system.processes() {
        let name = p.name().to_string_lossy();
        let exe = p.exe().and_then(|path| path.to_str()).unwrap_or("");
        let launcher = name == "launchd_sim";
        let mut apple = HashSet::new();
        if cfg!(target_os="macos") {
            if let Some(id) = apple_id(exe) { apple.insert(id); }
            if launcher {
                apple.extend(p.cmd().iter().filter_map(|arg| apple_id(arg.to_str()?)));
            }
        }
        let android = if name.starts_with("qemu-system-") || name.starts_with("emulator") {
            let args: Vec<_> = p.cmd().iter().skip(1).map(|s|s.to_str().unwrap_or("")).collect();
            android_id(&name, exe, &args)
        } else { None };
        if cfg!(target_os="macos") || android.is_some() {
            rows.push(Process {pid:pid.as_u32(), parent:p.parent().map(|p|p.as_u32()), start:p.start_time(),
                android, launcher, apple});
        }
    }
    identities(&rows).into_iter().map(|(id,pids)| Group {id, gpu:reading(&pids), pids}).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_emulator_binaries_with_explicit_ids_match() {
        let exe = r"D:\Sdk\emulator\qemu\windows-x86_64\qemu-system-x86_64.exe";
        let name = "qemu-system-x86_64.exe";
        assert_eq!(android_id(name,exe,&["-avd","Phone"]),Some(key("android","Phone")));
        assert_eq!(android_id("emulator","/sdk/emulator/emulator",&["@Phone"]),Some(key("android","Phone")));
        assert!(android_id(name,"/qemu/qemu-system-x86_64",&["-avd","Phone"]).is_none());
        assert!(android_id(name,exe,&["-avd","Phone","@Tablet"]).is_none());
        assert!(android_id(name,exe,&["-list-avds"]).is_none());
    }
    #[test]
    fn simulator_subtrees_need_unambiguous_evidence_and_valid_parent_age() {
        let a = apple_id("/Library/Developer/CoreSimulator/Devices/00000000-1111-2222-3333-444444444444/data/a").unwrap();
        assert!(apple_id("/CoreSimulator/Devices/not-a-udid/").is_none());
        let row = |pid, parent, start, launcher, apple| Process {
            pid, parent, start, launcher, apple, android:None,
        };
        let mut rows = vec![row(1,None,10,true,HashSet::new()),
            row(2,Some(1),11,false,HashSet::from([a.clone()])),
            row(3,Some(1),8,false,HashSet::new()), row(4,Some(2),12,false,HashSet::new())];
        let mut found=identities(&rows)[&a].clone();
        found.sort();
        assert_eq!(found,[1,2,4]);
        rows[3].apple.insert("other".into());
        assert!(identities(&rows).is_empty());
    }
}
