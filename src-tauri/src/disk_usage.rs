use roomit_core::Exclusions;
use std::{fs, io, path::Path};

pub(crate) fn protected(meta: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        meta.file_attributes() & (0x400 | 4) != 0
    }
    #[cfg(not(windows))]
    { meta.is_symlink() }
}

// System entries stay protected in the dedicated app and device inspectors.
pub(crate) fn measure(path: &Path, meta: &fs::Metadata, links: &mut std::collections::HashSet<(u64,u64)>, allocation: bool) -> io::Result<Option<(u64,Option<u64>)>> {
    if protected(meta) { return Err(io::Error::other("Protected entry")); }
    roomit_core::measure_file(path, meta, links, allocation)
}

// Skip missing optional locations. Reject redirections even in parent directories.
pub(crate) fn directory(path: &Path, policy: &Exclusions, skipped: &mut usize) -> bool {
    if !path.is_absolute() || path.parent().is_none() || policy.contains(path)
        || path.to_string_lossy().starts_with(r"\\") || path.to_string_lossy().starts_with("//") || path.starts_with("/Network")
        || path.components().any(|c| c == std::path::Component::ParentDir) { return false; }
    for parent in path.ancestors().take_while(|p| p.parent().is_some()).collect::<Vec<_>>().into_iter().rev() {
        match fs::symlink_metadata(parent) {
            Ok(meta) if meta.is_dir() && !protected(&meta) => (),
            Err(e) if e.kind() == io::ErrorKind::NotFound => return false,
            _ => { *skipped += 1; return false; }
        }
    }
    true
}
