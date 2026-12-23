//! One collection = one folder (git-friendly, like Bruno):
//!   collection.yaml          name, auth, variables, order
//!   environments/<slug>.yaml one file per environment (secret values are NOT stored here)
//!   <dir>/folder.yaml        sub-folder settings + order
//!   <dir>/<slug>.req.yaml    one request per file
//! Item ids are POSIX paths relative to the collection folder ("" is the root).

use std::fs;
use std::path::{Path, PathBuf};

use serde_json::Value;
use unicode_normalization::UnicodeNormalization;

use super::model::{ApiRequest, Environment, FolderSettings, TreeNode};
use super::yaml;

pub const COLLECTION_FILE: &str = "collection.yaml";
pub const FOLDER_FILE: &str = "folder.yaml";
pub const REQ_EXT: &str = ".req.yaml";
pub const ENV_DIR: &str = "environments";

#[derive(Debug)]
pub struct StoreError(pub String);

impl From<std::io::Error> for StoreError {
    fn from(e: std::io::Error) -> Self {
        Self(e.to_string())
    }
}

type R<T> = Result<T, StoreError>;

fn err<T>(m: impl Into<String>) -> R<T> {
    Err(StoreError(m.into()))
}

static NOT_WORD: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| regex::Regex::new(r"[^\p{L}\p{N}]+").unwrap());

/// Same as the JS version (`[^\p{L}\p{N}]+` → '-'), so existing file names stay stable.
pub fn slugify(name: &str) -> String {
    let lower: String = name.nfkc().collect::<String>().to_lowercase();
    let dashed = NOT_WORD.replace_all(&lower, "-");
    let s = super::model::js_take(dashed.trim_matches('-'), 60);
    if s.is_empty() {
        "item".into()
    } else {
        s
    }
}

fn sort_entries(mut names: Vec<String>, order: Option<&Vec<String>>) -> Vec<String> {
    let pos = |n: &str| order.and_then(|o| o.iter().position(|x| x == n)).unwrap_or(usize::MAX);
    names.sort_by(|a, b| pos(a).cmp(&pos(b)).then_with(|| a.to_lowercase().cmp(&b.to_lowercase())).then_with(|| a.cmp(b)));
    names
}

fn parent_of(id: &str) -> &str {
    id.rfind('/').map(|i| &id[..i]).unwrap_or("")
}

fn base_of(id: &str) -> &str {
    id.rfind('/').map(|i| &id[i + 1..]).unwrap_or(id)
}

fn join_id(parent: &str, name: &str) -> String {
    if parent.is_empty() {
        name.to_string()
    } else {
        format!("{parent}/{name}")
    }
}

/// Folder settings plus the display order of its entries.
pub struct Settings {
    pub s: FolderSettings,
    pub order: Option<Vec<String>>,
}

pub struct Store {
    pub root: PathBuf,
}

impl Store {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    /// Absolute path for an item id, refusing anything outside the collection folder.
    pub fn abs(&self, id: &str) -> R<PathBuf> {
        if id.contains('\\') || id.contains('\0') || id.starts_with('/') || id.split('/').any(|p| p == "..") || id.contains(':') {
            return err("invalid item id");
        }
        let mut p = self.root.clone();
        for part in id.split('/').filter(|s| !s.is_empty() && *s != ".") {
            p.push(part);
            // A symlink inside the collection (a cloned repo can carry one) could point a read,
            // write or delete outside the folder, so links are never followed.
            if fs::symlink_metadata(&p).map(|m| m.file_type().is_symlink()).unwrap_or(false) {
                return err("invalid item id");
            }
        }
        if p != self.root && !p.starts_with(&self.root) {
            return err("invalid item id");
        }
        Ok(p)
    }

    fn read_yaml(file: &Path) -> R<Value> {
        let text = fs::read_to_string(file)?;
        yaml::parse(&text).map_err(StoreError)
    }

    fn write_yaml(file: &Path, data: &Value, header: &str) -> R<()> {
        fs::write(file, format!("# {header}\n{}", yaml::stringify(data)))?;
        Ok(())
    }

    // --- folders ---------------------------------------------------------------------------

    fn settings_file(&self, folder: &str) -> R<PathBuf> {
        Ok(self.abs(folder)?.join(if folder.is_empty() { COLLECTION_FILE } else { FOLDER_FILE }))
    }

    pub fn read_settings(&self, folder: &str) -> R<Settings> {
        let raw = Self::read_yaml(&self.settings_file(folder)?).ok();
        let fallback = match base_of(folder) {
            "" => "Collection",
            b => b,
        };
        let mut merged = serde_json::Map::new();
        merged.insert("name".into(), Value::String(fallback.into()));
        if let Some(Value::Object(m)) = &raw {
            for (k, v) in m {
                merged.insert(k.clone(), v.clone());
            }
        }
        let s = serde_json::from_value::<FolderSettings>(Value::Object(merged))
            .ok()
            .filter(|s| s.check().is_ok())
            .unwrap_or_else(|| FolderSettings::named(fallback));
        let order = match raw.as_ref().and_then(|r| r.get("order")) {
            Some(Value::Array(a)) => Some(a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect()),
            _ => None,
        };
        Ok(Settings { s, order })
    }

    pub fn write_settings(&self, folder: &str, s: &FolderSettings, order: Option<Vec<String>>) -> R<()> {
        let order = match order {
            Some(o) => Some(o),
            None => self.read_settings(folder).ok().and_then(|c| c.order),
        };
        let mut data = serde_json::to_value(s).map_err(|e| StoreError(e.to_string()))?;
        if let (Value::Object(m), Some(o)) = (&mut data, order.filter(|o| !o.is_empty())) {
            m.insert("order".into(), serde_json::json!(o));
        }
        let header = if folder.is_empty() { "DevHub collection" } else { "DevHub folder" };
        Self::write_yaml(&self.settings_file(folder)?, &data, header)
    }

    pub fn init(&self, s: &FolderSettings) -> R<()> {
        fs::create_dir_all(&self.root)?;
        self.write_settings("", s, None)
    }

    /// Recursive tree of folders and requests in display order.
    pub fn tree(&self, folder: &str) -> R<Vec<TreeNode>> {
        let dir = self.abs(folder)?;
        let order = self.read_settings(folder)?.order;
        let mut names = Vec::new();
        for e in fs::read_dir(&dir)? {
            let e = e?;
            let name = e.file_name().to_string_lossy().into_owned();
            let is_dir = e.file_type().map(|t| t.is_dir()).unwrap_or(false);
            if (is_dir && !name.starts_with('.') && !(folder.is_empty() && name == ENV_DIR)) || name.ends_with(REQ_EXT) {
                names.push(name);
            }
        }
        let mut out = Vec::new();
        for name in sort_entries(names, order.as_ref()) {
            let id = join_id(folder, &name);
            if name.ends_with(REQ_EXT) {
                if let Ok(r) = self.read_request(&id) {
                    out.push(TreeNode::Request { id, name: r.name, method: r.method, url: r.url });
                }
            } else {
                let s = self.read_settings(&id)?;
                let children = self.tree(&id)?;
                out.push(TreeNode::Folder { id, name: s.s.name, children });
            }
        }
        Ok(out)
    }

    fn unique_name(dir: &Path, base: &str, ext: &str) -> String {
        let mut name = format!("{base}{ext}");
        let mut i = 2;
        while dir.join(&name).exists() {
            name = format!("{base}-{i}{ext}");
            i += 1;
        }
        name
    }

    fn append_order(&self, folder: &str, name: &str, after: Option<&str>) -> R<()> {
        if after.is_none() {
            return self.append_orders(folder, &[name.to_string()]);
        }
        let s = self.read_settings(folder)?;
        let order = match s.order {
            Some(o) => o,
            None => {
                let mut v: Vec<String> = fs::read_dir(self.abs(folder)?)?
                    .filter_map(|e| e.ok().map(|e| e.file_name().to_string_lossy().into_owned()))
                    .filter(|n| n != FOLDER_FILE && n != COLLECTION_FILE)
                    .collect();
                v.sort();
                v
            }
        };
        let mut without: Vec<String> = order.into_iter().filter(|n| n != name).collect();
        match after.and_then(|a| without.iter().position(|n| n == a)) {
            Some(i) => without.insert(i + 1, name.to_string()),
            None => without.push(name.to_string()),
        }
        self.write_settings(folder, &s.s, Some(without))
    }

    /// Adds several entries at the end of a folder's order with one settings write (imports).
    pub fn append_orders(&self, folder: &str, names: &[String]) -> R<()> {
        let s = self.read_settings(folder)?;
        let order = match s.order {
            Some(o) => o,
            None => {
                let mut v: Vec<String> = fs::read_dir(self.abs(folder)?)?
                    .filter_map(|e| e.ok().map(|e| e.file_name().to_string_lossy().into_owned()))
                    .filter(|n| n != FOLDER_FILE && n != COLLECTION_FILE && !names.contains(n))
                    .collect();
                v.sort();
                v
            }
        };
        let adding: std::collections::HashSet<&str> = names.iter().map(String::as_str).collect();
        let mut out: Vec<String> = order.into_iter().filter(|n| !adding.contains(n.as_str())).collect();
        out.extend(names.iter().cloned());
        self.write_settings(folder, &s.s, Some(out))
    }

    /// A new request file in `parent`, not yet in its order (see `append_orders`). Returns its name.
    pub fn new_request_file(&self, parent: &str, req: &ApiRequest) -> R<String> {
        req.check().map_err(StoreError)?;
        let pdir = self.abs(parent)?;
        let name = Self::unique_name(&pdir, &slugify(&req.name), REQ_EXT);
        Self::write_yaml(&pdir.join(&name), &serde_json::to_value(req).unwrap(), "DevHub request")?;
        Ok(name)
    }

    /// A new sub-folder of `parent`, not yet in its order (see `append_orders`). Returns its name.
    pub fn new_folder_dir(&self, parent: &str, s: &FolderSettings) -> R<String> {
        let pdir = self.abs(parent)?;
        let name = Self::unique_name(&pdir, &slugify(&s.name), "");
        fs::create_dir(pdir.join(&name))?;
        self.write_settings(&join_id(parent, &name), s, None)?;
        Ok(name)
    }

    pub fn create_folder(&self, parent: &str, s: &FolderSettings) -> R<String> {
        let pdir = self.abs(parent)?;
        let name = Self::unique_name(&pdir, &slugify(&s.name), "");
        fs::create_dir(pdir.join(&name))?;
        let id = join_id(parent, &name);
        self.write_settings(&id, s, None)?;
        self.append_order(parent, &name, None)?;
        Ok(id)
    }

    // --- requests --------------------------------------------------------------------------

    pub fn read_request(&self, id: &str) -> R<ApiRequest> {
        if !id.ends_with(REQ_EXT) {
            return err("not a request");
        }
        let raw = Self::read_yaml(&self.abs(id)?)?;
        ApiRequest::parse(raw).map_err(|_| StoreError(format!("invalid request file {id}")))
    }

    pub fn write_request(&self, id: &str, req: &ApiRequest) -> R<()> {
        if !id.ends_with(REQ_EXT) || !self.abs(id)?.exists() {
            return err("request not found");
        }
        req.check().map_err(StoreError)?;
        Self::write_yaml(&self.abs(id)?, &serde_json::to_value(req).unwrap(), "DevHub request")
    }

    pub fn create_request(&self, parent: &str, req: &ApiRequest, after: Option<&str>) -> R<String> {
        req.check().map_err(StoreError)?;
        let pdir = self.abs(parent)?;
        let name = Self::unique_name(&pdir, &slugify(&req.name), REQ_EXT);
        let id = join_id(parent, &name);
        Self::write_yaml(&pdir.join(&name), &serde_json::to_value(req).unwrap(), "DevHub request")?;
        self.append_order(parent, &name, after)?;
        Ok(id)
    }

    pub fn duplicate(&self, id: &str) -> R<String> {
        let mut req = self.read_request(id)?;
        req.name = format!("{} copy", req.name).chars().take(200).collect();
        self.create_request(parent_of(id), &req, Some(base_of(id)))
    }

    pub fn remove(&self, id: &str) -> R<()> {
        if id.is_empty() {
            return err("cannot delete the collection root");
        }
        let p = self.abs(id)?;
        if !p.exists() {
            return Ok(());
        }
        if p.is_dir() {
            fs::remove_dir_all(&p)?;
        } else {
            fs::remove_file(&p)?;
        }
        let parent = parent_of(id);
        let s = self.read_settings(parent)?;
        if let Some(o) = s.order {
            let o: Vec<String> = o.into_iter().filter(|n| n != base_of(id)).collect();
            self.write_settings(parent, &s.s, Some(o))?;
        }
        Ok(())
    }

    /// Move an item to another folder (appended at the end).
    pub fn move_to(&self, id: &str, to: &str) -> R<String> {
        let src = self.abs(id)?;
        let dest = self.abs(to)?;
        let base = base_of(id);
        let ext = if base.ends_with(REQ_EXT) { REQ_EXT } else { "" };
        let name = Self::unique_name(&dest, &base[..base.len() - ext.len()], ext);
        if dest == src || dest.starts_with(&src) {
            return err("cannot move a folder into itself");
        }
        fs::rename(&src, dest.join(&name))?;
        let from = parent_of(id);
        let s = self.read_settings(from)?;
        if let Some(o) = s.order {
            let o: Vec<String> = o.into_iter().filter(|n| n != base).collect();
            self.write_settings(from, &s.s, Some(o))?;
        }
        self.append_order(to, &name, None)?;
        Ok(join_id(to, &name))
    }

    /// Settings of every folder from the root down to the item's parent.
    pub fn ancestors(&self, id: &str) -> R<Vec<FolderSettings>> {
        let parts: Vec<&str> = id.split('/').filter(|s| !s.is_empty()).collect();
        let mut chain = vec![self.read_settings("")?.s];
        for i in 1..parts.len() {
            chain.push(self.read_settings(&parts[..i].join("/"))?.s);
        }
        Ok(chain)
    }

    // --- environments ----------------------------------------------------------------------

    pub fn environments(&self) -> Vec<Environment> {
        let Ok(dir) = self.abs(ENV_DIR) else { return vec![] };
        let Ok(rd) = fs::read_dir(&dir) else { return vec![] };
        // Plain files only: a symlinked environment could read from outside the folder.
        let mut files: Vec<String> = rd
            .filter_map(|e| e.ok())
            .filter(|e| e.file_type().map(|t| t.is_file()).unwrap_or(false))
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|n| n.ends_with(".yaml"))
            .collect();
        files.sort();
        files
            .iter()
            .filter_map(|f| Self::read_yaml(&dir.join(f)).ok())
            .filter_map(|v| serde_json::from_value::<Environment>(v).ok())
            .filter(|e| e.check().is_ok())
            .collect()
    }

    /// Writes an environment file. Secret values must already be stripped by the caller.
    pub fn write_environment(&self, env: &Environment, previous: Option<&str>) -> R<()> {
        let dir = self.abs(ENV_DIR)?;
        fs::create_dir_all(&dir)?;
        if let Some(p) = previous.filter(|p| *p != env.name) {
            let _ = self.abs(&format!("{ENV_DIR}/{}.yaml", slugify(p))).map(fs::remove_file);
        }
        let file = self.abs(&format!("{ENV_DIR}/{}.yaml", slugify(&env.name)))?;
        Self::write_yaml(&file, &serde_json::to_value(env).unwrap(), "DevHub environment")
    }

    pub fn delete_environment(&self, name: &str) {
        let _ = self.abs(&format!("{ENV_DIR}/{}.yaml", slugify(name))).map(fs::remove_file);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slugs_and_ids() {
        assert_eq!(slugify("Get Users (v2)!"), "get-users-v2");
        assert_eq!(slugify("ลงทะเบียน ผู้ใช้"), "ลงทะเบ-ยน-ผ-ใช");
        assert_eq!(slugify("***"), "item");
        let s = Store::new("/tmp/x");
        for bad in ["../x.req.yaml", "/etc/passwd", "a/../../b.req.yaml", "..", "a\\b", "C:/x"] {
            assert!(s.abs(bad).is_err(), "{bad}");
        }
        assert_eq!(s.abs("").unwrap(), PathBuf::from("/tmp/x"));
        assert_eq!(s.abs("a/b.req.yaml").unwrap(), PathBuf::from("/tmp/x/a/b.req.yaml"));
    }

    #[cfg(unix)]
    #[test]
    fn never_follows_symlinks_out_of_the_collection() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path().join("col");
        let outside = d.path().join("outside");
        fs::create_dir_all(root.join(ENV_DIR)).unwrap();
        fs::create_dir_all(&outside).unwrap();
        fs::write(outside.join("prod.yaml"), "name: Prod\nvariables: []\n").unwrap();
        std::os::unix::fs::symlink(&outside, root.join("link")).unwrap();
        std::os::unix::fs::symlink(outside.join("prod.yaml"), root.join(ENV_DIR).join("prod.yaml")).unwrap();
        let s = Store::new(&root);
        assert!(s.abs("link").is_err());
        assert!(s.abs("link/x.req.yaml").is_err());
        assert!(s.environments().is_empty(), "a symlinked environment is not read");
        let env = Environment { name: "Prod".into(), variables: vec![] };
        assert!(s.write_environment(&env, None).is_err(), "a symlinked environment is not written through");
        assert_eq!(fs::read_to_string(outside.join("prod.yaml")).unwrap(), "name: Prod\nvariables: []\n");
        s.delete_environment("Prod");
        assert!(outside.join("prod.yaml").exists());
    }
}
