use super::dependency_inventory::{Inventory, Package};
use futures_util::{stream, StreamExt};
use reqwest::{Client, RequestBuilder, Url};
use semver::Version;
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use serde_json::{json, Value};
use std::{collections::BTreeMap, time::{Duration, Instant}};

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Report {
    pub partial: bool,
    pub project_name: Option<String>,
    pub manager: String,
    pub checked: usize,
    pub notes: Vec<String>,
    pub findings: Vec<Finding>,
}

#[derive(Serialize)]
pub struct Finding {
    name: String,
    version: String,
    direct: bool,
    kind: &'static str,
    reason: String,
    target: Option<String>,
    source: String,
}

impl Finding {
    fn new(package: &Package, kind: &'static str, reason: &str, target: Option<String>, source: String) -> Self {
        let text = reason.split_whitespace().collect::<Vec<_>>().join(" ");
        let mut chars = text.chars();
        let mut reason: String = chars.by_ref().take(240).collect();
        if chars.next().is_some() { reason.push('…'); }
        Self {name: package.name.clone(), version: package.version.clone(), direct: package.direct,
            kind, reason, target, source}
    }
}

// Only fixed service origins are contacted. Each untrusted identifier occupies one URL segment.
fn endpoint(base: &str, segments: &[&str]) -> Url {
    let mut url = Url::parse(base).expect("valid service URL");
    url.path_segments_mut().expect("HTTP URL").pop_if_empty().extend(segments.iter().copied());
    url
}

fn allowed_source(url: &str) -> bool {
    fn identifier(value: &str) -> bool {
        value.as_bytes().first().is_some_and(u8::is_ascii_alphanumeric)
            && value.bytes().all(|b| b.is_ascii_alphanumeric() || b"-._~".contains(&b))
    }
    if let Some(id) = url.strip_prefix("https://osv.dev/vulnerability/") {
        return identifier(id);
    }
    let Some(path) = url.strip_prefix("https://www.npmjs.com/package/") else { return false };
    let Some((package, version)) = path.rsplit_once("/v/") else { return false };
    if Version::parse(version).is_err() { return false; }
    match package.split_once('/') {
        Some((scope, name)) => scope.strip_prefix('@').is_some_and(identifier) && identifier(name),
        None => identifier(package),
    }
}

#[tauri::command]
pub fn open_dependency_source(url: String) -> Result<(), String> {
    if !allowed_source(&url) {
        return Err("This dependency source is unavailable.".into());
    }
    tauri_plugin_opener::open_url(url, None::<&str>)
        .map_err(|error| format!("Could not open the dependency source: {error}"))
}

async fn response<T: DeserializeOwned>(request: RequestBuilder) -> Option<T> {
    const MAX_BYTES: usize = 8 * 1024 * 1024;
    let mut response = request.send().await.ok()?.error_for_status().ok()?;
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await.ok()? {
        if body.len() + chunk.len() > MAX_BYTES { return None; }
        body.extend_from_slice(&chunk);
    }
    serde_json::from_slice(&body).ok()
}

#[derive(Deserialize)]
struct Manifest {
    name: String,
    version: String,
    deprecated: Option<String>,
}

fn deprecation(package: &Package, manifest: Manifest) -> Result<Option<Finding>, ()> {
    if manifest.name != package.name || manifest.version != package.version { return Err(()); }
    Ok(manifest.deprecated.filter(|s| !s.trim().is_empty()).map(|reason| {
        // The npm website uses separate scope and name path components for scoped packages.
        let parts: Vec<_> = package.name.split('/').chain(["v", &package.version]).collect();
        Finding::new(package, "deprecated", &reason, None, endpoint("https://www.npmjs.com/package/", &parts).into())
    }))
}

async fn deprecations(client: &Client, packages: &[Package], deadline: Instant) -> (Vec<Finding>, Vec<String>) {
    let checks = stream::iter((0..packages.len()).map(|index| async move {
        if Instant::now() >= deadline { return None; }
        let p = &packages[index];
        let url = endpoint("https://registry.npmjs.org/", &[&p.name, &p.version]);
        deprecation(p, response(client.get(url)).await?).ok()
    })).buffer_unordered(8);
    futures_util::pin_mut!(checks);
    let mut checked = 0;
    let mut findings = Vec::new();
    let mut consecutive_failures = 0;
    while let Some(result) = checks.next().await {
        if let Some(finding) = result {
            checked += 1;
            consecutive_failures = 0;
            findings.extend(finding);
        } else {
            consecutive_failures += 1;
            if consecutive_failures >= 12 || Instant::now() >= deadline { break; }
        }
    }
    let mut notes = Vec::new();
    if checked < packages.len() {
        notes.push(format!("npm deprecation status was unavailable for {} of {} package versions. Retry the check to refresh.", packages.len() - checked, packages.len()));
    }
    (findings, notes)
}

#[derive(Deserialize)]
struct Batch { results: Vec<Matches> }
#[derive(Deserialize)]
struct Matches {
    #[serde(default)]
    vulns: Vec<AdvisoryId>,
    next_page_token: Option<String>,
}
#[derive(Deserialize)]
struct AdvisoryId { id: String }
#[derive(Deserialize)]
struct Advisory {
    id: String,
    withdrawn: Option<String>,
    summary: Option<String>,
    details: Option<String>,
    #[serde(default)]
    affected: Vec<Value>,
}

impl Advisory {
    fn short_reason(&self) -> Option<&str> {
        self.summary.as_deref().filter(|s| !s.trim().is_empty()).or_else(|| {
            self.details.as_deref()?.lines().find(|line| !line.trim().is_empty())
        })
    }
}

// Offer a target only for an explicit affected interval with a published fixed release.
// Unsuitable range types, ambiguous boundaries and unrepaired intervals retain the advisory.
fn fixed_release(package: &Package, affected: &[Value]) -> Option<String> {
    let installed = Version::parse(&package.version).ok()?;
    let mut intervals = Vec::new();
    let mut affected_versions = Vec::new();
    for entry in affected.iter().filter(|e| e["package"]["name"] == package.name && e["package"]["ecosystem"] == "npm") {
        if let Some(versions) = entry["versions"].as_array() {
            affected_versions.extend(versions.iter().filter_map(Value::as_str));
        }
        for range in entry.get("ranges").and_then(Value::as_array).into_iter().flatten() {
            if !matches!(range["type"].as_str(), Some("SEMVER" | "ECOSYSTEM")) { return None; }
            let mut start = None;
            for event in range["events"].as_array()? {
                if let Some(value) = event.get("introduced") {
                    if start.is_some() { return None; }
                    start = Some(match value.as_str()? {
                        "0" => None,
                        version => Some(Version::parse(version).ok()?),
                    });
                } else {
                    let lower = start.take()?;
                    let upper = Version::parse(event.get("fixed")?.as_str()?).ok()?;
                    if lower.as_ref().is_some_and(|v| !v.cmp_precedence(&upper).is_lt()) { return None; }
                    intervals.push((lower, Some(upper)));
                }
            }
            if let Some(lower) = start { intervals.push((lower, None)); }
        }
    }
    let contains = |(lower, upper): &(Option<Version>, Option<Version>), v: &Version| {
        lower.as_ref().is_none_or(|l| !v.cmp_precedence(l).is_lt()) && upper.as_ref().is_none_or(|u| v.cmp_precedence(u).is_lt())
    };
    let target = intervals.iter().filter(|i| contains(i, &installed)).filter_map(|i| i.1.as_ref()).max_by(|a,b| a.cmp_precedence(b))?;
    let target_text = target.to_string();
    if intervals.iter().any(|i| contains(i, target)) || affected_versions.contains(&target_text.as_str()) { return None; }
    Some(target_text)
}

async fn vulnerabilities(client: &Client, packages: &[Package], deadline: Instant) -> (Vec<Finding>, Vec<String>) {
    let mut matches: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    let mut complete = 0;
    const BATCH_SIZE: usize = 200;
    for (batch_index, chunk) in packages.chunks(BATCH_SIZE).enumerate() {
        if Instant::now() >= deadline { break; }
        let queries: Vec<_> = chunk.iter().map(|p| json!({"version": p.version, "package": {"name": p.name, "ecosystem": "npm"}})).collect();
        let request = client.post("https://api.osv.dev/v1/querybatch").json(&json!({"queries":queries}));
        let Some(batch) = response::<Batch>(request).await else { break; };
        if batch.results.len() != chunk.len() { break; }
        for (offset, result) in batch.results.into_iter().enumerate() {
            if result.next_page_token.as_deref().unwrap_or("").is_empty() { complete += 1; }
            for advisory in result.vulns {
                matches.entry(advisory.id).or_default().push(batch_index * BATCH_SIZE + offset);
            }
        }
    }
    let mut notes = Vec::new();
    if complete < packages.len() {
        notes.push(format!("OSV vulnerability coverage was incomplete for {} of {} package versions.", packages.len() - complete, packages.len()));
    }
    let details = stream::iter(matches.into_iter().map(|(id, indices)| async move {
        let detail = if Instant::now() < deadline {
            response::<Advisory>(client.get(endpoint("https://api.osv.dev/v1/vulns/", &[&id]))).await.filter(|v| v.id == id)
        } else { None };
        (id, indices, detail)
    })).buffer_unordered(6);
    futures_util::pin_mut!(details);
    let mut findings = Vec::new();
    let mut missing = 0;
    while let Some((id, indices, detail)) = details.next().await {
        if detail.as_ref().is_some_and(|v| v.withdrawn.is_some()) { continue; }
        if detail.is_none() { missing += 1; }
        let fallback = format!("OSV lists this locked version in advisory {id}.");
        let reason = detail.as_ref().and_then(Advisory::short_reason).unwrap_or(&fallback);
        let url = endpoint("https://osv.dev/vulnerability/", &[&id]).to_string();
        for index in indices {
            let package = &packages[index];
            let target = detail.as_ref().and_then(|v| fixed_release(package, &v.affected));
            findings.push(Finding::new(package, "vulnerability", reason, target, url.clone()));
        }
    }
    if missing > 0 { notes.push(format!("Details were unavailable for {missing} matched OSV advisories.")); }
    (findings, notes)
}

pub async fn check(inventory: Inventory) -> Result<Report, String> {
    let mut report = Report {
        partial: inventory.partial,
        project_name: inventory.project_name,
        manager: inventory.manager,
        checked: inventory.packages.len(),
        notes: inventory.notes,
        findings: vec![],
    };
    if inventory.packages.is_empty() { return Ok(report); }
    // Share the TLS provider used by the Tauri updater, including when this check runs first.
    let _ = rustls::crypto::ring::default_provider().install_default();
    let client = Client::builder()
        .https_only(true)
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(12))
        .user_agent(concat!("Roomit/", env!("CARGO_PKG_VERSION")))
        .build().map_err(|_| "Could not initialize the secure dependency check.")?;
    let deadline = Instant::now() + Duration::from_secs(120);
    let (advisories, deprecated) = futures_util::join!(
        vulnerabilities(&client, &inventory.packages, deadline),
        deprecations(&client, &inventory.packages, deadline),
    );
    for (findings, notes) in [advisories, deprecated] {
        // Online providers only emit notes for missing results or advisory details.
        report.partial |= !notes.is_empty();
        report.findings.extend(findings);
        report.notes.extend(notes);
    }
    report.findings.sort_by(|a,b| {
        (a.kind != "vulnerability", !a.direct, &a.name, &a.version, &a.source).cmp(&(b.kind != "vulnerability", !b.direct, &b.name, &b.version, &b.source))
    });
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn package(name: &str, version: &str) -> Package {
        Package { name: name.to_owned(), version: version.to_owned(), direct: true }
    }

    #[test]
    fn opens_only_package_version_and_advisory_sources() {
        for url in [
            "https://osv.dev/vulnerability/GHSA-abc4-1234-abcd",
            "https://www.npmjs.com/package/next/v/14.2.0-canary.1",
            "https://www.npmjs.com/package/@scope/test/v/1.0.0+build",
            "https://www.npmjs.com/package/@scope/v/v/1.0.0",
        ] { assert!(allowed_source(url), "{url}"); }
        for url in [
            "http://osv.dev/vulnerability/EXAMPLE", "file:///some/file",
            "https://osv.dev.other/vulnerability/EXAMPLE", "https://osv.dev/vulnerability/%2fanything",
            "https://osv.dev/vulnerability/../other", "https://osv.dev/vulnerability/ID?to=https://other",
            "https://www.npmjs.com/package/other", "https://www.npmjs.com/package/test/v/latest",
            "https://www.npmjs.com/package/@scope/name/extra/v/1.0.0",
        ] { assert!(!allowed_source(url), "{url}"); }
    }

    #[test]
    fn recommend_only_a_fix_for_the_locked_version_and_package() {
        let mut entries = vec![json!({"package":{"name":"sample","ecosystem":"npm"},"ranges":[
            {"type":"SEMVER","events":[{"introduced":"0"},{"fixed":"1.2.0"},{"introduced":"2.0.0"},{"fixed":"2.1.0"}]}
        ]})];
        let p = package("sample", "1.1.0");
        assert_eq!(fixed_release(&p, &entries).as_deref(), Some("1.2.0"));
        assert_eq!(fixed_release(&package("sample", "2.0.3"), &entries).as_deref(), Some("2.1.0"));
        assert_eq!(fixed_release(&package("sample", "1.3.0"), &entries), None);
        assert_eq!(fixed_release(&package("other", "1.1.0"), &entries), None);
        entries[0]["ranges"].as_array_mut().unwrap().push(json!({
            "type":"ECOSYSTEM","events":[{"introduced":"1.0.0"}]
        }));
        assert_eq!(fixed_release(&p, &entries), None);
    }

    #[test]
    fn deprecation_requires_matching_registry_identity_and_uses_publisher_reason() {
        let p = package("@example/test", "1.2.3");
        let manifest = |name: &str, reason| Manifest {name: name.into(), version: p.version.clone(), deprecated: reason };
        assert!(deprecation(&p, manifest("other", Some("old".into()))).is_err());
        assert!(deprecation(&p, manifest(&p.name, None)).unwrap().is_none());
        let finding = deprecation(&p, manifest(&p.name, Some("Use\nother-package instead.".into()))).unwrap().unwrap();
        assert_eq!(finding.reason, "Use other-package instead.");
        assert!(finding.target.is_none());
        assert_eq!(finding.source, "https://www.npmjs.com/package/@example/test/v/1.2.3");
        assert_eq!(endpoint("https://registry.npmjs.org/", &[&p.name, &p.version]).path(), "/@example%2Ftest/1.2.3");
    }

    #[test]
    #[ignore = "contacts OSV and the public npm registry"]
    fn public_registry_smoke() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../tests/fixtures/dependency-review");
        let inventory = crate::dependency_inventory::inventory(&root).unwrap();
        assert_eq!(inventory.packages.len(), 2);
        assert_eq!(inventory.project_name.as_deref(), Some("roomit-dependency-demo"));
        let report = tauri::async_runtime::block_on(check(inventory)).unwrap();
        assert!(!report.notes.iter().any(|n| n.contains("unavailable") || n.contains("incomplete")), "{:?}", report.notes);
        assert!(report.findings.iter().any(|f| f.name == "lodash" && f.kind == "vulnerability" && f.target.is_some()));
        assert!(report.findings.iter().any(|f| f.name == "left-pad" && f.kind == "deprecated"));
    }
}
