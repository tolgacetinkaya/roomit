//! Local Docker Desktop measurements are independent of file scans and host
//! process sampling. Only explicitly requested disk snapshots inspect layers.
mod cli;
mod gpu;
use serde::{Deserialize, Serialize};
use std::{collections::{HashMap,HashSet}, sync::{Mutex,OnceLock}, time::{Instant,Duration}};

type Result<T> = std::result::Result<T,&'static str>;

fn valid_id(id:&str)->bool {
    id.len()==64 && id.bytes().all(|c| c.is_ascii_hexdigit())
}

fn percent(raw:&str)->Option<f64> {
    let n=raw.trim().strip_suffix('%')?.parse::<f64>().ok()?;
    (n.is_finite() && n>=0.0).then_some(n)
}

fn records<T:serde::de::DeserializeOwned>(raw:&str)->Result<Vec<T>> {
    raw.lines().filter(|line|!line.trim().is_empty())
        .map(|line|serde_json::from_str(line).map_err(|_|"invalid")).collect()
}

#[derive(Serialize,Deserialize)]
#[serde(rename_all="PascalCase")]
pub(crate) struct Category {
    #[serde(rename="Type")] kind:String,
    size:String, total_count:String, active:String, reclaimable:String,
}

#[derive(Default,Serialize,Deserialize)]
#[serde(rename_all="PascalCase",default)]
pub(crate) struct Item {
    #[serde(rename="ID")] id:String,
    repository:String, tag:String, name:String, names:String, state:String,
    cache_type:String, size:String, unique_size:String, shared_size:String,
    in_use:String, links:String,
}

// Keep only display fields. Labels, commands, mount paths and build instructions
// must never reach the webview.
#[derive(Serialize)]
#[serde(rename_all="PascalCase")]
pub(crate) struct Details {
    images:Vec<Item>, containers:Vec<Item>, volumes:Vec<Item>, build_cache:Vec<Item>,
}

fn details(raw:&str)->Result<Details> {
    #[derive(Deserialize)]
    #[serde(rename_all="PascalCase")]
    struct Report {
        images:Option<Vec<Item>>, containers:Option<Vec<Item>>,
        volumes:Option<Vec<Item>>, build_cache:Option<Vec<Item>>,
    }
    let input:Report=serde_json::from_str(raw).map_err(|_|"invalid")?;
    if input.images.is_none() && input.containers.is_none() && input.volumes.is_none() && input.build_cache.is_none() {
        return Err("invalid")
    }
    let mut out=Details{images:input.images.unwrap_or_default(),containers:input.containers.unwrap_or_default(),
        volumes:input.volumes.unwrap_or_default(),build_cache:input.build_cache.unwrap_or_default()};
    let mut images=HashSet::new();
    out.images.retain(|row|row.id.is_empty() || images.insert(row.id.clone()));
    Ok(out)
}

#[derive(Deserialize)]
struct Stat {
    #[serde(rename="ID")] id:String,
    #[serde(rename="Name")] name:String,
    #[serde(rename="CPUPerc")] cpu:String,
    #[serde(rename="MemUsage")] memory:String,
    #[serde(rename="MemPerc",default)] percent:String,
}

#[derive(Default,Serialize)]
#[serde(rename_all="camelCase")]
struct Container {
    id:String, name:String, cpu:Option<f64>, memory:Option<String>, limit:Option<String>,
    memory_percent:Option<f64>, gpu_requested:Option<bool>, gpu:Option<f64>,
}

fn memory(value:&str)->Option<String> {
    let n=value.trim();
    (n.ends_with('B') && n.starts_with(|c:char|c.is_ascii_digit())).then(||n.to_owned())
}

fn parse_stats(raw:&str)->Result<Vec<Container>> {
    let mut rows=Vec::new();
    for stat in records::<Stat>(raw)? {
        if !valid_id(&stat.id) {return Err("invalid")}
        let (usage,limit)=stat.memory.split_once('/').unwrap_or((&stat.memory,""));
        rows.push(Container{id:stat.id,name:stat.name,cpu:percent(&stat.cpu),memory:memory(usage),
            limit:memory(limit),memory_percent:percent(&stat.percent),..Default::default()});
    }
    Ok(rows)
}

type Requests=HashMap<String,bool>;
fn requests(engine:&cli::Engine,rows:&mut [Container]) {
    // Device requests are immutable for a container ID. Inspect new IDs in
    // bounded batches and drop stopped IDs on each sample.
    static CACHE:OnceLock<Mutex<Requests>>=OnceLock::new();
    let Ok(mut cache)=CACHE.get_or_init(Default::default).lock() else {return};
    let ids:HashSet<&str>=rows.iter().map(|row|row.id.as_str()).collect();
    cache.retain(|id,_|ids.contains(id.as_str()));
    let missing:Vec<_>=ids.into_iter().filter(|id|!cache.contains_key(*id)).collect();
    let start=Instant::now();
    for batch in missing.chunks(64) {
        if start.elapsed()>Duration::from_secs(3) {break}
        let mut args=vec!["inspect","--type","container","--format",
            "{{.Id}} {{range .HostConfig.DeviceRequests}}{{json .Capabilities}}{{end}}"];
        args.extend_from_slice(batch);
        if let Ok(out)=engine.read(&args,4,256*1024) {
            for line in out.lines() {
                if let Some((id,caps))=line.split_once(' ') {
                    if batch.contains(&id) {cache.insert(id.to_owned(),caps.contains("\"gpu\""));}
                }
            }
        }
    }
    for row in rows {row.gpu_requested=cache.get(&row.id).copied();}
}

#[derive(Serialize)]
pub(crate) struct Local<T> {source:String, data:T}

fn live()->Result<Local<Vec<Container>>> {
    let engine=cli::Engine::connect()?;
    let raw=engine.read(&["stats","--no-stream","--no-trunc","--format","{{json .}}"],15,8*1024*1024)?;
    let mut rows=parse_stats(&raw)?;
    requests(&engine,&mut rows);
    Ok(Local{source:engine.source(),data:rows})
}

fn storage()->Result<Local<Vec<Category>>> {
    let engine=cli::Engine::connect()?;
    let out=engine.read(&["system","df","--format","{{json .}}"],90,65536)?;
    let categories=records::<Category>(&out)?;
    if categories.is_empty() {return Err("invalid")}
    Ok(Local{source:engine.source(),data:categories})
}

#[derive(Serialize)]
#[serde(rename_all="camelCase")]
pub(crate) struct Snapshot {source:String,rows:Vec<Container>, gpu_online:Option<bool>}

#[tauri::command]
pub(crate) async fn docker_stats(gpu_enabled:bool)->Result<Snapshot> {
    let Local{source,data:mut rows}=tauri::async_runtime::spawn_blocking(live).await.map_err(|_|"offline")??;
    let gpu_online=if gpu_enabled && !rows.is_empty() {Some(gpu::sample(&mut rows).await.is_some())} else {None};
    Ok(Snapshot{source,rows,gpu_online})
}

#[tauri::command]
pub(crate) async fn docker_storage()->Result<Local<Vec<Category>>> {
    tauri::async_runtime::spawn_blocking(storage).await.map_err(|_|"offline")?
}

fn inventory()->Result<Local<Details>> {
    let engine=cli::Engine::connect()?;
    let raw=engine.read(&["system","df","--verbose","--format","json"],90,32*1024*1024)?;
    Ok(Local{source:engine.source(),data:details(&raw)?})
}

#[tauri::command]
pub(crate) async fn docker_inventory()->Result<Local<Details>> {
    tauri::async_runtime::spawn_blocking(inventory).await.map_err(|_|"offline")?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stats_allow_multiple_cores_and_unknown_readings() {
        let id="1".repeat(64);
        let raw=format!(r#"{{"ID":"{id}","Name":"db","CPUPerc":"203.75%","MemUsage":"12.8MiB / 2GiB","MemPerc":"0.62%"}}"#);
        let rows=parse_stats(&raw).unwrap();
        assert_eq!(rows[0].cpu,Some(203.75));
        assert_eq!(rows[0].memory.as_deref(),Some("12.8MiB"));
        assert_eq!(rows[0].limit.as_deref(),Some("2GiB"));
        assert_eq!(rows[0].gpu,None);
        assert!(parse_stats("").unwrap().is_empty());
        assert!(parse_stats(&raw.replace(&id,"--help")).is_err());
        assert_eq!(percent("NaN%"),None);
        assert_eq!(memory("--"),None);
        assert_eq!(memory("0B").as_deref(),Some("0B"));
    }

    #[test]
    fn details_strip_sensitive_fields_and_deduplicate_image_tags() {
        let out=details(r#"{"Images":[{"ID":"x","Size":"2GB","Tag":"dev"},{"ID":"x","Tag":"latest"}],
            "Volumes":[],"Containers":[{"Names":"db","Command":"secret","Labels":"secret"}],
            "BuildCache":[{"Description":"secret"}]}"#).unwrap();
        assert_eq!(out.images.len(),1);
        assert!(details(r#"{"Images":[],"Volumes":null}"#).unwrap().volumes.is_empty());
        assert!(!serde_json::to_string(&out).unwrap().contains("secret"));
    }

    #[test]
    #[ignore="requires an already running local Docker Engine"]
    fn verify_local_engine() {
        let Local{source,data:groups}=storage().unwrap();
        assert_eq!(groups.len(),4);
        for group in groups {println!("{} {} {}",group.kind,group.total_count,group.size);}
        let inventory=inventory().unwrap();
        assert_eq!(inventory.source,source);
        let data=inventory.data;
        println!("Detail counts: {} {} {} {}",data.images.len(),data.containers.len(),data.volumes.len(),data.build_cache.len());
        let sample=live().unwrap();
        assert_eq!(sample.source,source);
        let rows=sample.data;
        println!("Running: {}, CPU: {}, RAM: {}, GPU requests: {}",rows.len(),
            rows.iter().filter(|r|r.cpu.is_some()).count(),rows.iter().filter(|r|r.memory.is_some()).count(),
            rows.iter().filter(|r|r.gpu_requested==Some(true)).count());
    }
}
