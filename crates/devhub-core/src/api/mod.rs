//! API Collection (Postman replacement): collections as YAML folders on disk, environments with
//! secret values in the keychain, sending with timings, history with credentials masked,
//! cURL and Postman import/export. Routes live under `/http`.

pub mod curl;
pub mod mask;
pub mod openapi;
pub mod model;
pub mod postman;
pub mod resolve;
pub mod scripts;
pub mod send;
pub mod store;
pub mod yaml;

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use rusqlite::{params, OptionalExtension};
use serde::Deserialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use crate::http::{Body as HttpBody, Response};
use crate::Core;
use model::{ApiRequest, Auth, Body, EnvVar, Environment, FolderSettings, SendBody, TreeNode, HISTORY_KEEP, MASK};
use resolve::{build_scope, interpolate, mask_sensitive, prepare, Scope, Vars};
use store::{slugify, Store, COLLECTION_FILE};

const MAX_IMPORT_BYTES: usize = 30 * 1024 * 1024;
const GLOBAL_SCOPE: &str = "global";

pub struct Api {
    data_dir: PathBuf,
    /// Values set by scripts (pm.environment.set …), per scope key: "g", "c:{id}", "e:{id}:{env}".
    /// Memory only, like Postman's "current value": never written to files or the keychain.
    session: Mutex<HashMap<String, BTreeMap<String, String>>>,
}

/// An environment's variables plus its secret values (when loaded).
type EnvLayer = (Vec<EnvVar>, Option<HashMap<String, String>>);

/// Variables loaded for one send.
struct Loaded {
    globals: Vec<EnvVar>,
    gsec: Option<HashMap<String, String>>,
    chain: Vec<FolderSettings>,
    env: Option<EnvLayer>,
    coll_key: Option<String>,
    env_key: Option<String>,
    env_name: Option<String>,
}

/// Script results gathered over one send.
#[derive(Default)]
struct Ran {
    any: bool,
    tests: Vec<scripts::TestResult>,
    logs: Vec<String>,
    errors: Vec<String>,
}

impl Ran {
    fn add(&mut self, tests: Vec<scripts::TestResult>, logs: Vec<String>, errors: Vec<String>) {
        self.tests.extend(tests);
        self.logs.extend(logs);
        self.errors.extend(errors);
    }

    /// Adds `tests`, `logs`, `scriptErrors` (masked) when any script ran.
    fn attach(&self, out: &mut Value, scope: &Scope) {
        if !self.any {
            return;
        }
        let m = |s: &str| mask_sensitive(s, &scope.sensitive);
        let tests: Vec<scripts::TestResult> = self
            .tests
            .iter()
            .map(|t| scripts::TestResult { name: m(&t.name), error: t.error.as_deref().map(m), ..t.clone() })
            .collect();
        out["tests"] = json!(tests);
        out["logs"] = json!(self.logs.iter().map(|l| m(l)).collect::<Vec<_>>());
        out["scriptErrors"] = json!(self.errors.iter().map(|e| m(e)).collect::<Vec<_>>());
    }
}

fn script_request(r: &ApiRequest) -> scripts::RequestIn {
    scripts::RequestIn {
        name: r.name.clone(),
        method: r.method.clone(),
        url: r.url.clone(),
        headers: r.headers.iter().filter(|h| h.enabled && !h.key.is_empty()).map(|h| (h.key.clone(), h.value.clone())).collect(),
        body: serde_json::to_value(&r.body).unwrap_or_default(),
    }
}

#[derive(Debug)]
pub enum ApiError {
    Bad(String),
    NotFound(String),
    Internal(String),
}

type R<T> = Result<T, ApiError>;

impl From<store::StoreError> for ApiError {
    fn from(e: store::StoreError) -> Self {
        Self::Bad(e.0)
    }
}
impl From<rusqlite::Error> for ApiError {
    fn from(e: rusqlite::Error) -> Self {
        Self::Internal(e.to_string())
    }
}
impl From<crate::secrets::SecretError> for ApiError {
    fn from(e: crate::secrets::SecretError) -> Self {
        Self::Internal(format!("keychain: {e}"))
    }
}

fn bad<T>(m: impl Into<String>) -> R<T> {
    Err(ApiError::Bad(m.into()))
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// Keychain entry name for one secret variable. The scope ties it to a collection folder.
fn secret_name(scope: &str, env: &str, key: &str) -> String {
    let h = Sha256::digest(format!("{}\0{key}", slugify(env)).as_bytes());
    format!("api.{scope}.{}", &hex(&h)[..24])
}

fn scope_of(root: &str) -> String {
    hex(&Sha256::digest(root.as_bytes()))[..16].to_string()
}

struct Row {
    id: i64,
    path: String,
    name: String,
    added_at: String,
}

impl Row {
    fn json(&self) -> Value {
        json!({ "id": self.id, "name": self.name, "path": self.path, "addedAt": self.added_at })
    }
}

impl Api {
    pub fn new(data_dir: &Path) -> Self {
        Self { data_dir: data_dir.to_path_buf(), session: Mutex::default() }
    }

    // --- collections ---------------------------------------------------------------------

    fn list(core: &Core) -> R<Value> {
        let c = core.db.conn();
        let mut st = c.prepare("SELECT id, path, name, added_at FROM api_collections ORDER BY name")?;
        let rows = st
            .query_map([], |r| Ok(Row { id: r.get(0)?, path: r.get(1)?, name: r.get(2)?, added_at: r.get(3)? }))?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Value::Array(
            rows.iter()
                .map(|r| {
                    let mut v = r.json();
                    v["managed"] = json!(core.api.managed(&r.path));
                    v
                })
                .collect(),
        ))
    }

    /// Made by DevHub inside its own collections folder (so "delete with files" is allowed).
    /// Folders the user opened from elsewhere (e.g. a repo) are only removed from the list.
    fn managed(&self, path: &str) -> bool {
        let root = dunce::canonicalize(self.data_dir.join("collections"));
        let p = dunce::canonicalize(path);
        matches!((root, p), (Ok(root), Ok(p)) if p != root && p.starts_with(&root))
    }

    /// Removes a collection from the list; with `files`, also its keychain secrets and (only
    /// for DevHub-made collections) its folder, moved to the Trash.
    fn remove_collection(core: &Core, id: i64, files: bool) -> R<Value> {
        let r = Self::row(core, id)?;
        if files {
            if !core.api.managed(&r.path) {
                return bad(crate::i18n::t("This collection is a folder opened from outside DevHub: it can only be removed from the list (its files are left alone)", "collection นี้เป็นโฟลเดอร์ที่เปิดจากภายนอก ลบได้แค่จากรายการ (ไฟล์ไม่ถูกแตะ)"));
            }
            for e in Store::new(&r.path).environments() {
                for v in e.variables.iter().filter(|v| v.secret) {
                    core.secrets.delete(&secret_name(&scope_of(&r.path), &e.name, &v.key))?;
                }
            }
            crate::trash::to_trash(Path::new(&r.path)).map_err(|e| ApiError::Internal(crate::tr!("Could not move to the trash: {e}", "ย้ายไปถังขยะไม่ได้: {e}")))?;
        }
        core.db.conn().execute("DELETE FROM api_collections WHERE id = ?1", [id])?;
        core.api.session.lock().unwrap().retain(|k, _| k != &format!("c:{id}") && !k.starts_with(&format!("e:{id}:")));
        Self::list(core)
    }

    fn row(core: &Core, id: i64) -> R<Row> {
        core.db
            .conn()
            .query_row("SELECT id, path, name, added_at FROM api_collections WHERE id = ?1", [id], |r| {
                Ok(Row { id: r.get(0)?, path: r.get(1)?, name: r.get(2)?, added_at: r.get(3)? })
            })
            .optional()?
            .ok_or_else(|| ApiError::NotFound(format!("collection {id}")))
    }

    fn store(core: &Core, id: i64) -> R<Store> {
        Ok(Store::new(Self::row(core, id)?.path))
    }

    fn register(core: &Core, root: &str, name: &str) -> R<Value> {
        let c = core.db.conn();
        let found = c
            .query_row("SELECT id, path, name, added_at FROM api_collections WHERE path = ?1", [root], |r| {
                Ok(Row { id: r.get(0)?, path: r.get(1)?, name: r.get(2)?, added_at: r.get(3)? })
            })
            .optional()?;
        if let Some(r) = found {
            return Ok(r.json());
        }
        let at = crate::now_iso_ms();
        c.execute("INSERT INTO api_collections (path, name, added_at) VALUES (?1, ?2, ?3)", params![root, name, at])?;
        Ok(Row { id: c.last_insert_rowid(), path: root.into(), name: name.into(), added_at: at }.json())
    }

    /// A new collection folder under the app data folder (or `parent_dir` if given).
    fn create(&self, core: &Core, name: &str, parent_dir: Option<&str>) -> R<Value> {
        let base = match parent_dir {
            Some(p) => {
                let pp = Path::new(p);
                if !pp.is_absolute() || !pp.exists() {
                    return bad(crate::i18n::t("Target folder not found", "ไม่พบโฟลเดอร์ปลายทาง"));
                }
                pp.to_path_buf()
            }
            None => self.data_dir.join("collections"),
        };
        std::fs::create_dir_all(&base).map_err(|e| ApiError::Internal(e.to_string()))?;
        let mut dir = base.join(slugify(name));
        let mut i = 2;
        while dir.exists() {
            dir = base.join(format!("{}-{i}", slugify(name)));
            i += 1;
        }
        Store::new(&dir).init(&FolderSettings::named(name))?;
        let real = dunce::canonicalize(&dir).map_err(|e| ApiError::Internal(e.to_string()))?;
        Self::register(core, &real.to_string_lossy(), name)
    }

    /// Register an existing collection folder (e.g. from a git repo).
    fn open(core: &Core, path: &str) -> R<Value> {
        if !Path::new(path).is_absolute() {
            return bad(crate::i18n::t("Must be a full path", "ต้องเป็น path เต็ม"));
        }
        let real = dunce::canonicalize(path).ok().filter(|p| p.is_dir()).ok_or_else(|| ApiError::Bad(crate::i18n::t("Folder not found", "ไม่พบโฟลเดอร์นี้").into()))?;
        if !real.join(COLLECTION_FILE).exists() {
            return bad(crate::tr!("This folder has no {COLLECTION_FILE}", "โฟลเดอร์นี้ไม่มี {COLLECTION_FILE}"));
        }
        let root = real.to_string_lossy().into_owned();
        let s = Store::new(&real).read_settings("")?;
        Self::register(core, &root, &s.s.name)
    }

    fn tree(core: &Core, id: i64) -> R<Value> {
        let r = Self::row(core, id)?;
        let store = Store::new(&r.path);
        if !Path::new(&r.path).join(COLLECTION_FILE).exists() {
            return Err(ApiError::NotFound(crate::tr!("{COLLECTION_FILE} not found in {}", "ไม่พบ {COLLECTION_FILE} ใน {}", r.path)));
        }
        let settings = store.read_settings("")?.s;
        if settings.name != r.name {
            core.db.conn().execute("UPDATE api_collections SET name = ?1 WHERE id = ?2", params![settings.name, id])?;
        }
        let scope = scope_of(&r.path);
        let environments = store
            .environments()
            .into_iter()
            .map(|e| Ok(Environment { variables: public_vars(core, &scope, &e.name, &e.variables)?, name: e.name }))
            .collect::<R<Vec<_>>>()?;
        Ok(json!({
            "id": id,
            "name": settings.name,
            "path": r.path,
            "settings": settings,
            "children": store.tree("")?,
            "environments": environments,
        }))
    }

    // --- environments & globals ----------------------------------------------------------

    fn save_environment(core: &Core, id: i64, env: &Environment, previous: Option<&str>) -> R<()> {
        let r = Self::row(core, id)?;
        let store = Store::new(&r.path);
        let before_name = previous.unwrap_or(&env.name);
        let before = store.environments().into_iter().find(|e| e.name == before_name).map(|e| e.variables).unwrap_or_default();
        let vars = store_secrets(core, &scope_of(&r.path), &env.name, &env.variables, &before, before_name)?;
        store.write_environment(&Environment { name: env.name.clone(), variables: vars }, previous)?;
        Ok(())
    }

    fn delete_environment(core: &Core, id: i64, name: &str) -> R<()> {
        let r = Self::row(core, id)?;
        let store = Store::new(&r.path);
        if let Some(env) = store.environments().into_iter().find(|e| e.name == name) {
            for v in env.variables.iter().filter(|v| v.secret) {
                core.secrets.delete(&secret_name(&scope_of(&r.path), name, &v.key))?;
            }
        }
        store.delete_environment(name);
        Ok(())
    }

    fn globals_file(&self) -> PathBuf {
        self.data_dir.join("globals.yaml")
    }

    fn read_globals(&self) -> Vec<EnvVar> {
        let Ok(text) = std::fs::read_to_string(self.globals_file()) else { return vec![] };
        let Ok(v) = yaml::parse(&text) else { return vec![] };
        #[derive(Deserialize)]
        struct G {
            #[serde(default)]
            variables: Vec<EnvVar>,
        }
        let v = if v.is_null() { json!({}) } else { v };
        serde_json::from_value::<G>(v).ok().filter(|g| g.variables.iter().all(|x| x.check().is_ok())).map(|g| g.variables).unwrap_or_default()
    }

    fn globals(&self, core: &Core) -> R<Vec<EnvVar>> {
        public_vars(core, GLOBAL_SCOPE, "globals", &self.read_globals())
    }

    fn save_globals(&self, core: &Core, vars: &[EnvVar]) -> R<()> {
        let clean = store_secrets(core, GLOBAL_SCOPE, "globals", vars, &self.read_globals(), "globals")?;
        std::fs::create_dir_all(&self.data_dir).map_err(|e| ApiError::Internal(e.to_string()))?;
        let text = format!(
            "# DevHub global variables (secret values are in the OS keychain)\n{}",
            yaml::stringify(&json!({ "variables": clean }))
        );
        std::fs::write(self.globals_file(), text).map_err(|e| ApiError::Internal(e.to_string()))
    }

    // --- import / export -----------------------------------------------------------------

    /// Writes imported nodes; each folder's order is written once (an import of thousands of
    /// requests stays linear).
    fn write_nodes(store: &Store, parent: &str, nodes: &[postman::Node]) -> R<()> {
        let mut names = Vec::with_capacity(nodes.len());
        for n in nodes {
            match n {
                postman::Node::Request { request } => names.push(store.new_request_file(parent, request)?),
                postman::Node::Folder { settings, children } => {
                    let name = store.new_folder_dir(parent, settings)?;
                    let id = if parent.is_empty() { name.clone() } else { format!("{parent}/{name}") };
                    Self::write_nodes(store, &id, children)?;
                    names.push(name);
                }
            }
        }
        if !names.is_empty() {
            store.append_orders(parent, &names)?;
        }
        Ok(())
    }

    fn import_postman(&self, core: &Core, json: &Value, envs: &[Value]) -> R<Value> {
        let mut res = postman::import_collection(json).map_err(|e| ApiError::Bad(e.0))?;
        let created = self.create(core, &res.settings.name, None)?;
        let id = created["id"].as_i64().unwrap_or(0);
        let store = Self::store(core, id)?;
        store.write_settings("", &res.settings, None)?;
        Self::write_nodes(&store, "", &res.children)?;
        for e in envs {
            if let Err(err) = Self::import_environment(core, id, e) {
                res.warnings.push(match err {
                    ApiError::Bad(m) | ApiError::NotFound(m) | ApiError::Internal(m) => m,
                });
            }
        }
        Ok(json!({ "collection": created, "warnings": res.warnings }))
    }

    fn import_environment(core: &Core, id: i64, json: &Value) -> R<()> {
        let (mut env, secrets) = postman::import_environment(json).map_err(|e| ApiError::Bad(e.0))?;
        for v in env.variables.iter_mut().filter(|v| v.secret) {
            v.value = secrets.get(&v.key).cloned().unwrap_or_default();
        }
        Self::save_environment(core, id, &env, None)
    }

    fn export_nodes(store: &Store, nodes: &[TreeNode]) -> R<Vec<postman::Node>> {
        nodes
            .iter()
            .map(|n| {
                Ok(match n {
                    TreeNode::Request { id, .. } => postman::Node::Request { request: store.read_request(id)? },
                    TreeNode::Folder { id, children, .. } => {
                        postman::Node::Folder { settings: store.read_settings(id)?.s, children: Self::export_nodes(store, children)? }
                    }
                })
            })
            .collect()
    }

    fn export_postman(core: &Core, id: i64) -> R<Value> {
        let store = Self::store(core, id)?;
        let settings = store.read_settings("")?.s;
        let nodes = Self::export_nodes(&store, &store.tree("")?)?;
        Ok(postman::export_collection(&settings, &nodes))
    }

    fn export_environment(core: &Core, id: i64, name: &str) -> R<Value> {
        let env = Self::store(core, id)?
            .environments()
            .into_iter()
            .find(|e| e.name == name)
            .ok_or_else(|| ApiError::NotFound(format!("environment {name}")))?;
        Ok(postman::export_environment(&env))
    }

    // --- sending -------------------------------------------------------------------------

    /// Everything in scope for a request: file-defined variables (secret values loaded only when
    /// `with_secrets`) plus the session values earlier scripts set.
    fn load(&self, core: &Core, b: &SendBody, with_secrets: bool) -> R<Loaded> {
        let globals = self.read_globals();
        let gsec = if with_secrets { Some(secret_values(core, GLOBAL_SCOPE, "globals", &globals)?) } else { None };
        let mut l = Loaded { globals, gsec, chain: vec![], env: None, coll_key: None, env_key: None, env_name: None };
        if let Some(cid) = b.collection_id {
            let r = Self::row(core, cid)?;
            let store = Store::new(&r.path);
            l.chain = match b.request_id.as_deref().filter(|x| !x.is_empty()) {
                Some(rid) => store.ancestors(rid)?,
                None => vec![store.read_settings("")?.s],
            };
            l.coll_key = Some(format!("c:{cid}"));
            if let Some(name) = b.environment.as_deref().filter(|x| !x.is_empty()) {
                if let Some(env) = store.environments().into_iter().find(|e| e.name == name) {
                    let sec = if with_secrets { Some(secret_values(core, &scope_of(&r.path), &env.name, &env.variables)?) } else { None };
                    l.env_key = Some(format!("e:{cid}:{}", env.name));
                    l.env_name = Some(env.name.clone());
                    l.env = Some((env.variables, sec));
                }
            }
        }
        Ok(l)
    }

    fn session_map(&self, key: Option<&str>) -> BTreeMap<String, String> {
        key.and_then(|k| self.session.lock().unwrap().get(k).cloned()).unwrap_or_default()
    }

    /// Variable scope; `with_session` adds what scripts set earlier (kept in memory only).
    fn scope(&self, l: &Loaded, with_session: bool) -> Scope {
        let kv = |m: BTreeMap<String, String>| m.into_iter().map(|(k, v)| model::Kv::new(k, v)).collect::<Vec<_>>();
        let (gs, cs, es) = if with_session {
            (kv(self.session_map(Some("g"))), kv(self.session_map(l.coll_key.as_deref())), kv(self.session_map(l.env_key.as_deref())))
        } else {
            (vec![], vec![], vec![])
        };
        let mut layers = vec![Vars::Env(&l.globals, l.gsec.as_ref()), Vars::Plain(&gs)];
        for f in &l.chain {
            layers.push(Vars::Plain(&f.variables));
        }
        layers.push(Vars::Plain(&cs));
        if let Some((vars, sec)) = &l.env {
            layers.push(Vars::Env(vars, sec.as_ref()));
        }
        layers.push(Vars::Plain(&es));
        let mut scope = build_scope(&layers);
        for v in gs.iter().chain(&cs).chain(&es) {
            if mask::sensitive_key(&v.key) && model::js_len(&v.value) >= 4 {
                scope.sensitive.insert(v.value.clone());
            }
        }
        scope
    }

    /// What scripts see through pm.environment / pm.collectionVariables / pm.globals.
    fn vars_in(&self, l: &Loaded) -> scripts::VarsIn {
        let mut v = scripts::VarsIn { environment_name: l.env_name.clone(), ..Default::default() };
        let plain_or_secret = |vars: &[EnvVar], sec: Option<&HashMap<String, String>>, into: &mut BTreeMap<String, String>| {
            for x in vars.iter().filter(|x| x.enabled && !x.key.is_empty()) {
                let val = if x.secret { sec.and_then(|s| s.get(&x.key).cloned()) } else { Some(x.value.clone()) };
                if let Some(val) = val {
                    into.insert(x.key.clone(), val);
                }
            }
        };
        plain_or_secret(&l.globals, l.gsec.as_ref(), &mut v.globals);
        v.globals.extend(self.session_map(Some("g")));
        for f in &l.chain {
            for x in f.variables.iter().filter(|x| x.enabled && !x.key.is_empty()) {
                v.collection.insert(x.key.clone(), x.value.clone());
            }
        }
        v.collection.extend(self.session_map(l.coll_key.as_deref()));
        if let Some((vars, sec)) = &l.env {
            plain_or_secret(vars, sec.as_ref(), &mut v.environment);
        }
        v.environment.extend(self.session_map(l.env_key.as_deref()));
        v
    }

    /// Keep what scripts set, in memory only: never written to collection files or the keychain.
    fn apply_changes(&self, l: &Loaded, c: &scripts::VarChanges) {
        let mut s = self.session.lock().unwrap();
        for (key, changes) in [(Some("g"), &c.globals), (l.coll_key.as_deref(), &c.collection), (l.env_key.as_deref(), &c.environment)] {
            let Some(key) = key else { continue };
            let m = s.entry(key.to_string()).or_default();
            for (k, v) in changes {
                match v {
                    Some(v) if m.len() < 500 || m.contains_key(k) => {
                        m.insert(model::js_take(k, 200), model::js_take(v, 100_000));
                    }
                    Some(_) => {}
                    None => {
                        m.remove(k);
                    }
                }
            }
        }
    }

    fn scripts_for(l: &Loaded, req: &ApiRequest, pick: fn(&model::Scripts) -> Option<&String>) -> Vec<scripts::Script> {
        let mut out = vec![];
        for (i, f) in l.chain.iter().enumerate() {
            if let Some(code) = pick(&f.scripts).filter(|c| !c.trim().is_empty()) {
                let at = if i == 0 { "collection".to_string() } else { format!("folder {}", f.name) };
                out.push(scripts::Script { at, code: code.clone() });
            }
        }
        if let Some(code) = pick(&req.scripts).filter(|c| !c.trim().is_empty()) {
            out.push(scripts::Script { at: "request".into(), code: code.clone() });
        }
        out
    }

    fn record(core: &Core, b: &SendBody, scope: &Scope, status: Option<u16>, error: Option<&str>, time_ms: Option<f64>, size: Option<usize>) -> R<i64> {
        let masked = mask::mask_request(&b.request, &scope.sensitive);
        let c = core.db.conn();
        c.execute(
            "INSERT INTO http_history (at, method, url, request, status, error, time_ms, size, collection_id, request_id)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
            params![
                crate::now_iso_ms(),
                b.request.method,
                mask::mask_url(&b.request.url, &scope.sensitive),
                serde_json::to_string(&masked).unwrap_or_default(),
                status,
                error.map(|e| mask_sensitive(e, &scope.sensitive)),
                time_ms.map(|t| t.round() as i64),
                size.map(|s| s as i64),
                b.collection_id,
                b.request_id,
            ],
        )?;
        let id = c.last_insert_rowid();
        // Keep the newest N entries.
        let cut: Option<i64> = c
            .query_row("SELECT id FROM http_history ORDER BY id DESC LIMIT 1 OFFSET ?1", [HISTORY_KEEP], |r| r.get(0))
            .optional()?;
        if let Some(cut) = cut {
            c.execute("DELETE FROM http_history WHERE id < ?1", [cut + 1])?;
        }
        Ok(id)
    }

    pub async fn send(&self, core: &Core, b: SendBody) -> R<Value> {
        let l = self.load(core, &b, true)?;
        let mut scope = self.scope(&l, true);
        let mut request = b.request.clone();
        let mut ran = Ran::default();

        // Pre-request scripts: collection → folders → request, in the sandbox.
        let pre = Self::scripts_for(&l, &request, |s| s.pre_request.as_ref());
        let mut local = scripts::Changes::new();
        if !pre.is_empty() {
            ran.any = true;
            let o = scripts::run(scripts::Input {
                event: "prerequest",
                scripts: pre,
                vars: self.vars_in(&l),
                request: script_request(&request),
                response: None,
            })
            .await;
            self.apply_changes(&l, &o.changes);
            if let Some(h) = o.headers {
                request.headers = h.into_iter().map(|(k, v)| model::Kv::new(k, v)).collect();
            }
            local = o.changes.local;
            ran.add(o.tests, o.logs, o.errors);
            scope = self.scope(&l, true);
            for (k, v) in &local {
                match v {
                    Some(v) => {
                        scope.values.insert(k.clone(), v.clone());
                        if mask::sensitive_key(k) && model::js_len(v) >= 4 {
                            scope.sensitive.insert(v.clone());
                        }
                    }
                    None => {
                        scope.values.remove(k);
                    }
                }
            }
            if !ran.errors.is_empty() {
                let msg = crate::tr!("Pre-request script error: {}", "pre-request script ผิดพลาด: {}", ran.errors[0]);
                let hid = Self::record(core, &b, &scope, None, Some(&msg), None, None)?;
                let mut out = json!({ "ok": false, "error": mask_sensitive(&msg, &scope.sensitive), "historyId": hid });
                ran.attach(&mut out, &scope);
                return Ok(out);
            }
        }

        let prepared = match prepare(&request, &l.chain, &mut scope) {
            Ok(p) => p,
            Err(e) => {
                let hid = Self::record(core, &b, &scope, None, Some(&e.0), None, None)?;
                let mut out = json!({ "ok": false, "error": e.0, "historyId": hid });
                ran.attach(&mut out, &scope);
                return Ok(out);
            }
        };

        // Scripts may change headers and variables but never where the request goes: values set by
        // a script (now or by an earlier request) must not move it, with its credentials, to
        // another origin than the collection files say.
        let scripted = !local.is_empty()
            || [Some("g"), l.coll_key.as_deref(), l.env_key.as_deref()].iter().any(|k| !self.session_map(*k).is_empty());
        if scripted {
            let mut base = self.scope(&l, false);
            let want = prepare(&b.request, &l.chain, &mut base).ok().map(|p| p.url.origin().ascii_serialization());
            let got = prepared.url.origin().ascii_serialization();
            if want.as_deref() != Some(got.as_str()) {
                let msg = crate::tr!("Not sent: variables set by a script changed the destination to {got} (scripts cannot change where a request goes)", "ไม่ส่ง: ตัวแปรที่ script ตั้งไว้ทำให้ปลายทางเปลี่ยนเป็น {got} (script เปลี่ยนปลายทางของ request ไม่ได้)");
                let hid = Self::record(core, &b, &scope, None, Some(&msg), None, None)?;
                let mut out = json!({ "ok": false, "error": mask_sensitive(&msg, &scope.sensitive), "code": "SCRIPT_ORIGIN", "historyId": hid });
                ran.attach(&mut out, &scope);
                return Ok(out);
            }
        }

        match send::send(prepared).await {
            Ok(res) => {
                let content_type = res.headers.iter().find(|(k, _)| k.eq_ignore_ascii_case("content-type")).map(|(_, v)| v.clone()).unwrap_or_default();
                let text = send::as_text(&res.body, &content_type);

                // Test scripts see the real response; their results are masked like the rest.
                let post = Self::scripts_for(&l, &request, |s| s.test.as_ref());
                if !post.is_empty() {
                    ran.any = true;
                    let o = scripts::run(scripts::Input {
                        event: "test",
                        scripts: post,
                        vars: self.vars_in(&l),
                        request: script_request(&request),
                        response: Some(scripts::ResponseIn {
                            code: res.status,
                            status: res.status_text.clone(),
                            headers: res.headers.clone(),
                            text: text.clone(),
                            response_time: res.timing.total,
                            size: res.body.len(),
                        }),
                    })
                    .await;
                    self.apply_changes(&l, &o.changes);
                    ran.add(o.tests, o.logs, o.errors);
                }

                let m = |s: &str| mask_sensitive(s, &scope.sensitive);
                let hid = Self::record(core, &b, &scope, Some(res.status), None, Some(res.timing.total), Some(res.body.len()))?;
                let cookies: Vec<model::Cookie> = send::parse_set_cookie(&res.headers)
                    .into_iter()
                    .map(|mut c| {
                        c.value = m(&c.value);
                        c
                    })
                    .collect();
                use base64::Engine;
                let mut out = json!({
                    "ok": true,
                    "status": res.status,
                    "statusText": res.status_text,
                    "url": m(&res.url),
                    "redirects": res.redirects,
                    "headers": res.headers.iter().map(|(k, v)| json!([k, m(v)])).collect::<Vec<_>>(),
                    "cookies": cookies,
                    "contentType": content_type,
                    "size": res.body.len(),
                    "text": text.as_deref().map(m),
                    "base64": if text.is_none() { Some(base64::engine::general_purpose::STANDARD.encode(&res.body)) } else { None },
                    "truncated": res.truncated,
                    "timing": res.timing,
                    "historyId": hid,
                });
                ran.attach(&mut out, &scope);
                Ok(out)
            }
            Err(e) => {
                let msg = match &e.code {
                    Some(c) if !e.message.contains(c.as_str()) => format!("{} ({c})", e.message),
                    _ => e.message.clone(),
                };
                let hid = Self::record(core, &b, &scope, None, Some(&msg), e.timing.map(|t| t.total), None)?;
                let mut out = json!({ "ok": false, "error": mask_sensitive(&msg, &scope.sensitive), "historyId": hid });
                if let Some(c) = &e.code {
                    out["code"] = json!(c);
                }
                if let Some(t) = e.timing {
                    out["timing"] = json!(t);
                }
                ran.attach(&mut out, &scope);
                Ok(out)
            }
        }
    }

    /// cURL for the request. Secrets stay as `{{name}}`, so the command is safe to paste anywhere.
    fn curl(&self, core: &Core, b: &SendBody) -> R<String> {
        let l = self.load(core, b, false)?;
        let (mut scope, chain) = (self.scope(&l, false), l.chain.clone());
        let req = &b.request;
        // Auth values that are literal text (not secret variables) are the user's own input and are shown.
        let no_body = ApiRequest { body: Body::None, ..req.clone() };
        let p = prepare(&no_body, &chain, &mut scope).map_err(|e| ApiError::Bad(e.0))?;
        let mut headers: Vec<(String, String)> =
            p.headers.into_iter().filter(|(k, _)| !["user-agent", "accept-encoding"].contains(&k.to_lowercase().as_str())).collect();
        let has_ct = |h: &[(String, String)]| h.iter().any(|(k, _)| k.eq_ignore_ascii_case("content-type"));
        match &req.body {
            Body::Json { .. } if !has_ct(&headers) => headers.push(("Content-Type".into(), "application/json".into())),
            Body::Raw { content_type, .. } if !has_ct(&headers) => {
                headers.push(("Content-Type".into(), content_type.clone().filter(|c| !c.is_empty()).unwrap_or_else(|| "text/plain".into())))
            }
            _ => {}
        }
        let url = p.url.to_string().replace("%7B%7B", "{{").replace("%7b%7b", "{{").replace("%7D%7D", "}}").replace("%7d%7d", "}}");
        Ok(curl::to_curl(&p.method, &url, &headers, &req.body, |s| interpolate(s, &scope)))
    }

    // --- history -------------------------------------------------------------------------

    fn history_row(r: &rusqlite::Row) -> rusqlite::Result<(Value, String)> {
        let entry = json!({
            "id": r.get::<_, i64>(0)?,
            "at": r.get::<_, String>(1)?,
            "method": r.get::<_, String>(2)?,
            "url": r.get::<_, String>(3)?,
            "status": r.get::<_, Option<i64>>(5)?,
            "error": r.get::<_, Option<String>>(6)?,
            "timeMs": r.get::<_, Option<i64>>(7)?,
            "size": r.get::<_, Option<i64>>(8)?,
            "collectionId": r.get::<_, Option<i64>>(9)?,
            "requestId": r.get::<_, Option<String>>(10)?,
        });
        Ok((entry, r.get(4)?))
    }

    fn history(core: &Core, limit: i64) -> R<Value> {
        let c = core.db.conn();
        let mut st = c.prepare(
            "SELECT id, at, method, url, request, status, error, time_ms, size, collection_id, request_id FROM http_history ORDER BY id DESC LIMIT ?1",
        )?;
        let rows = st.query_map([limit.clamp(1, 1000)], Self::history_row)?.collect::<Result<Vec<_>, _>>()?;
        Ok(Value::Array(rows.into_iter().map(|(e, _)| e).collect()))
    }

    fn history_item(core: &Core, id: i64) -> R<Value> {
        let c = core.db.conn();
        let (mut entry, req) = c
            .query_row(
                "SELECT id, at, method, url, request, status, error, time_ms, size, collection_id, request_id FROM http_history WHERE id = ?1",
                [id],
                Self::history_row,
            )
            .optional()?
            .ok_or_else(|| ApiError::NotFound(format!("history {id}")))?;
        let parsed = serde_json::from_str::<Value>(&req).ok().and_then(|v| ApiRequest::parse(v).ok()).ok_or_else(|| ApiError::Internal("bad history row".into()))?;
        entry["request"] = serde_json::to_value(parsed).unwrap_or_default();
        Ok(entry)
    }
}

/// What the UI may see: secret values replaced by '' plus whether the keychain has one.
fn public_vars(core: &Core, scope: &str, env: &str, vars: &[EnvVar]) -> R<Vec<EnvVar>> {
    vars.iter()
        .map(|v| {
            Ok(if v.secret {
                EnvVar { value: String::new(), is_set: Some(core.secrets.has(&secret_name(scope, env, &v.key))?), ..v.clone() }
            } else {
                v.clone()
            })
        })
        .collect()
}

/// Move secret values into the keychain; return the variables to write to disk (no secret values).
fn store_secrets(core: &Core, scope: &str, env: &str, vars: &[EnvVar], before: &[EnvVar], before_env: &str) -> R<Vec<EnvVar>> {
    let given = |v: &EnvVar| !v.value.is_empty() && v.value != MASK;
    for v in vars {
        let name = secret_name(scope, env, &v.key);
        if v.secret && given(v) {
            core.secrets.set(&name, &v.value)?;
        }
        if v.secret && before_env != env {
            if let Some(old) = core.secrets.get(&secret_name(scope, before_env, &v.key))? {
                if !given(v) {
                    core.secrets.set(&name, &old)?;
                }
            }
        }
    }
    // Secrets that were removed, renamed or turned into plain variables.
    for b in before.iter().filter(|x| x.secret) {
        let still = vars.iter().any(|v| v.secret && v.key == b.key);
        if !still || before_env != env {
            core.secrets.delete(&secret_name(scope, before_env, &b.key))?;
        }
    }
    Ok(vars
        .iter()
        .map(|v| EnvVar { value: if v.secret { String::new() } else { v.value.clone() }, is_set: None, ..v.clone() })
        .collect())
}

fn secret_values(core: &Core, scope: &str, env: &str, vars: &[EnvVar]) -> R<HashMap<String, String>> {
    let mut m = HashMap::new();
    for v in vars.iter().filter(|v| v.secret && v.enabled) {
        if let Some(s) = core.secrets.get(&secret_name(scope, env, &v.key))? {
            m.insert(v.key.clone(), s);
        }
    }
    Ok(m)
}

// --- routes --------------------------------------------------------------------------------

fn body_json(body: &HttpBody) -> R<Value> {
    match body {
        HttpBody::Json(v) => {
            if serde_json::to_vec(v).map(|b| b.len()).unwrap_or(0) > MAX_IMPORT_BYTES {
                return bad(crate::i18n::t("File is too large", "ไฟล์ใหญ่เกินไป"));
            }
            Ok(v.clone())
        }
        _ => bad("invalid body"),
    }
}

fn parse<T: serde::de::DeserializeOwned>(body: &HttpBody) -> R<T> {
    serde_json::from_value(body_json(body)?).map_err(|e| ApiError::Bad(model::short(e)))
}

fn send_body(body: &HttpBody) -> R<SendBody> {
    let b: SendBody = parse(body)?;
    b.request.check().map_err(ApiError::Bad)?;
    Ok(b)
}

/// Largest OpenAPI document downloaded.
const MAX_SPEC: usize = 20 * 1024 * 1024;

/// Downloads an OpenAPI document (http/https only, ≤ 20 MB, 30 s). The user typed the URL.
async fn fetch_spec(u: &str) -> R<String> {
    let parsed = url::Url::parse(u).map_err(|_| ApiError::Bad(crate::i18n::t("Invalid URL", "URL ไม่ถูกต้อง").into()))?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return bad(crate::i18n::t("The URL must be http or https", "URL ต้องเป็น http หรือ https"));
    }
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(30))
        .redirect(reqwest::redirect::Policy::limited(5))
        .build()
        .map_err(|e| ApiError::Internal(e.to_string()))?;
    let mut res = client
        .get(parsed)
        .header("accept", "application/json, application/yaml;q=0.9, */*;q=0.5")
        .send()
        .await
        .map_err(|e| ApiError::Bad(crate::tr!("Could not download the OpenAPI file: {}", "ดาวน์โหลด OpenAPI ไม่ได้: {}", e.without_url())))?;
    if !res.status().is_success() {
        return bad(crate::tr!("Could not download the OpenAPI file: HTTP {}", "ดาวน์โหลด OpenAPI ไม่ได้: HTTP {}", res.status().as_u16()));
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = res.chunk().await.map_err(|e| ApiError::Bad(crate::tr!("Could not download the OpenAPI file: {}", "ดาวน์โหลด OpenAPI ไม่ได้: {}", e.without_url())))? {
        bytes.extend_from_slice(&chunk);
        if bytes.len() > MAX_SPEC {
            return bad(crate::i18n::t("The OpenAPI file is larger than 20 MB", "ไฟล์ OpenAPI ใหญ่เกิน 20 MB"));
        }
    }
    String::from_utf8(bytes).map_err(|_| ApiError::Bad(crate::i18n::t("The OpenAPI file is not UTF-8 text", "ไฟล์ OpenAPI ไม่ใช่ข้อความ UTF-8").into()))
}

/// JSON, else YAML.
fn parse_spec(text: &str) -> R<Value> {
    if text.len() > MAX_SPEC {
        return bad(crate::i18n::t("The OpenAPI file is larger than 20 MB", "ไฟล์ OpenAPI ใหญ่เกิน 20 MB"));
    }
    serde_json::from_str(text)
        .or_else(|_| serde_yaml::from_str::<Value>(text))
        .map_err(|_| ApiError::Bad(crate::i18n::t("Could not read the OpenAPI file (must be JSON or YAML) — for a Swagger UI page URL, use /api-json instead", "อ่านไฟล์ OpenAPI ไม่ได้ (ต้องเป็น JSON หรือ YAML) — ถ้าใส่ URL ของหน้า Swagger UI ให้ใช้ /api-json แทน").into()))
}

fn trimmed_name(n: &str, max: usize) -> R<String> {
    let t = n.trim();
    if t.is_empty() || model::js_len(t) > max {
        return bad(format!("name: 1–{max} characters"));
    }
    Ok(t.to_string())
}

pub async fn route(core: &Arc<Core>, method: &str, path: &str, q: &str, body: &HttpBody) -> Option<Response> {
    let rest = path.strip_prefix("/http/")?;
    let query = crate::route::query(q);
    let item = query.get("item").cloned().unwrap_or_default();
    let api = &core.api;
    let ok = || json!({ "ok": true });
    let parts: Vec<&str> = rest.split('/').collect();
    let res: R<Value> = async {
        match (method, parts.as_slice()) {
            ("GET", ["collections"]) => Api::list(core),
            ("POST", ["collections"]) => {
                #[derive(Deserialize)]
                struct B {
                    name: String,
                    dir: Option<String>,
                }
                let b: B = parse(body)?;
                api.create(core, &trimmed_name(&b.name, 200)?, b.dir.as_deref())
            }
            ("POST", ["collections", "open"]) => {
                #[derive(Deserialize)]
                struct B {
                    path: String,
                }
                let b: B = parse(body)?;
                if b.path.is_empty() {
                    return bad("path: required");
                }
                Api::open(core, &b.path)
            }
            ("GET", ["history"]) => {
                let limit = query.get("limit").and_then(|l| l.parse::<f64>().ok()).filter(|l| *l != 0.0 && l.is_finite()).unwrap_or(200.0);
                Api::history(core, limit as i64)
            }
            ("DELETE", ["history"]) => {
                core.db.conn().execute("DELETE FROM http_history", [])?;
                Ok(ok())
            }
            ("GET", ["history", hid]) => Api::history_item(core, hid.parse().map_err(|_| ApiError::NotFound("history".into()))?),
            ("GET", ["globals"]) => Ok(json!({ "variables": api.globals(core)? })),
            ("PUT", ["globals"]) => {
                #[derive(Deserialize)]
                struct B {
                    variables: Vec<EnvVar>,
                }
                let b: B = parse(body)?;
                b.variables.iter().try_for_each(EnvVar::check).map_err(ApiError::Bad)?;
                api.save_globals(core, &b.variables)?;
                Ok(json!({ "variables": api.globals(core)? }))
            }
            ("POST", ["import", "postman"]) => {
                let b = body_json(body)?;
                let envs = match b.get("environments") {
                    None | Some(Value::Null) => vec![],
                    Some(Value::Array(a)) => a.clone(),
                    Some(_) => return bad("environments: expected array"),
                };
                api.import_postman(core, b.get("collection").unwrap_or(&Value::Null), &envs)
            }
            ("POST", ["import", "openapi"]) => {
                #[derive(Deserialize)]
                struct B {
                    url: Option<String>,
                    text: Option<String>,
                    name: Option<String>,
                }
                let b: B = parse(body)?;
                let url = b.url.as_deref().map(str::trim).filter(|u| !u.is_empty());
                let text = match (url, b.text) {
                    (Some(u), _) => fetch_spec(u).await?,
                    (None, Some(t)) if !t.trim().is_empty() => t,
                    _ => return bad(crate::i18n::t("Enter an OpenAPI URL (e.g. https://host/api-json) or pick a file", "ใส่ URL ของ OpenAPI (เช่น https://host/api-json) หรือเลือกไฟล์")),
                };
                let spec = parse_spec(&text)?;
                let c = openapi::convert(&spec, url, b.name.as_deref()).map_err(ApiError::Bad)?;
                let mut r = api.import_postman(core, &c.collection, &[c.environment])?;
                r["operations"] = json!(c.operations);
                Ok(r)
            }
            ("POST", ["import", "curl"]) => {
                #[derive(Deserialize)]
                struct B {
                    curl: String,
                }
                let b: B = parse(body)?;
                if b.curl.is_empty() || model::js_len(&b.curl) > 200_000 {
                    return bad("curl: 1–200000 characters");
                }
                let r = curl::parse_curl(&b.curl).map_err(|e| ApiError::Bad(e.0))?;
                Ok(serde_json::to_value(r).unwrap_or_default())
            }
            ("POST", ["send"]) => api.send(core, send_body(body)?).await,
            ("POST", ["curl"]) => Ok(json!({ "curl": api.curl(core, &send_body(body)?)? })),
            (_, ["collections", id, tail @ ..]) => {
                let id: i64 = id.parse().map_err(|_| ApiError::NotFound("collection".into()))?;
                collection_route(core, id, method, tail, &item, &query, body).await
            }
            _ => Err(ApiError::NotFound(String::new())),
        }
    }
    .await;
    Some(match res {
        Ok(v) => Response::json(200, v),
        Err(ApiError::NotFound(m)) if m.is_empty() => Response::error(404, "not_found"),
        Err(ApiError::NotFound(m)) => Response::json(404, json!({ "error": "not_found", "message": m })),
        Err(ApiError::Bad(m)) => Response::json(400, json!({ "error": "bad_request", "message": m })),
        Err(ApiError::Internal(m)) => {
            eprintln!("api: {m}");
            Response::json(500, json!({ "error": "internal", "message": m }))
        }
    })
}

async fn collection_route(
    core: &Arc<Core>,
    id: i64,
    method: &str,
    tail: &[&str],
    item: &str,
    query: &HashMap<String, String>,
    body: &HttpBody,
) -> R<Value> {
    let ok = || Ok(json!({ "ok": true }));
    match (method, tail) {
        ("GET", []) => Api::tree(core, id),
        ("DELETE", []) => Api::remove_collection(core, id, query.get("files").is_some_and(|v| v == "1")),
        ("GET", ["folder"]) => Ok(serde_json::to_value(Api::store(core, id)?.read_settings(item)?.s).unwrap_or_default()),
        ("PUT", ["folder"]) => {
            let s: FolderSettings = parse(body)?;
            s.check().map_err(ApiError::Bad)?;
            Api::store(core, id)?.write_settings(item, &s, None)?;
            ok()
        }
        ("POST", ["folders"]) => {
            #[derive(Deserialize)]
            struct B {
                #[serde(default)]
                parent: String,
                name: String,
            }
            let b: B = parse(body)?;
            let s = FolderSettings { auth: Auth::Inherit, ..FolderSettings::named(&trimmed_name(&b.name, 200)?) };
            Ok(json!({ "id": Api::store(core, id)?.create_folder(&b.parent, &s)? }))
        }
        ("GET", ["request"]) => Ok(serde_json::to_value(Api::store(core, id)?.read_request(item)?).unwrap_or_default()),
        ("PUT", ["request"]) => {
            let r = ApiRequest::parse(body_json(body)?).map_err(ApiError::Bad)?;
            Api::store(core, id)?.write_request(item, &r)?;
            ok()
        }
        ("POST", ["requests"]) => {
            let b = body_json(body)?;
            let parent = b.get("parent").and_then(Value::as_str).unwrap_or("").to_string();
            let r = ApiRequest::parse(b.get("request").cloned().unwrap_or(Value::Null)).map_err(ApiError::Bad)?;
            Ok(json!({ "id": Api::store(core, id)?.create_request(&parent, &r, None)? }))
        }
        ("POST", ["duplicate"]) => Ok(json!({ "id": Api::store(core, id)?.duplicate(item)? })),
        ("POST", ["move"]) => {
            #[derive(Deserialize)]
            struct B {
                to: String,
            }
            let b: B = parse(body)?;
            Ok(json!({ "id": Api::store(core, id)?.move_to(item, &b.to)? }))
        }
        ("DELETE", ["item"]) => {
            Api::store(core, id)?.remove(item)?;
            ok()
        }
        ("PUT", ["environments"]) => {
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct B {
                env: Environment,
                previous_name: Option<String>,
            }
            let b: B = parse(body)?;
            b.env.check().map_err(ApiError::Bad)?;
            Api::save_environment(core, id, &b.env, b.previous_name.as_deref())?;
            Api::tree(core, id)
        }
        ("DELETE", ["environments", name]) => {
            let name = crate::route::matches("/:n", &format!("/{name}")).map(|m| m["n"].clone()).unwrap_or_default();
            Api::delete_environment(core, id, &name)?;
            Api::tree(core, id)
        }
        ("POST", ["import", "environment"]) => {
            let b = body_json(body)?;
            Api::import_environment(core, id, b.get("environment").unwrap_or(&Value::Null))?;
            Api::tree(core, id)
        }
        ("GET", ["export", "postman"]) => Api::export_postman(core, id),
        ("GET", ["export", "environment"]) => Api::export_environment(core, id, query.get("name").map(String::as_str).unwrap_or("")),
        _ => Err(ApiError::NotFound(String::new())),
    }
}

/// For tests: every file in a collection folder, to prove no secret reaches disk.
pub fn files_text(core: &Core, id: i64) -> String {
    fn walk(d: &Path, out: &mut String) {
        let Ok(rd) = std::fs::read_dir(d) else { return };
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                walk(&p, out);
            } else {
                out.push_str(&std::fs::read_to_string(&p).unwrap_or_default());
            }
        }
    }
    let mut s = String::new();
    if let Ok(r) = Api::row(core, id) {
        walk(Path::new(&r.path), &mut s);
    }
    s
}
