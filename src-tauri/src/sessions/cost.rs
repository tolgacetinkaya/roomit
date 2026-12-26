//! Match token counters to the same indexed file used by session insights.
//! Prior scan references retained for growth comparisons are never evidence.
use super::{Owner, unpack};
use crate::{computer, locations, monitor::attribution::{self, Project}};
use roomit_core::Exclusions;
use rusqlite::{Connection, params};
use std::{collections::HashMap, path::{Path, PathBuf}};

enum Evidence {
    Current(i64),
    Missing,
    Ambiguous,
}

#[derive(Debug, PartialEq)]
pub(crate) enum Link {
    Indexed(Project),
    CheckDirectory,
}

fn evidence(db: &Connection, at: u64) -> rusqlite::Result<Evidence> {
    if !db.table_exists(Some("main"), "session_scopes")? {
        return Ok(Evidence::Missing);
    }
    db.query_row(
        "SELECT count(*),min(slot) FROM session_scopes WHERE at_ms=?1", [at],
        |row| Ok(match row.get::<_,u64>(0)? {
            0 => Evidence::Missing,
            1 => Evidence::Current(row.get(1)?),
            _ => Evidence::Ambiguous,
        }),
    )
}

pub(crate) struct Projects<'a> {
    db: &'a Connection,
    policy: &'a Exclusions,
    home: Option<PathBuf>,
    evidence: Evidence,
    labels: [HashMap<String, Option<Project>>; 2],
}

impl<'a> Projects<'a> {
    pub(crate) fn new(db: &'a Connection, scanned_at_ms: u64, policy: &'a Exclusions) -> Self {
        Self {
            db, policy,
            home: computer::user_home(),
            evidence: evidence(db, scanned_at_ms).unwrap_or(Evidence::Ambiguous),
            labels: Default::default(),
        }
    }

    pub(crate) fn lookup(&mut self, identity: &str, tool: &str) -> Option<Link> {
        let slot = match self.evidence {
            Evidence::Missing => return Some(Link::CheckDirectory),
            Evidence::Ambiguous => return None,
            Evidence::Current(slot) => slot,
        };
        let owner: String = self.db.prepare_cached(
            "SELECT owner FROM session_bytes WHERE slot=?1 AND identity=?2"
        ).ok()?.query_row(params![slot,identity], |row| row.get(0)).ok()?;
        let (source, owner) = unpack(&owner).ok()?;
        if source != tool { return None; }
        match owner {
            Owner::Project(root) => self.resolve(&root, true).map(Link::Indexed),
            Owner::Unmatched => Some(Link::CheckDirectory),
            Owner::Shared | Owner::Reclassified => None,
        }
    }

    pub(crate) fn from_cwd(&mut self, cwd: &str) -> Option<Project> {
        self.resolve(cwd, false)
    }

    fn resolve(&mut self, path: &str, indexed: bool) -> Option<Project> {
        if path.len() > 4096 { return None; }
        // Codex can report an extended-length drive path on Windows. Removing
        // its prefix leaves extended UNC paths relative, which Policy rejects.
        #[cfg(windows)]
        let path = path.strip_prefix(r"\\?\").unwrap_or(path);
        let labels = &mut self.labels[usize::from(indexed)];
        if let Some(cached) = labels.get(path) { return cached.clone(); }
        let policy = locations::Policy { home: self.home.as_deref()?, excluded: self.policy };
        let project = if indexed {
            policy.resolve(Path::new(path)).ok()
                .and_then(|root| attribution::project_label(&root, policy.home))
        } else {
            attribution::project(Path::new(path), &policy)
        };
        if labels.len() < 1024 {
            labels.insert(path.to_owned(), project.clone());
        }
        project
    }
}

#[cfg(test)]
pub(crate) fn index_sample(db: &Connection, policy: &Exclusions, roots: &[(&str,&Path)], at: u64) -> rusqlite::Result<()> {
    let job = super::Analysis { policy, cancel: Default::default() };
    super::history::restore(db, None, Some(&job))?;
    super::index::collect(db, roots, &job, &mut super::Insights::default())?;
    super::history::replace(db, "local-sample", at)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn current_slot_only_preserves_owner_and_honors_new_exclusions() {
        let dir = tempfile::tempdir().unwrap();
        let root = dunce::canonicalize(dir.path()).unwrap().join("demo");
        std::fs::create_dir(&root).unwrap();
        std::fs::write(root.join("Cargo.toml"), "").unwrap();
        let cwd = root.to_str().unwrap();
        let db = Connection::open_in_memory().unwrap();
        super::super::history::restore(&db, None, None).unwrap();
        db.execute_batch("INSERT INTO session_scopes VALUES(1,'old',10),(2,'current',20)").unwrap();
        let project = Owner::Project(cwd.to_owned()).encode().unwrap();
        let shared = Owner::Shared.encode().unwrap();
        db.execute("INSERT INTO session_bytes VALUES
            (1,'old','1',?1),(2,'codex','1',?1),(2,'claude','1','claude-code|'||?1),
            (2,'shared','1',?2),(2,'unmatched','1',?3)", params![project, shared, Owner::Unmatched.encode().unwrap()]).unwrap();
        let rules = Exclusions::new(&[], false);
        let mut index = Projects::new(&db, 20, &rules);
        let label = index.lookup("codex", "codex").unwrap();
        assert!(matches!(&label, Link::Indexed(p) if p.name=="demo"));
        assert_eq!(index.lookup("claude", "claude-code"), Some(label));
        assert!(index.lookup("claude", "codex").is_none());
        assert!(index.lookup("old", "codex").is_none());
        assert!(index.lookup("shared", "codex").is_none());
        assert_eq!(index.lookup("unmatched","codex"),Some(Link::CheckDirectory));
        let excluded = Exclusions::new(std::slice::from_ref(&root), false);
        assert!(Projects::new(&db, 20, &excluded).lookup("codex", "codex").is_none());
        db.execute_batch("INSERT INTO session_scopes VALUES(3,'collision',20)").unwrap();
        let mut ambiguous = Projects::new(&db, 20, &rules);
        assert!(ambiguous.lookup("codex", "codex").is_none());
        assert!(ambiguous.lookup("unmatched","codex").is_none());
    }

    #[test]
    fn missing_current_reference_requires_explicit_local_marker_for_fallback() {
        let db = Connection::open_in_memory().unwrap();
        let rules = Exclusions::new(&[], false);
        let mut projects = Projects::new(&db, 30, &rules);
        let tmp = tempfile::tempdir().unwrap();
        let home = dunce::canonicalize(tmp.path()).unwrap();
        projects.home = Some(home.clone());
        let root = home.join("demo");
        std::fs::create_dir_all(root.join("src")).unwrap();
        std::fs::write(root.join("Cargo.toml"), "").unwrap();
        assert_eq!(projects.from_cwd(root.join("src").to_str().unwrap()).unwrap().name, "demo");
        #[cfg(windows)]
        assert_eq!(projects.from_cwd(&format!(r"\\?\{}", root.display())).unwrap().name, "demo");
        assert!(projects.from_cwd("//host/share").is_none());
        assert!(projects.from_cwd("relative").is_none());
        assert!(projects.from_cwd(home.to_str().unwrap()).is_none());
    }
}
