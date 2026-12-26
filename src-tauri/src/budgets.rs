//! Advisory limits. No scheduling, process control or client-supplied tools.
use crate::{exclusions::ExclusionStore, gpu::Status, inventory, monitor::Snapshot};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{collections::BTreeMap, fs, path::Path};

const FILE: &str = "resource-budgets.json";
pub(crate) type Rules = BTreeMap<String, Limits>;

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Limits {
    cpu_percent: Option<u8>,
    ram_gib: Option<f64>,
    gpu_percent: Option<u8>,
}

fn validate(rules: &Rules) -> Result<(), String> {
    if rules.is_empty() { return Ok(()); }
    let catalog = inventory::catalog();
    for (id, rule) in rules {
        if !catalog.iter().any(|tool| tool.id == *id) || *rule == Limits::default()
            || [rule.cpu_percent, rule.gpu_percent].into_iter().flatten().any(|n| !(1..=100).contains(&n))
            || rule.ram_gib.is_some_and(|v| !(0.01..=65536.0).contains(&v)) {
            return Err("Choose a known AI tool and at least one valid resource budget.".into());
        }
    }
    Ok(())
}

fn load(directory: &Path) -> Result<Rules, String> {
    let bytes = match fs::read(directory.join(FILE)) {
        Ok(v) => v,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Rules::new()),
        Err(_) => return Err("Cannot read resource budgets.".into()),
    };
    let rules = serde_json::from_slice(&bytes).map_err(|_| "Invalid resource budget settings.")?;
    validate(&rules)?;
    Ok(rules)
}

fn persist(directory: &Path, rules: &Rules) -> Result<(), String> {
    validate(rules)?;
    fs::create_dir_all(directory).map_err(|e| e.to_string())?;
    let mut file = tempfile::NamedTempFile::new_in(directory).map_err(|e| e.to_string())?;
    serde_json::to_writer(file.as_file_mut(), rules).map_err(|e| e.to_string())?;
    file.as_file().sync_all().map_err(|e| e.to_string())?;
    file.persist(directory.join(FILE)).map_err(|e| e.to_string())?;
    Ok(())
}

#[tauri::command]
pub(crate) fn resource_budgets(update: Option<Rules>, store: tauri::State<'_, ExclusionStore>) -> Result<Rules, String> {
    let directory = store.directory();
    if let Some(rules) = update {
        persist(&directory, &rules)?;
        return Ok(rules);
    }
    load(&directory)
}

fn level(value: Option<f64>, limit: Option<f64>, partial: bool) -> &'static str {
    let Some(max) = limit else { return "unset"; };
    match value {
        Some(n) if n >= max => "reached",
        Some(_) if !partial => "within",
        _ => "unknown",
    }
}

fn rows(rules: &Rules, sample: &Snapshot) -> Vec<Value> {
    if rules.is_empty() { return vec![]; }
    inventory::catalog().into_iter().filter_map(|tool| {
        let limit = rules.get(&tool.id)?;
        let mut count = 0;
        let mut cpu = Some(0.0);
        let mut ram = Some(0u64);
        for process in sample.processes.iter().filter(|p| p.tool_id.as_ref() == Some(&tool.id)) {
            count += 1;
            cpu = cpu.zip(process.cpu_percent).map(|(sum,v)| sum + f64::from(v));
            ram = ram.and_then(|sum| sum.checked_add(process.memory_bytes.as_deref()?.parse().ok()?));
        }
        if count == 0 { cpu = None; ram = None; }
        let gpu = sample.gpu_tools.iter().find(|g| g.tool_id == tool.id).map(|g| &g.reading);
        let partial = gpu.is_some_and(|g| g.status == Status::Partial);
        let percent = gpu.filter(|g| matches!(g.status, Status::Measured | Status::Partial)).and_then(|g|g.percent);
        let gib = ram.map(|n| n as f64 / 1073741824.0);
        let levels = [
            level(cpu, limit.cpu_percent.map(f64::from), false),
            level(gib, limit.ram_gib, false),
            level(percent, limit.gpu_percent.map(f64::from), partial),
        ];
        let recommendation = if count == 0 { "not_detected" }
            else if levels.contains(&"reached") { "defer_parallel_work" }
            else if levels.contains(&"unknown") { "check_usage_first" }
            else { "within_budget" };
        Some(json!({"toolId":tool.id, "name":tool.name, "limits":limit,
            "usage":{"cpuPercent":cpu,"ramGib":gib,"gpuPercent":percent,"gpuPartial":partial},
            "status":{"cpuPercent":levels[0],"ramGib":levels[1],"gpuPercent":levels[2]},
            "recommendation":recommendation}))
    }).collect()
}

#[derive(Serialize)]
pub(crate) struct Live {
    #[serde(flatten)]
    sample: Snapshot,
    budgets: Option<Vec<Value>>,
}

pub(crate) fn live(sample: Snapshot, directory: &Path) -> Live {
    let budgets = load(directory).ok().map(|rules| rows(&rules, &sample));
    Live { sample, budgets }
}

pub(crate) fn shared(directory: &Path, sample: impl FnOnce() -> Snapshot) -> Result<Value, String> {
    let rules = load(directory)?;
    if rules.is_empty() { return Ok(json!({"mode":"advisory","tools":[]})); }
    let sample = sample();
    let tools = rows(&rules, &sample);
    if load(directory)? != rules { return Err("Budgets changed. Retry.".into()); }
    Ok(json!({"mode":"advisory","sampledAtMs":sample.sampled_at_ms,"tools":tools}))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn partial_readings_only_confirm_exceeded_limits() {
        assert_eq!(level(None, Some(70.), false), "unknown");
        assert_eq!(level(Some(44.), Some(70.), true), "unknown");
        assert_eq!(level(Some(70.), Some(70.), true), "reached");
        assert_eq!(level(Some(44.), Some(70.), false), "within");
        assert_eq!(level(Some(99.), None, false), "unset");
    }

    #[test]
    fn independent_rules_are_validated_persisted_and_revocable() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path();
        let mut rules = Rules::from([
            ("codex".into(), Limits { ram_gib: Some(0.5), ..Default::default() }),
            ("claude-code".into(), Limits { cpu_percent: Some(35), ..Default::default() }),
        ]);
        persist(dir, &rules).unwrap();
        let mut invalid = rules.clone();
        invalid.get_mut("codex").unwrap().gpu_percent = Some(101);
        assert!(persist(dir, &invalid).is_err());
        assert_eq!(load(dir).unwrap(), rules);
        rules.remove("codex");
        persist(dir, &rules).unwrap();
        assert_eq!(load(dir).unwrap(), rules);
        persist(dir, &Rules::new()).unwrap();
        assert_eq!(shared(dir, || panic!("empty settings must skip sampling")).unwrap()["tools"], json!([]));
    }

    #[test]
    fn tool_totals_do_not_expose_processes_or_count_other_tools() {
        let mut sample = crate::monitor::Sampler::default().sample_with_devices(false);
        let mut process = sample.processes.first().unwrap().clone();
        process.name = "private-process".into();
        process.tool_id = Some("codex".into());
        process.cpu_percent = Some(12.);
        process.memory_bytes = Some("536870912".into());
        sample.processes = vec![process.clone(),process.clone()];
        process.tool_id = None;
        sample.processes.push(process);
        let rules = Rules::from([("codex".into(),Limits { cpu_percent:Some(20), ram_gib:Some(2.), gpu_percent:None })]);
        let result = rows(&rules, &sample);
        assert_eq!(result.len(), 1);
        assert_eq!(result[0]["usage"]["cpuPercent"],24.0);
        assert_eq!(result[0]["usage"]["ramGib"],1.0);
        assert_eq!(result[0]["recommendation"],"defer_parallel_work");
        assert!(!result[0].to_string().contains("private-process"));
    }
}
