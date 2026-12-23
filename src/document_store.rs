//! One host-selected folder of GenRoBag XML files. Only pages that explicitly
//! register these operations in their endpoint list expose the store.
use crate::bag::{registry, DataValue};
use genro_bag::{Bag, BagNode};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, OpenOptions},
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::Mutex,
};

const LIMIT: usize = 2 * 1024 * 1024;
static WRITES: Mutex<()> = Mutex::new(());
type Result<T> = std::result::Result<T, String>;

pub struct DocumentStore {
    root: PathBuf,
    folder: String,
    writable: bool,
}

fn field<'a>(params: &'a Value, name: &str) -> Result<&'a str> {
    params[name]
        .as_str()
        .ok_or_else(|| format!("Expected {name}"))
}

fn revision(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

impl DocumentStore {
    pub fn new(root: &Path, folder: &str, writable: bool) -> Result<Self> {
        if folder.is_empty() || root.is_symlink() || !root.is_dir() {
            return Err("Invalid document folder".into());
        }
        Ok(Self {
            root: root.canonicalize().map_err(|_| "Invalid document folder")?,
            folder: folder.into(),
            writable,
        })
    }

    fn path(&self, name: &str) -> Result<PathBuf> {
        if name.contains(['/', '\\', ':', '\0'])
            || !name.ends_with(".xml")
            || self.root.is_symlink()
        {
            return Err("Expected an XML file in the document folder".into());
        }
        let file = self.root.join(name);
        if file.is_symlink() {
            return Err("Symbolic links are not exposed".into());
        }
        Ok(file)
    }

    fn read_bytes(&self, path: &Path) -> Result<Vec<u8>> {
        if !path.is_file() {
            return Err("Document not found".into());
        }
        let mut opts = OpenOptions::new();
        opts.read(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
        }
        let input = opts.open(path).map_err(|_| "Cannot open document")?;
        if !input
            .metadata()
            .map_err(|_| "Cannot inspect document")?
            .is_file()
        {
            return Err("Not a regular file".into());
        }
        let mut bytes = Vec::new();
        input
            .take(LIMIT as u64 + 1)
            .read_to_end(&mut bytes)
            .map_err(|_| "Cannot read document")?;
        if bytes.len() > LIMIT || bytes.contains(&0) {
            return Err("Only UTF-8 documents up to 2 MiB are supported".into());
        }
        Ok(bytes)
    }

    fn read(&self, name: &str) -> Result<(Bag, String)> {
        let bytes = self.read_bytes(&self.path(name)?)?;
        let xml = std::str::from_utf8(&bytes).map_err(|_| "Expected UTF-8")?;
        Ok((Bag::from_xml(registry(), xml)?, revision(&bytes)))
    }

    pub fn get_file_system_selection(&self, p: &Value) -> Result<DataValue> {
        if field(p, "folders")? != self.folder || self.root.is_symlink() {
            return Err("Document folder unavailable".into());
        }
        if p.get("include").is_some_and(|v| v != "*.xml") {
            return Err("Expected *.xml".into());
        }
        let columns: Vec<_> = if p["columns"].is_null() {
            vec![]
        } else {
            field(p, "columns")?.split(',').collect()
        };
        for key in &columns {
            let mut chars = key.chars();
            if !chars.next().is_some_and(char::is_alphabetic)
                || !chars.all(|c| c == '_' || c.is_alphanumeric())
            {
                return Err("Expected top-level document fields".into());
            }
        }
        let mut names = Vec::new();
        for entry in fs::read_dir(&self.root).map_err(|_| "Cannot list folder")? {
            let entry = entry.map_err(|_| "Cannot read entry")?;
            if entry
                .file_type()
                .map_err(|_| "Cannot inspect entry")?
                .is_file()
            {
                if let Ok(name) = entry.file_name().into_string() {
                    if name.ends_with(".xml") {
                        names.push(name);
                    }
                }
            }
        }
        names.sort_by_cached_key(|s| (s.to_lowercase(), s.clone()));
        let mut rows = Bag::new();
        for name in names {
            let (data, rev) = self.read(&name)?;
            let label: String = name.bytes().map(|b| format!("{b:02x}")).collect();
            let mut row = BagNode::new(format!("n_{label}"), genro_bag::Value::default());
            for key in &columns {
                row.attrs
                    .insert((*key).into(), data.get_item_static(key).unwrap_or_default());
            }
            row.attrs.insert("_pkey".into(), name.into());
            row.attrs.insert("revision".into(), rev.into());
            for key in ["_protect_write", "_protect_delete"] {
                row.attrs.insert(key.into(), (!self.writable).into());
            }
            rows.append_node(row);
        }
        DataValue::try_from(rows)
    }

    pub fn get_site_document(&self, p: &Value) -> Result<DataValue> {
        let (data, rev) = self.read(field(p, "path")?)?;
        let mut result = Bag::new();
        result.append_node(BagNode::new("content", genro_bag::Value::Bag(data)));
        result.append_node(BagNode::new("revision", rev));
        result.append_node(BagNode::new("writable", self.writable));
        DataValue::try_from(result)
    }

    fn check_revision(&self, path: &Path, expected: &str) -> Result<()> {
        if revision(&self.read_bytes(path)?) != expected {
            return Err("File changed on disk. Reopen the document.".into());
        }
        Ok(())
    }

    /// A null revision creates a new file. Replacements require its current digest.
    pub fn save_site_document(&self, p: &Value) -> Result<DataValue> {
        if !self.writable {
            return Err("Remote editing is disabled".into());
        }
        let name = field(p, "path")?;
        let previous = match p.get("revision") {
            Some(Value::Null) => None,
            Some(Value::String(rev)) => Some(rev.as_str()),
            _ => return Err("Expected document revision or null".into()),
        };
        let data = crate::bag::read_bag(field(p, "data")?)?;
        let xml = data.to_legacy_xml()?;
        // Never replace an existing document with unreadable XML.
        Bag::from_xml(registry(), &xml)?;
        let revision = self.persist(name, &xml, previous)?;
        Ok(json!({"path":name,"savedPkey":name,"revision":revision}).into())
    }

    pub fn delete_file_rows(&self, p: &Value) -> Result<DataValue> {
        if !self.writable {
            return Err("Remote editing is disabled".into());
        }
        let _guard = WRITES.lock().map_err(|_| "Document lock failed")?;
        let name = field(p, "files")?;
        let path = self.path(name)?;
        self.check_revision(&path, field(p, "revision")?)?;
        fs::remove_file(path).map_err(|_| "Cannot delete document")?;
        Ok(json!({"deleted":name}).into())
    }
}

impl DocumentStore {
    fn persist(&self, name: &str, xml: &str, previous: Option<&str>) -> Result<String> {
        if !self.writable {
            return Err("Remote editing is disabled".into());
        }
        if xml.len() > LIMIT || xml.contains('\0') {
            return Err("Invalid document size or encoding".into());
        }
        let _guard = WRITES.lock().map_err(|_| "Document lock failed")?;
        let path = self.path(name)?;
        let mut pending = tempfile::NamedTempFile::new_in(&self.root)
            .map_err(|_| "Cannot create temporary file")?;
        pending
            .write_all(xml.as_bytes())
            .map_err(|_| "Cannot write document")?;
        pending
            .as_file()
            .sync_all()
            .map_err(|_| "Cannot sync document")?;
        if let Some(expected) = previous {
            self.check_revision(&path, expected)?;
            let mode = fs::symlink_metadata(&path)
                .map_err(|_| "Cannot inspect document")?
                .permissions();
            pending
                .as_file()
                .set_permissions(mode)
                .map_err(|_| "Cannot preserve permissions")?;
            pending
                .persist(&path)
                .map_err(|_| "Cannot replace document")?;
        } else {
            pending
                .persist_noclobber(&path)
                .map_err(|_| "Cannot create document. Check whether it already exists.")?;
        }
        Ok(revision(xml.as_bytes()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const TICKET: &str = include_str!("../tests/fixtures/documents/ticket.xml");

    #[test]
    fn atomic_document_lifecycle() {
        let folder = tempfile::tempdir().unwrap();
        let store = DocumentStore::new(folder.path(), "tickets", true).unwrap();
        let first = store.persist("one.xml", TICKET, None).unwrap();
        assert!(store.persist("one.xml", TICKET, None).is_err());
        let (data, rev) = store.read("one.xml").unwrap();
        assert_eq!(rev, first);
        assert_eq!(
            crate::bag::encode_field(&data.get_item_static("date").unwrap()).unwrap(),
            "2026-12-23::D"
        );
        let changed = TICKET.replace("Æ", "Updated");
        let second = store.persist("one.xml", &changed, Some(&first)).unwrap();
        assert_ne!(first, second);
        assert!(store.persist("one.xml", TICKET, Some(&first)).is_err());
        assert!(store
            .delete_file_rows(&json!({"files":"one.xml","revision":first}))
            .is_err());
        assert_eq!(store.read("one.xml").unwrap().1, second);
        store
            .delete_file_rows(&json!({"files":"one.xml","revision":second}))
            .unwrap();
        assert_eq!(fs::read_dir(folder.path()).unwrap().count(), 0);
    }

    #[test]
    fn folder_scope_and_protection() {
        let folder = tempfile::tempdir().unwrap();
        let store = DocumentStore::new(folder.path(), "tickets", true).unwrap();
        let ro = DocumentStore::new(folder.path(), "tickets", false).unwrap();
        let rev = store.persist("one.xml", TICKET, None).unwrap();
        assert!(ro.persist("one.xml", TICKET, Some(&rev)).is_err());
        assert!(ro.persist("two.xml", TICKET, None).is_err());
        assert!(ro
            .delete_file_rows(&json!({"files":"one.xml","revision":rev}))
            .is_err());
        assert!(store
            .persist("large.xml", &"x".repeat(LIMIT + 1), None)
            .is_err());
        for path in [
            "../one.xml",
            "/one.xml",
            "x/one.xml",
            "x\\one.xml",
            "one.txt",
        ] {
            assert!(store.read(path).is_err());
            assert!(store.persist(path, TICKET, None).is_err());
            assert!(store
                .delete_file_rows(&json!({"files":path,"revision":rev}))
                .is_err());
        }
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(
                folder.path().join("one.xml"),
                folder.path().join("link.xml"),
            )
            .unwrap();
            assert!(store.read("link.xml").is_err());
            assert!(store.persist("link.xml", TICKET, Some(&rev)).is_err());
            assert!(store
                .delete_file_rows(&json!({"files":"link.xml","revision":rev}))
                .is_err());
        }
        for args in [
            json!({"folders":"other"}),
            json!({"folders":"tickets","columns":"_pkey"}),
            json!({"folders":"tickets","columns":"a.b"}),
            json!({"folders":"tickets","include":"*"}),
        ] {
            assert!(store.get_file_system_selection(&args).is_err());
        }
        let result = ro
            .get_file_system_selection(&json!({"folders":"tickets","columns":"title,date"}))
            .unwrap()
            .to_native()
            .unwrap();
        let genro_bag::Value::Bag(rows) = result else {
            panic!("selection Bag")
        };
        assert_eq!(rows.nodes().len(), 1);
        let row = &rows.nodes()[0];
        assert_eq!(row.label, "n_6f6e652e786d6c");
        assert_eq!(row.attrs["_protect_write"], true.into());
        assert_eq!(row.attrs["_protect_delete"], true.into());
        assert_eq!(row.attrs["title"], genro_bag::Value::from("Æ & b"));
    }
}
