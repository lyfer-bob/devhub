//! The Claude sidecar process: a small Node program that hosts the Claude Agent SDK (TypeScript
//! only) and nothing else. One JSON object per line over stdin/stdout:
//!
//!   core → sidecar   `{id, method, params}`     calls, answered `{id, result}` / `{id, error}`
//!                    `{reply, result}`          answers to the sidecar's questions
//!   sidecar → core   `{event, …}`               `ready`, `message`, `end`, `abort`
//!                    `{ask, method, params}`    `guard` (deny rules) and `canUseTool` (approvals)
//!
//! It is started on first use, stopped when nothing has used it for a while (it holds about
//! 100 MB) and started again when needed or after a crash. It opens no port, and its stderr
//! is discarded (Claude Code output can contain prompts and paths).

use std::collections::HashMap;
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin, Command};
use tokio::sync::oneshot;

/// How to start the sidecar.
#[derive(Clone, Debug)]
pub struct SidecarCmd {
    pub program: PathBuf,
    pub args: Vec<String>,
    /// Extra environment (tests: `DEVHUB_CLAUDE_FAKE=1`).
    pub env: Vec<(String, String)>,
    pub cwd: Option<PathBuf>,
}

impl SidecarCmd {
    /// The desktop app: the bundled `devhub-claude` next to the app binary.
    pub fn bundled() -> Option<Self> {
        let dir = std::env::current_exe().ok()?.parent()?.to_path_buf();
        let name = if cfg!(windows) { "devhub-claude.exe" } else { "devhub-claude" };
        Some(Self { program: dir.join(name), args: vec![], env: vec![], cwd: None })
    }

    /// DEV/TEST ONLY: the TypeScript source through tsx (`apps/sidecar`), optionally with the
    /// scripted fake Agent SDK. The desktop app never uses this.
    pub fn dev(sidecar_dir: &std::path::Path, fake: bool) -> Self {
        Self {
            program: crate::paths::program("node"),
            args: vec!["--import".into(), "tsx".into(), "src/main.ts".into()],
            env: if fake { vec![("DEVHUB_CLAUDE_FAKE".into(), "1".into())] } else { vec![] },
            cwd: Some(sidecar_dir.to_path_buf()),
        }
    }
}

/// What the sidecar sends on its own.
#[derive(Debug)]
pub enum Incoming {
    Message { run_id: String, message: Value },
    End { run_id: String, error: Option<String> },
    Abort { run_id: String, ask: u64 },
    Ask { ask: u64, method: String, params: Value },
    /// The process exited (crash or killed): every live run is over.
    Died,
}

pub type Handler = Arc<dyn Fn(Incoming) + Send + Sync>;

/// What the reader task shares with callers. It holds neither stdin nor the child, so dropping
/// the `Sidecar` closes stdin and kills the process.
struct Shared {
    pending: Mutex<HashMap<u64, oneshot::Sender<Result<Value, String>>>>,
    alive: AtomicBool,
    /// Stopped on purpose while idle: not a crash.
    retired: AtomicBool,
}

struct Conn {
    stdin: tokio::sync::Mutex<ChildStdin>,
    shared: Arc<Shared>,
    next: AtomicU64,
    _child: Mutex<Child>,
}

impl Conn {
    async fn write(&self, msg: &Value) -> Result<(), String> {
        let mut line = serde_json::to_vec(msg).map_err(|e| e.to_string())?;
        line.push(b'\n');
        let mut w = self.stdin.lock().await;
        w.write_all(&line).await.map_err(|_| dead())?;
        w.flush().await.map_err(|_| dead())
    }
}

fn dead() -> String {
    crate::i18n::t("The Claude sidecar stopped", "Claude sidecar หยุดทำงาน").into()
}

/// The sidecar's own error for a Claude Code that is too old (it has no language setting, so it
/// always writes English; `localize` shows it in the user's language).
pub const CLI_TOO_OLD: &str = "Claude Code on this machine is too old for DevHub — open Terminal, run `claude update`, then try again";

/// Errors from the sidecar in the current language (only the ones it writes itself; SDK errors
/// pass through as they are).
pub fn localize(msg: String) -> String {
    if msg == CLI_TOO_OLD {
        crate::i18n::t(CLI_TOO_OLD, "Claude Code บนเครื่องเก่าเกินไปสำหรับ DevHub — เปิด Terminal แล้วรัน `claude update` แล้วลองใหม่").into()
    } else {
        msg
    }
}

pub struct Sidecar {
    cmd: Option<SidecarCmd>,
    conn: tokio::sync::Mutex<Option<Arc<Conn>>>,
    last_use: Mutex<Instant>,
}

impl Sidecar {
    pub fn new(cmd: Option<SidecarCmd>) -> Self {
        Self { cmd, conn: tokio::sync::Mutex::new(None), last_use: Mutex::new(Instant::now()) }
    }

    async fn conn(&self, handler: &Handler) -> Result<Arc<Conn>, String> {
        let mut g = self.conn.lock().await;
        *self.last_use.lock().unwrap() = Instant::now();
        if let Some(c) = g.as_ref().filter(|c| c.shared.alive.load(Ordering::SeqCst)) {
            return Ok(c.clone());
        }
        let cmd = self.cmd.as_ref().ok_or(crate::i18n::t("The Claude sidecar is not set up", "ไม่ได้ตั้งค่า Claude sidecar"))?;
        let mut c = Command::new(&cmd.program);
        // The scripted test agent only when this command asks for it, never because the
        // user's environment happens to have the variable.
        c.env_remove("DEVHUB_CLAUDE_FAKE");
        c.args(&cmd.args)
            .env("PATH", crate::paths::search_path())
            .envs(cmd.env.iter().map(|(k, v)| (k, v)))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true);
        if let Some(d) = &cmd.cwd {
            c.current_dir(d);
        }
        #[cfg(windows)]
        {
            // CREATE_NO_WINDOW: no console window for the sidecar.
            c.creation_flags(0x0800_0000);
        }
        let mut child = c.spawn().map_err(|e| crate::tr!("Cannot start the Claude sidecar: {e}", "เริ่ม Claude sidecar ไม่ได้: {e}"))?;
        let stdin = child.stdin.take().ok_or("no stdin")?;
        let stdout = child.stdout.take().ok_or("no stdout")?;
        let shared = Arc::new(Shared { pending: Mutex::new(HashMap::new()), alive: AtomicBool::new(true), retired: AtomicBool::new(false) });
        let conn = Arc::new(Conn {
            stdin: tokio::sync::Mutex::new(stdin),
            shared: shared.clone(),
            next: AtomicU64::new(1),
            _child: Mutex::new(child),
        });
        let reader = shared;
        let h = handler.clone();
        tokio::spawn(async move {
            let mut lines = BufReader::new(stdout).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                let Ok(msg) = serde_json::from_str::<Value>(&line) else {
                    continue;
                };
                dispatch(&reader, &h, msg);
            }
            reader.alive.store(false, Ordering::SeqCst);
            let waiting: Vec<_> = reader.pending.lock().unwrap().drain().map(|(_, tx)| tx).collect();
            for tx in waiting {
                let _ = tx.send(Err(dead()));
            }
            if !reader.retired.load(Ordering::SeqCst) {
                h(Incoming::Died);
            }
        });
        *g = Some(conn.clone());
        Ok(conn)
    }

    /// Calls a sidecar method and waits for its answer.
    pub async fn call(&self, handler: &Handler, method: &str, params: Value, timeout: Duration) -> Result<Value, String> {
        let conn = self.conn(handler).await?;
        let id = conn.next.fetch_add(1, Ordering::SeqCst);
        let (tx, rx) = oneshot::channel();
        conn.shared.pending.lock().unwrap().insert(id, tx);
        if let Err(e) = conn.write(&json!({ "id": id, "method": method, "params": params })).await {
            conn.shared.pending.lock().unwrap().remove(&id);
            return Err(e);
        }
        match tokio::time::timeout(timeout, rx).await {
            Ok(Ok(r)) => r,
            Ok(Err(_)) => Err(dead()),
            Err(_) => {
                conn.shared.pending.lock().unwrap().remove(&id);
                Err(crate::i18n::t("The Claude sidecar did not answer (timeout)", "Claude sidecar ไม่ตอบ (timeout)").into())
            }
        }
    }

    /// One call in a process of its own, which ends with the answer and takes its memory with it.
    pub async fn call_once(&self, method: &str, params: Value, timeout: Duration) -> Result<Value, String> {
        let one = Self::new(self.cmd.clone());
        let nothing: Handler = Arc::new(|_| {});
        one.call(&nothing, method, params, timeout).await
    }

    /// Answers one of the sidecar's questions. A dead sidecar has nobody waiting: ignore.
    pub async fn reply(&self, ask: u64, result: Value) {
        let conn = self.conn.lock().await.clone();
        if let Some(c) = conn.filter(|c| c.shared.alive.load(Ordering::SeqCst)) {
            let _ = c.write(&json!({ "reply": ask, "result": result })).await;
        }
    }

    /// Stops the process when nothing used it for `idle`, no call is open and `busy` says no run
    /// needs it. The next call starts it again. True when it was stopped.
    pub async fn stop_if_idle(&self, idle: Duration, busy: impl Fn() -> bool) -> bool {
        let mut g = self.conn.lock().await;
        // `busy` is asked under the lock: a new run is on the list before it asks for the process.
        let quiet = g.as_ref().is_some_and(|c| Arc::strong_count(c) == 1 && c.shared.pending.lock().unwrap().is_empty());
        if !quiet || self.last_use.lock().unwrap().elapsed() < idle || busy() {
            return false;
        }
        if let Some(c) = g.take() {
            c.shared.retired.store(true, Ordering::SeqCst);
        }
        true
    }

    /// Stops the process (app exit). Live runs end with it.
    pub async fn stop(&self) {
        self.conn.lock().await.take();
    }
}

fn dispatch(conn: &Shared, h: &Handler, msg: Value) {
    let s = |k: &str| msg.get(k).and_then(Value::as_str).unwrap_or_default().to_string();
    if let Some(id) = msg.get("id").and_then(Value::as_u64) {
        if let Some(tx) = conn.pending.lock().unwrap().remove(&id) {
            let r = match msg.get("error") {
                Some(e) if !e.is_null() => Err(localize(e.as_str().map(str::to_string).unwrap_or_else(|| e.to_string()))),
                _ => Ok(msg.get("result").cloned().unwrap_or(Value::Null)),
            };
            let _ = tx.send(r);
        }
        return;
    }
    match msg.get("event").and_then(Value::as_str) {
        Some("message") => h(Incoming::Message { run_id: s("runId"), message: msg.get("message").cloned().unwrap_or(Value::Null) }),
        Some("end") => h(Incoming::End { run_id: s("runId"), error: msg.get("error").and_then(Value::as_str).map(|e| localize(e.to_string())) }),
        Some("abort") => {
            if let Some(ask) = msg.get("ask").and_then(Value::as_u64) {
                h(Incoming::Abort { run_id: s("runId"), ask });
            }
        }
        Some(_) => {}
        None => {
            if let Some(ask) = msg.get("ask").and_then(Value::as_u64) {
                h(Incoming::Ask { ask, method: s("method"), params: msg.get("params").cloned().unwrap_or(Value::Null) });
            }
        }
    }
}
