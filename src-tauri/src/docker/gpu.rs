//! Optional local nvidia_gpu_exporter samples. Docker Desktop guest PIDs cannot
//! be safely joined with host GPU counters. Require a full container identity.
use super::{Container, valid_id};
use std::time::Duration;

fn container_id(mut labels:&str) -> Option<&str> {
    let mut id=None;
    while !labels.is_empty() {
        let (key,rest)=labels.trim_start().split_once("=\"")?;
        let mut escape=false;
        let end=rest.char_indices().find_map(|(i,c)| {
            if escape {escape=false; return None}
            if c=='\\' {escape=true; return None}
            (c=='"').then_some(i)
        })?;
        if key=="container_id" {
            let value=&rest[..end];
            if !valid_id(value) || id.replace(value).is_some() {return None}
        }
        labels=rest[end+1..].trim();
        if !labels.is_empty() {labels=labels.strip_prefix(',')?;}
    }
    id
}

fn apply(rows:&mut [Container], body:&str) {
    let values:std::collections::HashMap<_,_>=rows.iter().enumerate()
        .map(|(index,row)|(row.id.clone(),index)).collect();
    for line in body.lines() {
        let Some((metric,rest))=line.split_once('{') else {continue};
        if !matches!(metric,"nvidia_smi_compute_app_sm_utilization_ratio" |
            "nvidia_smi_graphics_app_sm_utilization_ratio") {continue}
        let Some((labels,raw))=rest.rsplit_once('}') else {continue};
        let Some(index)=container_id(labels).and_then(|id|values.get(id)) else {continue};
        let Ok(ratio)=raw.trim().parse::<f64>() else {continue};
        if !(0.0..=1.0).contains(&ratio) {continue}
        // Processes can run concurrently. Report the busiest observed process.
        let value=&mut rows[*index].gpu;
        *value=Some(value.unwrap_or(0.0).max(100.0*ratio));
    }
}

pub(super) async fn sample(rows:&mut [Container])->Option<()> {
    let _=rustls::crypto::ring::default_provider().install_default();
    let client=reqwest::Client::builder().no_proxy().redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(2)).build().ok()?;
    let mut response=client.get("http://127.0.0.1:9835/metrics").send().await.ok()?;
    if !response.status().is_success() {return None}
    let mut body=Vec::new();
    while let Some(chunk)=response.chunk().await.ok()? {
        if body.len()+chunk.len()>4*1024*1024 {return None}
        body.extend_from_slice(&chunk);
    }
    apply(rows,std::str::from_utf8(&body).ok()?);
    Some(())
}

#[test]
fn gpu_requires_exact_container_and_reports_peak_not_sum() {
    let id="a".repeat(64);
    let mut rows=vec![Container{id:id.clone(),..Default::default()},Container{id:"b".repeat(64),..Default::default()}];
    apply(&mut rows,&format!(r#"
nvidia_smi_compute_app_sm_utilization_ratio{{pid="12",container_id="{id}"}} 0.16
nvidia_smi_graphics_app_sm_utilization_ratio{{container_id="{id}",pid="23"}} 0.25
nvidia_smi_compute_app_sm_utilization_ratio{{container_id="{id}"}} 1.5
nvidia_smi_compute_app_sm_utilization_ratio{{container_id="bbbbbbbbbbbb"}} 0.5
nvidia_smi_gpu_utilization_ratio{{container_id="{id}"}} 0.99
"#));
    assert_eq!(rows[0].gpu,Some(25.0));
    assert_eq!(rows[1].gpu,None);
}
