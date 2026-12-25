use crate::size_index::{map_key, ResultIndexes};
use rusqlite::{Connection, OpenFlags};
use serde::Serialize;
use std::collections::HashMap;

const PAGE_SIZE: usize = 10;

#[derive(Serialize)]
struct ModelFile {
    path: String,
    bytes: String,
    format: &'static str,
    app: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct InventoryPage {
    files: Vec<ModelFile>,
    count: usize,
    bytes: String,
    matched_count: usize,
    matched_bytes: String,
    page_size: usize,
}

fn format(name: &str) -> &'static str {
    match name.rsplit_once('.').map(|(_, ext)| ext.to_ascii_lowercase()).as_deref() {
        Some("gguf") => "GGUF",
        Some("safetensors") => "Safetensors",
        Some("onnx") => "ONNX",
        _ => "Ollama blob",
    }
}

// Only use owners from this scan. A filename alone cannot identify its app.
fn owner<'a>(path: &str, owners: &'a HashMap<String, String>) -> Option<&'a str> {
    let key = map_key(path);
    let mut current = key.as_str();
    loop {
        if let Some(app) = owners.get(current) {
            return Some(app);
        }
        current = current.rsplit_once('/')?.0;
    }
}

fn page(
    db: &Connection,
    query: &str,
    offset: usize,
    owners: HashMap<String, String>,
) -> rusqlite::Result<InventoryPage> {
    let owners = owners.into_iter().map(|(path, app)| (map_key(&path), app)).collect();
    let needle = query.trim().to_lowercase();
    // Reverse the existing primary key. Stream totals without loading every path
    // into memory or rounding large byte counts through a floating-point SUM.
    let mut statement = db.prepare("SELECT bytes,path FROM model_files ORDER BY bytes DESC,identity DESC")?;
    let mut rows = statement.query([])?;
    let (mut count, mut matched_count) = (0, 0);
    let (mut bytes, mut matched_bytes) = (0u128, 0u128);
    let mut files = Vec::with_capacity(PAGE_SIZE);
    while let Some(row) = rows.next()? {
        let size: u64 = row.get(0)?;
        count += 1;
        bytes += u128::from(size);
        if needle.is_empty() && (matched_count < offset || files.len() == PAGE_SIZE) {
            matched_count += 1;
            matched_bytes += u128::from(size);
            continue;
        }
        let path: String = row.get(1)?;
        let name = path.rsplit(['/', '\\']).next().unwrap_or_default();
        let format = format(name);
        let app = owner(&path, &owners);
        if !needle.is_empty()
            && !name.to_lowercase().contains(&needle)
            && !format.to_lowercase().contains(&needle)
            && !app.is_some_and(|value| value.to_lowercase().contains(&needle))
        {
            continue;
        }
        if matched_count >= offset && files.len() < PAGE_SIZE {
            files.push(ModelFile { path, bytes: size.to_string(), format, app: app.map(str::to_owned) });
        }
        matched_count += 1;
        matched_bytes += u128::from(size);
    }
    Ok(InventoryPage {
        files, count, bytes: bytes.to_string(), matched_count,
        matched_bytes: matched_bytes.to_string(), page_size: PAGE_SIZE,
    })
}

#[tauri::command]
pub(crate) async fn model_inventory(
    index_id: String,
    query: String,
    offset: u32,
    owners: HashMap<String, String>,
    indexes: tauri::State<'_, ResultIndexes>,
) -> Result<InventoryPage, String> {
    let index = indexes.get(&index_id)?;
    tauri::async_runtime::spawn_blocking(move || {
        Connection::open_with_flags(&index.database, OpenFlags::SQLITE_OPEN_READ_ONLY)
            .and_then(|db| page(&db, &query, offset as usize, owners))
            .map_err(|e| e.to_string())
    }).await.map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inventory_uses_index_only_and_filters_by_closest_owner_format_or_name() {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch("CREATE TABLE model_files(bytes INTEGER, identity TEXT, path TEXT, PRIMARY KEY(bytes, identity)) WITHOUT ROWID;
            INSERT INTO model_files VALUES
                (9007199254740993, 'a', 'D:/AI/Models/Big.GGUF'),
                (20, 'b', 'D:/AI/other.onnx'),
                (20, 'c', 'D:/AI-2/shard.safetensors'),
                (1, 'd', '/models/blobs/sha256-abc');").unwrap();
        let owners = HashMap::from([
            ("d:/ai".into(), "Other tool".into()),
            ("d:/ai/models/".into(), "LM Studio".into()),
        ]);
        let all = page(&db, "", 0, owners.clone()).unwrap();
        assert_eq!(all.count, 4);
        assert_eq!(all.bytes, "9007199254741034");
        assert_eq!(all.bytes, all.matched_bytes);
        assert_eq!(all.files[0].format, "GGUF");
        assert_eq!(all.files[0].app.as_deref(), Some("LM Studio"));
        assert_eq!(all.files[1].app, None);
        assert_eq!(all.files[2].app.as_deref(), Some("Other tool"));
        assert_eq!(all.files[3].format, "Ollama blob");
        for (query, bytes) in [(" Big ", "9007199254740993"), ("studio", "9007199254740993"),
            ("OLLAMA", "1"), ("shard", "20"), ("%", "0")] {
            let result = page(&db, query, 0, owners.clone()).unwrap();
            assert_eq!(result.matched_bytes, bytes);
            assert_eq!(result.files.len(), result.matched_count);
            assert_eq!(result.count, 4);
        }
    }

    #[test]
    fn paging_equal_sizes_is_stable_and_bounded() {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch("CREATE TABLE model_files(bytes INTEGER, identity TEXT, path TEXT, PRIMARY KEY(bytes, identity)) WITHOUT ROWID;").unwrap();
        for i in 0..=PAGE_SIZE {
            db.execute("INSERT INTO model_files VALUES(10,?1,?2)", [i.to_string(),format!("{i}.onnx")]).unwrap();
        }
        for query in ["", "onnx"] {
            let first = page(&db, query, 0, HashMap::new()).unwrap();
            let last = page(&db, query, PAGE_SIZE, HashMap::new()).unwrap();
            assert_eq!(first.files.len(), PAGE_SIZE);
            assert_eq!(last.files.len(), 1);
            assert_eq!(last.matched_count, PAGE_SIZE + 1);
            assert!(!first.files.iter().any(|file| file.path == last.files[0].path));
        }
    }
}
