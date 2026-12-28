use crate::{model::*, rules::{self, Context, Evidence, Rule}};
use std::{
    cmp::Reverse,
    collections::BinaryHeap,
    fs, io,
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

#[derive(Debug, Clone)]
pub struct ScanOptions {
    pub max_entries: Option<u64>,
    pub max_depth: Option<usize>,
    pub max_findings: usize,
    pub max_largest_entries: usize,
    pub max_warnings: usize,
    pub progress_interval: Duration,
    /// Computer mode partitions volumes; Unix mount crossings are not followed.
    pub same_file_system: bool,
    /// Prefer the branch containing this directory, e.g. the current user's home.
    pub preferred_path: Option<PathBuf>,
    /// Excluded subtrees/files. Sizes measure only the remaining scan scope.
    pub excluded_paths: Vec<PathBuf>,
    pub exclude_app_bundles: bool,
    pub exclude_system_attributes: bool,
}
impl Default for ScanOptions {
    fn default() -> Self {
        Self {
            max_entries: Some(1_000_000), max_depth: Some(128), max_findings: 10_000,
            max_largest_entries: 100, max_warnings: 100,
            progress_interval: Duration::from_millis(100),
            same_file_system: false, preferred_path: None, excluded_paths: Vec::new(),
            exclude_app_bundles: false, exclude_system_attributes: false,
        }
    }
}

impl ScanOptions {
    /// Computer scans have no entry or depth cutoff. Output retention is still
    /// bounded independently; progress and cancellation continue throughout.
    pub fn computer(preferred_path: Option<PathBuf>) -> Self {
        Self { max_entries: None, max_depth: None, same_file_system: true,
            preferred_path, ..Default::default() }
    }
}

pub fn inspect_workspace(root: &Path) -> io::Result<InspectionReport> {
    scan_workspace(root, ScanOptions::default(), &AtomicBool::new(false), |_| {})
}

/// A read-only, iterative walk of one explicitly selected directory.
pub fn scan_workspace<F: FnMut(&ScanProgress)>(
    root: &Path, options: ScanOptions, cancel: &AtomicBool, on_progress: F,
) -> io::Result<InspectionReport> {
    run_scan(&[root.to_path_buf()], options, cancel, on_progress, false, None)
}

/// Receives each measured regular file and subdirectory exactly once. Errors
/// abort explicitly; a failed sink must never silently return an incomplete index.
pub trait SizeSink {
    /// A scoped scan may partition nested locations and count hard links once.
    fn include(&mut self, _path: &Path, _metadata: &fs::Metadata) -> io::Result<bool> { Ok(true) }
    /// Omit later names of a hard-linked file from scoped logical results as well.
    fn unique_files(&self) -> bool { false }
    fn record(&mut self, entry: &SizedEntry) -> io::Result<()>;
}
impl<F: FnMut(&SizedEntry) -> io::Result<()>> SizeSink for F {
    fn record(&mut self, entry: &SizedEntry) -> io::Result<()> { self(entry) }
}

pub fn scan_workspace_with_sink<'a, F: FnMut(&ScanProgress)>(
    root: &Path, options: ScanOptions, cancel: &'a AtomicBool, on_progress: F, sink: &'a mut dyn SizeSink,
) -> io::Result<InspectionReport> {
    run_scan(&[root.to_path_buf()], options, cancel, on_progress, false, Some(sink))
}

/// Scan several roots with shared limits, cumulative progress, and one bounded
/// result set. Other requested roots are pruned from ancestor walks, so nested
/// mounts/roots are not counted twice. Root failures do not abort other roots.
pub fn scan_locations<F: FnMut(&ScanProgress)>(
    roots: &[PathBuf], options: ScanOptions, cancel: &AtomicBool, on_progress: F,
) -> io::Result<InspectionReport> {
    run_scan(roots, options, cancel, on_progress, true, None)
}

pub fn scan_locations_with_sink<'a, F: FnMut(&ScanProgress)>(
    roots: &[PathBuf], options: ScanOptions, cancel: &'a AtomicBool, on_progress: F, sink: &'a mut dyn SizeSink,
) -> io::Result<InspectionReport> {
    run_scan(roots, options, cancel, on_progress, true, Some(sink))
}

fn checked_root(root: &Path) -> io::Result<PathBuf> {
    let metadata = fs::symlink_metadata(root)?;
    if is_link(&metadata) || !metadata.is_dir() {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "Select a folder directly, not a link or file."));
    }
    root.canonicalize()
}

fn run_scan<'a, F: FnMut(&ScanProgress)>(
    roots: &[PathBuf], mut options: ScanOptions, cancel: &'a AtomicBool, on_progress: F, computer: bool,
    sink: Option<&'a mut dyn SizeSink>,
) -> io::Result<InspectionReport> {
    if roots.is_empty() || roots.len() > 256 || roots.iter().any(|root| !root.is_absolute()) || options.max_entries == Some(0) {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "Provide 1–256 absolute folder paths and a positive scan limit."));
    }
    let mut plans = Vec::new();
    for root in roots {
        let (path, error) = match checked_root(root) {
            Ok(path) => (path, None),
            Err(error) if !computer => return Err(error),
            Err(error) => (root.to_path_buf(), Some(error)),
        };
        if !plans.iter().any(|(existing, _)| existing == &path) { plans.push((path, error)); }
    }
    options.preferred_path = options.preferred_path.and_then(|path| path.canonicalize().ok());
    let exclusions = crate::exclusions::Exclusions::new(&options.excluded_paths, options.exclude_app_bundles);
    if !computer && (exclusions.contains(&plans[0].0) ||
        (options.exclude_system_attributes && plans[0].0.parent().is_some() &&
            fs::symlink_metadata(&plans[0].0).is_ok_and(|m| system_attribute(&m)))) {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "This folder is excluded. Choose another folder or remove the user exclusion."));
    }
    let root_label = if computer { "Whole computer".into() } else { display_path(&plans[0].0) };
    let mut scanner = Scanner {
        report: InspectionReport {
            root: root_label, scope: if computer { "computer" } else { "recursive" }.into(), status: ScanStatus::Completed,
            total_size_complete: true, stats: ScanStats { total_allocated_bytes: Some(0), read_errors: Some(ReadErrors::default()), ..Default::default() }, projects: Vec::new(),
            findings: Vec::new(), largest_entries: Vec::new(), warnings: Vec::new(),
            warnings_omitted: 0, results_truncated: false, roots: Vec::new(),
        },
        root_count: plans.len(), root_index: 0,
        partition_roots: plans.iter().filter(|(_, error)| error.is_none()).map(|(path, _)| path.clone()).collect(),
        root_device: None,
        options, exclusions, cancel, on_progress, last_progress: Instant::now(),
        largest: BinaryHeap::new(), halted: false,
        links: Default::default(), unique_files: sink.as_ref().is_some_and(|s| s.unique_files()),
        size_sink: sink, sink_error: None,
    };
    for (index, (root, error)) in plans.into_iter().enumerate() {
        scanner.root_index = index + 1;
        if scanner.exclusions.contains(&root) {
            scanner.report.stats.excluded_entries += 1;
            scanner.report.roots.push(RootReport { path: display_path(&root), status: RootStatus::Excluded,
                logical_bytes: 0, allocated_bytes: None, size_complete: true, error: None });
            continue;
        }
        if scanner.should_stop() {
            scanner.report.total_size_complete = false;
            scanner.report.roots.push(RootReport { path: display_path(&root), status: RootStatus::NotScanned,
                logical_bytes: 0, allocated_bytes: None, size_complete: false, error: None });
            continue;
        }
        let result = if let Some(error) = error {
            Err(error)
        } else {
            scanner.progress(&root, true, false);
            scanner.walk(&root)
        };
        match result {
            Ok((bytes, allocated_bytes, complete)) => {
                let status = if scanner.report.status == ScanStatus::Cancelled { RootStatus::Cancelled }
                    else if scanner.halted { RootStatus::Limited } else { RootStatus::Completed };
                scanner.report.total_size_complete &= complete;
                scanner.report.roots.push(RootReport { path: display_path(&root), status,
                    logical_bytes: bytes, allocated_bytes, size_complete: complete, error: None });
            }
            Err(error) if !computer => return Err(error),
            Err(error) => {
                scanner.report.stats.record_read_error(error.kind());
                scanner.report.total_size_complete = false;
                scanner.warn(format!("Could not scan disk/folder: {}: {error}", display_path(&root)));
                scanner.report.roots.push(RootReport { path: display_path(&root), status: RootStatus::Failed,
                    logical_bytes: 0, allocated_bytes: None, size_complete: false, error: Some(error.to_string()) });
            }
        }
    }
    if scanner.report.stats.directories_scanned == 0 {
        scanner.report.stats.total_allocated_bytes = None;
    }
    scanner.report.findings.sort_by(|a, b| b.logical_bytes.cmp(&a.logical_bytes).then(a.path.cmp(&b.path)));
    scanner.report.projects.sort_by(|a, b| a.path.cmp(&b.path));
    scanner.report.largest_entries = scanner.largest.drain().map(|v| v.0).collect();
    scanner.report.largest_entries.sort_by(|a, b| b.logical_bytes.cmp(&a.logical_bytes).then(a.path.cmp(&b.path)));
    scanner.progress(Path::new(""), true, true);
    if let Some(error) = scanner.sink_error { return Err(error); }
    Ok(scanner.report)
}

fn allocation_sum(a: Option<u64>, b: Option<u64>) -> Option<u64> {
    a?.checked_add(b?)
}

struct Frame {
    path: PathBuf,
    depth: usize,
    context: Context,
    evidence: Evidence,
    rule: Option<Rule>,
    matched_ancestor: bool,
    bytes: u64,
    allocated: Option<u64>,
    opened: bool,
    complete: bool,
    children: Vec<PathBuf>,
    project_index: Option<usize>,
    last_file_change_time: Option<u64>,
    file_activity_complete: bool,
    excluded_before: u64,
}
impl Frame {
    fn unread(path: PathBuf, depth: usize, context: Context, rule: Option<Rule>, matched_ancestor: bool) -> Self {
        Self { path, depth, context, rule, matched_ancestor, evidence: Evidence::default(), bytes: 0, allocated: None, opened: false, complete: false, children: Vec::new(), project_index: None, last_file_change_time: None, file_activity_complete: false, excluded_before: 0 }
    }
}

struct Scanner<'a, F> {
    exclusions: crate::exclusions::Exclusions,
    report: InspectionReport,
    options: ScanOptions,
    cancel: &'a AtomicBool,
    on_progress: F,
    last_progress: Instant,
    largest: BinaryHeap<Reverse<SizedEntry>>,
    size_sink: Option<&'a mut dyn SizeSink>,
    sink_error: Option<io::Error>,
    halted: bool,
    partition_roots: Vec<PathBuf>,
    root_device: Option<u64>,
    links: std::collections::HashSet<(u64, u64)>,
    unique_files: bool,
    root_index: usize,
    root_count: usize,
}
impl<F: FnMut(&ScanProgress)> Scanner<'_, F> {
    fn walk(&mut self, root: &Path) -> io::Result<(u64, Option<u64>, bool)> {
        self.root_device = device_id(&fs::symlink_metadata(root)?);
        let (context, rule) = rules::root_context(root);
        let mut stack = vec![self.open_directory(root.to_path_buf(), 0, context, rule, false)?];
        let mut root_result = (0, None, false);
        while !stack.is_empty() {
            if self.should_stop() {
                let frame = stack.last_mut().unwrap();
                frame.complete = false;
                frame.file_activity_complete = false;
                frame.children.clear();
            }
            if let Some(child) = stack.last_mut().unwrap().children.pop() {
                let parent = stack.last().unwrap();
                let depth = parent.depth + 1;
                let matched_ancestor = parent.matched_ancestor || parent.rule.is_some();
                let (context, rule) = rules::directory_rule(&child, parent.context, &parent.evidence);
                let frame = if self.options.max_depth.is_some_and(|limit| depth > limit) {
                    self.report.status = ScanStatus::Limited;
                    self.warn(format!("Subtree skipped at depth limit: {}", display_path(&child)));
                    Frame::unread(child, depth, context, rule, matched_ancestor)
                } else {
                    self.open_directory(child.clone(), depth, context, rule, matched_ancestor).unwrap_or_else(|error| {
                        self.report.stats.record_read_error(error.kind());
                        self.warn(format!("{}: {error}", display_path(&child)));
                        Frame::unread(child, depth, context, rule, matched_ancestor)
                    })
                };
                stack.push(frame);
            } else {
                let frame = stack.pop().unwrap();
                self.record_directory(&frame);
                if let Some(index) = frame.project_index {
                    let project = &mut self.report.projects[index];
                    project.last_file_change_time = frame.last_file_change_time;
                    project.file_activity_complete = frame.file_activity_complete;
                }
                if let Some(parent) = stack.last_mut() {
                    if frame.project_index.is_none() && frame.context.discovers_projects() && !parent.evidence.node_output(&frame.path) {
                        parent.last_file_change_time = parent.last_file_change_time.max(frame.last_file_change_time);
                        parent.file_activity_complete &= frame.file_activity_complete;
                    }
                    if let Some(index) = parent.project_index.filter(|_| frame.path.ends_with("node_modules")) {
                        self.report.projects[index].node_modules = Some(ProjectSize {
                            logical_bytes: frame.bytes, allocated_bytes: frame.allocated,
                            size_complete: frame.complete && frame.excluded_before == self.report.stats.excluded_entries,
                        });
                    }
                    parent.bytes = self.add_bytes(parent.bytes, frame.bytes);
                    // Unread subtrees are separately flagged partial. An unavailable
                    // allocation on a measured file must propagate to its ancestors.
                    if frame.opened {
                        parent.allocated = allocation_sum(parent.allocated, frame.allocated);
                    }
                    parent.complete &= frame.complete;
                } else { root_result = (frame.bytes, frame.allocated, frame.complete); }
            }
        }
        Ok(root_result)
    }
    fn should_stop(&mut self) -> bool {
        if self.cancel.load(Ordering::Relaxed) {
            self.report.status = ScanStatus::Cancelled;
            self.halted = true;
        }
        self.halted
    }

    fn skipped(&mut self, reason: &str, path: &Path) {
        // Frequent links must not allocate messages after the example log fills.
        if self.report.warnings.len() < self.options.max_warnings {
            self.warn(format!("{reason}: {}", display_path(path)));
        } else {
            self.report.warnings_omitted += 1;
        }
    }

    fn warn(&mut self, warning: String) {
        if self.report.warnings.len() < self.options.max_warnings { self.report.warnings.push(warning); }
        else { self.report.warnings_omitted += 1; }
    }

    fn add_bytes(&mut self, a: u64, b: u64) -> u64 {
        a.checked_add(b).unwrap_or_else(|| {
            self.halted = true;
            self.report.status = ScanStatus::Limited;
            self.warn("Size counter limit reached. Scan incomplete.".into());
            u64::MAX
        })
    }

    fn progress(&mut self, path: &Path, force: bool, finished: bool) {
        if force || self.last_progress.elapsed() >= self.options.progress_interval {
            (self.on_progress)(&ScanProgress { stats: self.report.stats.clone(), current_path: display_path(path), finished,
                root_index: self.root_index, root_count: self.root_count });
            self.last_progress = Instant::now();
        }
    }

    fn open_directory(&mut self, path: PathBuf, depth: usize, context: Context, rule: Option<Rule>, matched_ancestor: bool) -> io::Result<Frame> {
        let mut frame = Frame::unread(path, depth, context, rule, matched_ancestor);
        frame.excluded_before = self.report.stats.excluded_entries;
        let mut saw_modules = false;
        let mut skipped_activity_paths = Vec::new();
        if self.should_stop() { return Ok(frame); }
        // Recheck immediately before opening a queued directory. This reduces
        // link-swap exposure but cannot make a live walk race-free.
        let metadata = fs::symlink_metadata(&frame.path)?;
        if is_link(&metadata) {
            self.report.stats.skipped_links += 1;
            self.warn(format!("Changed link/reparse point skipped: {}", display_path(&frame.path)));
            return Ok(frame);
        }
        if !metadata.is_dir() { return Err(io::Error::new(io::ErrorKind::NotADirectory, "Folder changed during scan.")); }
        let iterator = fs::read_dir(&frame.path)?;
        self.report.stats.directories_scanned += 1;
        frame.complete = true;
        frame.allocated = Some(0);
        frame.opened = true;
        frame.file_activity_complete = true;
        for entry in iterator {
            if self.should_stop() { frame.complete = false; frame.file_activity_complete = false; break; }
            if self.options.max_entries.is_some_and(|limit| self.report.stats.entries_seen >= limit) {
                self.halted = true;
                self.report.status = ScanStatus::Limited;
                frame.complete = false;
                frame.file_activity_complete = false;
                self.warn(format!("{} item limit reached. Results are partial.", self.options.max_entries.unwrap()));
                break;
            }
            self.report.stats.entries_seen += 1;
            let entry = match entry {
                Ok(entry) => entry,
                Err(error) => {
                    self.report.stats.record_read_error(error.kind());
                    frame.complete = false;
                    frame.file_activity_complete = false;
                    self.warn(format!("Could not read an item in {}: {error}", display_path(&frame.path)));
                    continue;
                }
            };
            let path = entry.path();
            if context.discovers_projects() && path.ends_with("node_modules") { saw_modules = true; }
            if self.exclusions.contains(&path) {
                self.report.stats.excluded_entries += 1;
                if context.discovers_projects() { skipped_activity_paths.push(path); }
                continue;
            }
            let mut skipped = true;
            let mut metadata = fs::symlink_metadata(&path);
            if let (Ok(meta), Some(sink)) = (&metadata, &mut self.size_sink) {
                if !is_link(meta) && !(self.options.exclude_system_attributes && system_attribute(meta)) {
                    match sink.include(&path, meta) {
                        Ok(false) => continue,
                        Err(error) => metadata = Err(error),
                        Ok(true) => (),
                    }
                }
            }
            match metadata {
                Ok(metadata) if self.options.exclude_system_attributes && system_attribute(&metadata) => {
                    self.report.stats.excluded_entries += 1;
                }
                Ok(metadata) if is_link(&metadata) => {
                    self.report.stats.skipped_links += 1;
                    frame.complete = false;
                    self.skipped("Link/reparse point skipped", &path);
                }
                Ok(metadata) if metadata.is_dir() && (
                    self.partition_roots.contains(&path) ||
                    (self.options.same_file_system && device_id(&metadata) != self.root_device)
                ) => {
                    self.report.stats.skipped_mounts += 1;
                    frame.complete = false;
                    self.skipped("Volume boundary / separate scan root skipped", &path);
                }
                Ok(metadata) if metadata.is_dir() => {
                    skipped = false;
                    if context.discovers_projects() && path.ends_with(".git") {
                        let head = path.join("HEAD");
                        frame.evidence.git_marker = !self.exclusions.contains(&head) &&
                            fs::symlink_metadata(head).is_ok_and(|m| m.is_file() && !is_link(&m) &&
                                !(self.options.exclude_system_attributes && system_attribute(&m)));
                    }
                    frame.children.push(path.clone());
                }
                Ok(metadata) if metadata.is_file() => {
                    skipped = false;
                    // Only multiply linked files retain identities. Query allocation
                    // while the metadata is hot, never by rescanning the saved paths.
                    let (allocated, contribution) = match crate::measure_file(&path, &metadata, &mut self.links, true) {
                        Ok(Some((_, disk))) => (disk, disk),
                        Ok(None) if self.unique_files => continue,
                        Ok(None) => (None, Some(0)),
                        Err(error) if self.unique_files => {
                            self.report.stats.record_read_error(error.kind());
                            frame.complete = false;
                            frame.file_activity_complete = false;
                            self.warn(format!("{}: {error}", display_path(&path)));
                            continue;
                        }
                        Err(_) => (None, None),
                    };
                    let stats = &mut self.report.stats;
                    if contribution.is_none() { stats.allocation_unavailable += 1; }
                    stats.total_allocated_bytes = allocation_sum(stats.total_allocated_bytes, contribution);
                    frame.allocated = allocation_sum(frame.allocated, contribution);
                    let bytes = metadata.len();
                    self.report.stats.files_scanned += 1;
                    self.report.stats.total_logical_bytes = self.add_bytes(self.report.stats.total_logical_bytes, bytes);
                    frame.bytes = self.add_bytes(frame.bytes, bytes);
                    if context.discovers_projects() {
                        frame.evidence.observe_file(&path);
                        if path.ends_with(".git") {
                            // Worktree gitdir references are validated during the desktop Git inspection.
                            frame.evidence.git_marker = bytes > 8;
                        } else {
                            let modified = unix_seconds(metadata.modified());
                            frame.file_activity_complete &= modified.is_some();
                            frame.last_file_change_time = frame.last_file_change_time.max(modified);
                        }
                    }
                    if let Some(rule) = rules::file_rule(&path, context) {
                        self.record_finding(&path, EntryKind::File, bytes, allocated, true, rule, matched_ancestor || frame.rule.is_some());
                    }
                    self.keep_largest(SizedEntry { path: display_path(&path), kind: EntryKind::File, logical_bytes: bytes, allocated_bytes: allocated, size_complete: true });
                }
                Ok(_) => {
                    self.report.stats.skipped_special += 1;
                    frame.complete = false;
                    self.skipped("Special file type skipped", &path);
                }
                Err(error) => {
                    self.report.stats.record_read_error(error.kind());
                    frame.complete = false;
                    self.warn(format!("{}: {error}", display_path(&path)));
                }
            }
            self.progress(&path, false, false);
            if skipped && context.discovers_projects() { skipped_activity_paths.push(path); }
        }
        if context.discovers_projects() {
            // A directory marker can be enumerated after an excluded output folder.
            frame.file_activity_complete &= !skipped_activity_paths.iter().any(|path|
                rules::directory_rule(path, context, &frame.evidence).0.discovers_projects() && !frame.evidence.node_output(path));
            let ecosystems = frame.evidence.ecosystems();
            if !ecosystems.is_empty() {
                self.report.stats.projects_found += 1;
                if self.report.projects.len() < self.options.max_findings {
                    frame.project_index = Some(self.report.projects.len());
                    // A seen folder starts unmeasured until its frame finishes. This
                    // also covers excluded folders, links and cancellation before descent.
                    let node_modules = Some(ProjectSize { logical_bytes: 0, allocated_bytes: (!saw_modules && frame.complete).then_some(0), size_complete: !saw_modules && frame.complete });
                    self.report.projects.push(Project { path: display_path(&frame.path), ecosystems: ecosystems.into_iter().map(String::from).collect(),
                        node_modules, last_file_change_time: None, directory_created_time: unix_seconds(metadata.created()), file_activity_complete: false });
                } else { self.report.results_truncated = true; }
            }
        }
        // Reverse so pop() visits lexically earlier directories first. File
        // enumeration remains filesystem ordered, notably for partial scans.
        let preferred = self.options.preferred_path.as_ref();
        frame.children.sort_by(|a, b| {
            let priority = |path: &PathBuf| preferred.is_some_and(|preferred| preferred.starts_with(path));
            priority(a).cmp(&priority(b)).then_with(|| b.cmp(a))
        });
        self.progress(&frame.path, false, false);
        Ok(frame)
    }

    fn record_directory(&mut self, frame: &Frame) {
        if let Some(rule) = frame.rule {
            self.record_finding(&frame.path, EntryKind::Directory, frame.bytes, frame.allocated, frame.complete, rule, frame.matched_ancestor);
        }
        if frame.depth > 0 {
            self.keep_largest(SizedEntry { path: display_path(&frame.path), kind: EntryKind::Directory, logical_bytes: frame.bytes, allocated_bytes: frame.allocated, size_complete: frame.complete });
        }
    }

    fn record_finding(&mut self, path: &Path, kind: EntryKind, bytes: u64, allocated_bytes: Option<u64>, complete: bool, rule: Rule, matched_ancestor: bool) {
        self.report.stats.findings_found += 1;
        if !matched_ancestor {
            self.report.stats.recognized_logical_bytes = self.add_bytes(self.report.stats.recognized_logical_bytes, bytes);
        }
        if self.report.findings.len() < self.options.max_findings {
            self.report.findings.push(Finding {
                path: display_path(path), kind, category: rule.category, disposition: rule.disposition,
                tool: rule.tool.into(), rule_id: rule.id.into(), reason: rule.reason.into(), logical_bytes: bytes, allocated_bytes, size_complete: complete,
            });
        } else { self.report.results_truncated = true; }
    }

    fn keep_largest(&mut self, entry: SizedEntry) {
        if self.sink_error.is_none() {
            if let Some(sink) = &mut self.size_sink {
                if let Err(error) = sink.record(&entry) {
                    self.sink_error = Some(error); self.halted = true;
                    self.report.status = ScanStatus::Limited;
                }
            }
        }
        retain_largest(&mut self.largest, &entry, self.options.max_largest_entries);
    }
}

/// Return whether an item was omitted. Avoid copying every path after a heap fills.
fn retain_largest(heap: &mut BinaryHeap<Reverse<SizedEntry>>, entry: &SizedEntry, limit: usize) -> bool {
    if limit == 0 { return true; }
    if heap.len() == limit && heap.peek().is_some_and(|smallest| entry <= &smallest.0) { return true; }
    heap.push(Reverse(entry.clone()));
    if heap.len() > limit { heap.pop(); true } else { false }
}

pub fn display_path(path: &Path) -> String {
    let text = path.to_string_lossy();
    #[cfg(windows)]
    {
        if let Some(unc) = text.strip_prefix(r"\\?\UNC\") { return format!(r"\\{unc}"); }
        if let Some(local) = text.strip_prefix(r"\\?\") { return local.to_owned(); }
    }
    text.into_owned()
}

fn is_link(metadata: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        metadata.file_attributes() & 0x400 != 0 // FILE_ATTRIBUTE_REPARSE_POINT
    }
    #[cfg(not(windows))]
    { metadata.file_type().is_symlink() }
}

fn unix_seconds(time: io::Result<SystemTime>) -> Option<u64> {
    time.ok()?.duration_since(UNIX_EPOCH).ok().map(|elapsed| elapsed.as_secs())
}

fn system_attribute(metadata: &fs::Metadata) -> bool {
    #[cfg(windows)]
    { use std::os::windows::fs::MetadataExt; metadata.file_attributes() & 4 != 0 }
    #[cfg(not(windows))]
    { let _ = metadata; false }
}

fn device_id(metadata: &fs::Metadata) -> Option<u64> {
    #[cfg(unix)]
    { use std::os::unix::fs::MetadataExt; Some(metadata.dev()) }
    #[cfg(not(unix))]
    { let _ = metadata; None }
}
