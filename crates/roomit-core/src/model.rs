use serde::{Serialize, Deserialize};
use std::cmp::Ordering;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Category {
    BuildOutput,
    Dependencies,
    PythonCache,
    AiUserData,
    AiSettings,
    AiModels,
    ProtectedData,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Disposition { ReviewRequired, Protected }

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum EntryKind { File, Directory }

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Finding {
    pub path: String,
    pub kind: EntryKind,
    pub category: Category,
    pub disposition: Disposition,
    pub tool: String,
    pub rule_id: String,
    pub reason: String,
    #[serde(serialize_with = "serialize_bytes", deserialize_with = "deserialize_bytes")]
    pub logical_bytes: u64,
    #[serde(default, with = "optional_bytes")]
    pub allocated_bytes: Option<u64>,
    pub size_complete: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SizedEntry {
    #[serde(serialize_with = "serialize_bytes", deserialize_with = "deserialize_bytes")]
    pub logical_bytes: u64,
    #[serde(default, with = "optional_bytes")]
    pub allocated_bytes: Option<u64>,
    pub path: String,
    pub kind: EntryKind,
    pub size_complete: bool,
}

// A min-heap of Reverse<SizedEntry> retains the largest entries, preferring
// lexically earlier paths for equal sizes. Results use the same tie-break.
impl Ord for SizedEntry {
    fn cmp(&self, other: &Self) -> Ordering {
        self.logical_bytes.cmp(&other.logical_bytes)
            .then_with(|| other.path.cmp(&self.path))
            .then(self.kind.cmp(&other.kind))
            .then(self.size_complete.cmp(&other.size_complete))
            .then(self.allocated_bytes.cmp(&other.allocated_bytes))
    }
}
impl PartialOrd for SizedEntry {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> { Some(self.cmp(other)) }
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Project {
    pub path: String,
    pub ecosystems: Vec<String>,
    #[serde(default)]
    pub node_modules: Option<ProjectSize>,
    #[serde(default)]
    pub last_file_change_time: Option<u64>,
    #[serde(default)]
    pub directory_created_time: Option<u64>,
    #[serde(default)]
    pub file_activity_complete: bool,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectSize {
    #[serde(serialize_with = "serialize_bytes", deserialize_with = "deserialize_bytes")]
    pub logical_bytes: u64,
    #[serde(default, with = "optional_bytes")]
    pub allocated_bytes: Option<u64>,
    pub size_complete: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ScanStatus { Completed, Cancelled, Limited }

/// Counts survive the bounded log. Classify the original I/O error before formatting it.
#[derive(Debug, Default, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReadErrors {
    pub permission_denied: u64,
    pub not_found: u64,
    pub unavailable: u64,
    pub other: u64,
}

impl ScanStats {
    pub(crate) fn record_allocation(&mut self, disk: Option<u64>) {
        // Keep the lower bound separate so older readers cannot label it as a total.
        if self.allocation_unavailable == 0 {
            if let Some(bytes) = disk {
                self.total_allocated_bytes = self.total_allocated_bytes.and_then(|sum| sum.checked_add(bytes));
                return;
            }
            if self.files_scanned != 0 { self.known_allocated_bytes = self.total_allocated_bytes; }
            self.total_allocated_bytes = None;
        }
        if let Some(bytes) = disk {
            let previous = if self.files_scanned == self.allocation_unavailable {
                Some(0)
            } else {
                self.known_allocated_bytes
            };
            self.known_allocated_bytes = previous.and_then(|sum| sum.checked_add(bytes));
        } else {
            self.allocation_unavailable += 1;
        }
    }

    pub fn record_read_error(&mut self, kind: std::io::ErrorKind) {
        use std::io::ErrorKind::*;
        self.errors += 1;
        let counts = self.read_errors.get_or_insert_with(ReadErrors::default);
        match kind {
            PermissionDenied => counts.permission_denied += 1,
            NotFound | NotADirectory | IsADirectory => counts.not_found += 1,
            ResourceBusy | TimedOut | WouldBlock | NotConnected | NetworkDown |
            NetworkUnreachable | HostUnreachable | StaleNetworkFileHandle => counts.unavailable += 1,
            _ => counts.other += 1,
        }
    }
}

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScanStats {
    pub files_scanned: u64,
    pub directories_scanned: u64,
    pub entries_seen: u64,
    pub skipped_links: u64,
    pub skipped_special: u64,
    pub skipped_mounts: u64,
    pub excluded_entries: u64,
    pub errors: u64,
    #[serde(default)]
    pub read_errors: Option<ReadErrors>,
    #[serde(default)]
    pub allocation_unavailable: u64,
    /// Allocated blocks for measured files only. Older scans have no allocation data.
    #[serde(default, with = "optional_bytes")]
    pub total_allocated_bytes: Option<u64>,
    #[serde(default, with = "optional_bytes")]
    pub known_allocated_bytes: Option<u64>,

    pub projects_found: u64,
    pub findings_found: u64,
    /// Sum of regular file lengths, counting each encountered directory entry.
    /// Not allocated disk space, hardlink deduplication, or reclaimable bytes.
    #[serde(serialize_with = "serialize_bytes", deserialize_with = "deserialize_bytes")]
    pub total_logical_bytes: u64,
    /// Union of recognized paths: a nested finding is not summed twice.
    #[serde(serialize_with = "serialize_bytes", deserialize_with = "deserialize_bytes")]
    pub recognized_logical_bytes: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScanProgress {
    pub stats: ScanStats,
    pub current_path: String,
    pub finished: bool,
    pub root_index: usize,
    pub root_count: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RootStatus { Completed, Cancelled, Limited, Failed, NotScanned, Excluded }

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RootReport {
    pub path: String,
    pub status: RootStatus,
    #[serde(serialize_with = "serialize_bytes", deserialize_with = "deserialize_bytes")]
    pub logical_bytes: u64,
    #[serde(default, with = "optional_bytes")]
    pub allocated_bytes: Option<u64>,
    pub size_complete: bool,
    pub error: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InspectionReport {
    pub root: String,
    pub scope: String,
    pub status: ScanStatus,
    pub total_size_complete: bool,
    pub stats: ScanStats,
    pub projects: Vec<Project>,
    pub findings: Vec<Finding>,
    /// Bounded top list, not a full in-memory file inventory. Directory entries
    /// overlap their children; do not add rows together to calculate totals.
    pub largest_entries: Vec<SizedEntry>,
    pub warnings: Vec<String>,
    pub warnings_omitted: u64,
    pub results_truncated: bool,
    pub roots: Vec<RootReport>,
}

// JavaScript numbers cannot represent every u64. Preserve exact byte counts
// across IPC/JSON, while Rust callers continue to use numeric counters.
fn serialize_bytes<S: serde::Serializer>(bytes: &u64, serializer: S) -> Result<S::Ok, S::Error> {
    serializer.serialize_str(&bytes.to_string())
}

fn deserialize_bytes<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<u64, D::Error> {
    String::deserialize(deserializer)?.parse().map_err(serde::de::Error::custom)
}


mod optional_bytes {
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(bytes: &Option<u64>, serializer: S) -> Result<S::Ok, S::Error> {
        match bytes {
            Some(n) => serializer.serialize_str(&n.to_string()),
            None => serializer.serialize_none(),
        }
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<u64>, D::Error> {
        Option::<String>::deserialize(deserializer)?
            .map(|s| s.parse().map_err(serde::de::Error::custom))
            .transpose()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_allocation_never_counts_as_zero_or_masks_the_known_subtotal() {
        for values in [[None, Some(5), Some(6)], [Some(5), None, Some(6)], [Some(6), Some(5), None]] {
            let mut stats = ScanStats { total_allocated_bytes: Some(0), ..Default::default() };
            for allocation in values {
                stats.record_allocation(allocation);
                stats.files_scanned += 1;
            }
            assert_eq!(stats.total_allocated_bytes, None);
            assert_eq!(stats.known_allocated_bytes, Some(11));
            assert_eq!(stats.allocation_unavailable, 1);
        }
        let mut stats = ScanStats { total_allocated_bytes: Some(0), ..Default::default() };
        stats.record_allocation(None);
        assert_eq!(stats.known_allocated_bytes, None);
        assert_eq!(stats.total_allocated_bytes, None);
    }
}
