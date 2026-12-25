//! Git viewer: repos the user added, a streamed log, refs, commits, diffs, blame, tree, search.

mod clone;
pub mod exec;
pub mod logstream;
pub mod parse;
pub mod service;
pub mod validate;
pub mod watcher;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, Weak};

use rusqlite::OptionalExtension;
use serde_json::{json, Value};

use crate::db::Db;
use crate::events::Events;
use crate::http::{Body, Response};
use crate::route::{matches, query};
use logstream::LogStream;
use validate::{is_safe_repo_path, is_safe_rev};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{0}")]
    BadRequest(String),
    #[error("not found")]
    NotFound,
    #[error(transparent)]
    Git(exec::GitError),
    #[error("db: {0}")]
    Db(#[from] rusqlite::Error),
}

impl Error {
    fn into_response(self) -> Response {
        match self {
            Error::BadRequest(m) => Response::json(400, json!({ "error": "bad_request", "message": m })),
            Error::NotFound => Response::error(404, "not_found"),
            Error::Git(e) => {
                let first = e.stderr.lines().next().unwrap_or("").to_string();
                eprintln!("[git] {e} {first}");
                Response::json(422, json!({ "error": "git_failed", "message": first }))
            }
            Error::Db(_) => Response::error(500, "internal"),
        }
    }
}

pub struct Repo {
    pub id: i64,
    pub path: String,
    pub name: String,
    pub added_at: String,
}

impl Repo {
    fn json(&self) -> Value {
        json!({ "id": self.id, "path": self.path, "name": self.name, "addedAt": self.added_at })
    }
}

/// Repos (the `repos` table) plus a per-repo log cache and .git watcher.
pub struct Registry {
    logs: Mutex<HashMap<i64, Arc<LogStream>>>,
    watches: Mutex<HashMap<i64, watcher::RepoWatch>>,
    events: Events,
    me: Mutex<Weak<Registry>>,
    cloning: Mutex<Option<clone::Job>>,
}

impl Registry {
    pub fn new(events: Events) -> Arc<Self> {
        let r = Arc::new(Self {
            logs: Mutex::default(),
            watches: Mutex::default(),
            events,
            me: Mutex::new(Weak::new()),
            cloning: Mutex::default(),
        });
        *r.me.lock().unwrap() = Arc::downgrade(&r);
        r
    }

    pub fn list(db: &Db) -> Result<Vec<Repo>, Error> {
        let c = db.conn();
        let mut st = c.prepare("SELECT id, path, name, added_at FROM repos ORDER BY name")?;
        let rows = st
            .query_map([], |r| Ok(Repo { id: r.get(0)?, path: r.get(1)?, name: r.get(2)?, added_at: r.get(3)? }))?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub fn get(db: &Db, id: i64) -> Result<Repo, Error> {
        db.conn()
            .query_row("SELECT id, path, name, added_at FROM repos WHERE id = ?1", [id], |r| {
                Ok(Repo { id: r.get(0)?, path: r.get(1)?, name: r.get(2)?, added_at: r.get(3)? })
            })
            .optional()?
            .ok_or(Error::NotFound)
    }

    pub async fn add(db: &Db, input: &str) -> Result<Repo, Error> {
        let p = Path::new(input);
        if !p.is_absolute() {
            return Err(Error::BadRequest(crate::i18n::t("Must be a full path, e.g. /Users/you/project", "ต้องเป็น path เต็ม เช่น /Users/you/project").into()));
        }
        let real = dunce::canonicalize(p)
            .ok()
            .filter(|r| r.is_dir())
            .ok_or_else(|| Error::BadRequest(crate::i18n::t("Folder not found", "ไม่พบโฟลเดอร์นี้").into()))?;
        let top = exec::run(&real, &["rev-parse", "--show-toplevel"])
            .await
            .map_err(|_| Error::BadRequest(crate::i18n::t("This folder is not a git repository", "โฟลเดอร์นี้ไม่ใช่ git repository").into()))?;
        let top = top.trim();
        if top.is_empty() {
            return Err(Error::BadRequest(crate::i18n::t("Bare repositories are not supported", "ใช้ bare repository ไม่ได้").into()));
        }
        let path: PathBuf = dunce::canonicalize(top).unwrap_or_else(|_| PathBuf::from(top));
        let path = path.to_string_lossy().into_owned();
        let existing: Option<i64> = db
            .conn()
            .query_row("SELECT id FROM repos WHERE path = ?1", [&path], |r| r.get(0))
            .optional()?;
        if let Some(id) = existing {
            return Self::get(db, id);
        }
        let name = Path::new(&path).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        db.conn().execute(
            "INSERT INTO repos (path, name, added_at) VALUES (?1, ?2, ?3)",
            (&path, &name, crate::now_iso_ms()),
        )?;
        let id = db.conn().last_insert_rowid();
        Self::get(db, id)
    }

    pub fn remove(&self, db: &Db, id: i64) -> Result<(), Error> {
        self.invalidate(id);
        self.watches.lock().unwrap().remove(&id);
        db.conn().execute("DELETE FROM repos WHERE id = ?1", [id])?;
        Ok(())
    }

    fn invalidate(&self, id: i64) {
        if let Some(s) = self.logs.lock().unwrap().remove(&id) {
            s.dispose();
        }
    }

    /// The current log stream, started on first use (and the watcher with it).
    pub async fn log(&self, db: &Db, id: i64) -> Result<Arc<LogStream>, Error> {
        let repo = Self::get(db, id)?;
        let stream = self
            .logs
            .lock()
            .unwrap()
            .entry(id)
            .or_insert_with(|| LogStream::start(Path::new(&repo.path)))
            .clone();
        let watching = self.watches.lock().unwrap().contains_key(&id);
        if !watching {
            let weak = self.me.lock().unwrap().clone();
            let w = watcher::watch(Path::new(&repo.path), move || {
                if let Some(me) = weak.upgrade() {
                    me.invalidate(id);
                    me.events.emit(json!({ "type": "git.changed", "repoId": id }));
                }
            })
            .await;
            self.watches.lock().unwrap().entry(id).or_insert(w);
        }
        Ok(stream)
    }
}

fn q_rev(q: &HashMap<String, String>, name: &str, required: bool) -> Result<Option<String>, Error> {
    match q.get(name).filter(|v| !v.is_empty()) {
        None if required => Err(Error::BadRequest(format!("missing {name}"))),
        None => Ok(None),
        Some(v) if !is_safe_rev(v) => Err(Error::BadRequest(format!("invalid {name}"))),
        Some(v) => Ok(Some(v.clone())),
    }
}

fn q_path(q: &HashMap<String, String>, name: &str, required: bool) -> Result<Option<String>, Error> {
    match q.get(name).filter(|v| !v.is_empty()) {
        None if required => Err(Error::BadRequest(format!("missing {name}"))),
        None => Ok(None),
        Some(v) if !is_safe_repo_path(v) => Err(Error::BadRequest(format!("invalid {name}"))),
        Some(v) => Ok(Some(v.clone())),
    }
}

fn q_int(q: &HashMap<String, String>, name: &str, def: usize, max: usize) -> Result<usize, Error> {
    match q.get(name) {
        None => Ok(def.min(max)),
        Some(v) => v
            .parse::<usize>()
            .map(|n| n.min(max))
            .map_err(|_| Error::BadRequest(format!("invalid {name}"))),
    }
}

/// `/repos…` routes. `None` when the path is not ours.
pub async fn route(
    reg: &Registry,
    db: &Db,
    method: &str,
    path: &str,
    qs: &str,
    body: &Body,
) -> Option<Response> {
    if path != "/repos" && !path.starts_with("/repos/") {
        return None;
    }
    let q = query(qs);
    let res = async {
        if method == "GET" && matches("/repos", path).is_some() {
            let list: Vec<Value> = Registry::list(db)?.iter().map(Repo::json).collect();
            return Ok(Response::json(200, Value::Array(list)));
        }
        if method == "POST" && matches("/repos", path).is_some() {
            let p = match body {
                Body::Json(v) => v.get("path").and_then(Value::as_str).map(str::trim).unwrap_or(""),
                _ => "",
            };
            if p.is_empty() || p.len() > 4096 {
                return Err(Error::BadRequest(crate::i18n::t("Enter the folder path", "ใส่ path ของโฟลเดอร์").into()));
            }
            return Ok(Response::json(200, Registry::add(db, p).await?.json()));
        }
        if matches("/repos/clone", path).is_some() {
            return match method {
                "GET" => Ok(Response::json(200, reg.cloning.lock().unwrap().as_ref().map_or(Value::Null, clone::Job::json))),
                "DELETE" => {
                    if let Some(j) = reg.cloning.lock().unwrap().as_ref() {
                        j.cancel();
                    }
                    Ok(Response::json(200, json!({ "ok": true })))
                }
                "POST" => {
                    let field = |k: &str| match body {
                        Body::Json(v) => v.get(k).and_then(Value::as_str).unwrap_or(""),
                        _ => "",
                    };
                    let dir = clone::run(&reg.cloning, field("url"), field("parent")).await?;
                    Ok(Response::json(201, Registry::add(db, &dir.to_string_lossy()).await?.json()))
                }
                _ => Ok(Response::error(404, "not_found")),
            };
        }
        let id_of = |m: &HashMap<String, String>| m["id"].parse::<i64>().map_err(|_| Error::NotFound);
        if let Some(m) = matches("/repos/:id", path) {
            if method != "DELETE" {
                return Ok(Response::error(404, "not_found"));
            }
            let id = id_of(&m)?;
            reg.remove(db, id)?;
            let list: Vec<Value> = Registry::list(db)?.iter().map(Repo::json).collect();
            return Ok(Response::json(200, Value::Array(list)));
        }
        if method != "GET" {
            return Ok(Response::error(404, "not_found"));
        }
        if let Some(m) = matches("/repos/:id/log", path) {
            let id = id_of(&m)?;
            let skip = q_int(&q, "skip", 0, 10_000_000)?;
            let limit = q_int(&q, "limit", service::PAGE_SIZE, 5000)?;
            let stream = reg.log(db, id).await?;
            if let Some(g) = q.get("gen") {
                if g.parse::<u64>().ok() != Some(stream.gen) {
                    return Ok(Response::json(409, json!({ "error": "stale", "gen": stream.gen })));
                }
            }
            let (commits, done) = stream
                .page(skip, limit)
                .await
                .map_err(|e| Error::Git(exec::GitError { cmd: "log".into(), stderr: e, code: None }))?;
            return Ok(Response::json(
                200,
                json!({ "gen": stream.gen, "skip": skip, "commits": commits, "done": done }),
            ));
        }
        let repo_path = |m: &HashMap<String, String>| -> Result<PathBuf, Error> {
            Ok(PathBuf::from(Registry::get(db, id_of(m)?)?.path))
        };
        if let Some(m) = matches("/repos/:id/refs", path) {
            return Ok(Response::json(200, service::refs(&repo_path(&m)?).await?));
        }
        if let Some(m) = matches("/repos/:id/commits/:rev", path) {
            let rev = &m["rev"];
            if !is_safe_rev(rev) {
                return Err(Error::BadRequest("invalid rev".into()));
            }
            return Ok(Response::json(200, service::commit(&repo_path(&m)?, rev).await?));
        }
        if let Some(m) = matches("/repos/:id/file-pair", path) {
            let from = q_rev(&q, "from", false)?;
            let to = q_rev(&q, "to", true)?.unwrap();
            let p = q_path(&q, "path", true)?.unwrap();
            let old = q_path(&q, "oldPath", false)?;
            let v = service::file_pair(&repo_path(&m)?, from.as_deref(), &to, &p, old.as_deref()).await?;
            return Ok(Response::json(200, v));
        }
        if let Some(m) = matches("/repos/:id/compare", path) {
            let (b, h) = (q_rev(&q, "base", true)?.unwrap(), q_rev(&q, "head", true)?.unwrap());
            return Ok(Response::json(200, service::compare(&repo_path(&m)?, &b, &h).await?));
        }
        if let Some(m) = matches("/repos/:id/file-history", path) {
            let (r, p) = (q_rev(&q, "rev", true)?.unwrap(), q_path(&q, "path", true)?.unwrap());
            return Ok(Response::json(200, service::file_history(&repo_path(&m)?, &r, &p).await?));
        }
        if let Some(m) = matches("/repos/:id/blame", path) {
            let (r, p) = (q_rev(&q, "rev", true)?.unwrap(), q_path(&q, "path", true)?.unwrap());
            return Ok(Response::json(200, service::blame(&repo_path(&m)?, &r, &p).await?));
        }
        if let Some(m) = matches("/repos/:id/tree", path) {
            let r = q_rev(&q, "rev", true)?.unwrap();
            return Ok(Response::json(200, service::tree(&repo_path(&m)?, &r).await?));
        }
        if let Some(m) = matches("/repos/:id/search", path) {
            let field = q.get("field").map(String::as_str).unwrap_or("message");
            let text = q.get("q").map(|s| s.trim()).unwrap_or("");
            if !["message", "author", "sha", "path"].contains(&field) || text.is_empty() || text.chars().count() > 200 {
                return Err(Error::BadRequest("invalid search".into()));
            }
            return Ok(Response::json(200, service::search(&repo_path(&m)?, field, text).await?));
        }
        Ok(Response::error(404, "not_found"))
    }
    .await;
    Some(res.unwrap_or_else(Error::into_response))
}
