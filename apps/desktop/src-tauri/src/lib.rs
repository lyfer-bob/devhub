//! DevHub desktop app (Tauri 2).
//!
//! The UI is bundled in the app and reaches the Rust core (`devhub-core`) through one
//! Tauri command, `api`, plus the `devhub://event` event. Nothing listens on a port. The only
//! other process is the Claude sidecar (`devhub-claude`, the Agent SDK), which the core starts on
//! first use and talks to over stdio. Tray, notifications, links and downloads are handled here.

pub mod bridge;

use std::sync::Arc;

use devhub_core::{Core, CoreConfig};
use tauri::Emitter;

use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use devhub_core::desktop::{Signal, TrayNext};
use devhub_core::i18n::t;
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{TrayIcon, TrayIconBuilder};
use tauri::webview::{DownloadEvent, NewWindowResponse};
use tauri::{
    AppHandle, Manager, RunEvent, Url, WebviewUrl, WebviewWindowBuilder, WindowEvent, Wry,
};
use tauri_plugin_notification::NotificationExt;
use tauri_plugin_opener::OpenerExt;
use tokio_util::sync::CancellationToken;

const TRAY_ICON: &[u8] = include_bytes!("../icons/tray.png");

/// The data-folder lock and the background work to stop on quit.
struct Running {
    _lock: devhub_core::lock::DataLock,
    cancel: CancellationToken,
}

struct Tray {
    icon: TrayIcon<Wry>,
    next: MenuItem<Wry>,
    join: MenuItem<Wry>,
    open: MenuItem<Wry>,
    quit: MenuItem<Wry>,
    meet: Mutex<Option<String>>,
    /// The last "next meeting", to redraw the menu when the language changes.
    last: Mutex<Option<TrayNext>>,
}

struct Log(Mutex<Option<File>>);

impl Log {
    fn line(&self, s: &str) {
        eprintln!("{s}");
        if let Some(f) = self.0.lock().unwrap().as_mut() {
            let _ = writeln!(f, "{s}");
        }
    }
}

fn open_log(app: &AppHandle) -> Option<File> {
    let dir = app.path().app_log_dir().ok()?;
    fs::create_dir_all(&dir).ok()?;
    let file = dir.join("desktop.log");
    // Keep it small: start over once it passes 1 MB.
    let fresh = fs::metadata(&file)
        .map(|m| m.len() > 1_000_000)
        .unwrap_or(false);
    OpenOptions::new()
        .create(true)
        .append(!fresh)
        .write(true)
        .truncate(fresh)
        .open(file)
        .ok()
}

/// Same folder as every earlier version (so data carries over). DEVHUB_DATA_DIR overrides it.
fn data_dir() -> PathBuf {
    if let Some(d) = std::env::var_os("DEVHUB_DATA_DIR").filter(|d| !d.is_empty()) {
        return PathBuf::from(d);
    }
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
    #[cfg(target_os = "macos")]
    return home.join("Library/Application Support/DevHub");
    #[cfg(windows)]
    return std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| home.join("AppData/Roaming"))
        .join("DevHub");
    #[cfg(not(any(target_os = "macos", windows)))]
    return home.join(".local/share/devhub");
}

/// When this process started (cold-start timing in the log).
static LAUNCHED: std::sync::LazyLock<Instant> = std::sync::LazyLock::new(Instant::now);
static FIRST_IPC: std::sync::Once = std::sync::Once::new();

/// The system's "choose a folder" window, on top of DevHub's own. The page can only ask for it:
/// the path that comes back is the one the person clicked.
fn folder_picker(app: AppHandle) -> devhub_core::FolderPicker {
    Box::new(move |done| {
        let h = app.clone();
        // macOS shows windows from the main thread only.
        let _ = app.run_on_main_thread(move || {
            let mut dialog = rfd::AsyncFileDialog::new();
            if let Some(w) = h.get_webview_window("main") {
                dialog = dialog.set_parent(&w);
            }
            let choice = dialog.pick_folder();
            tauri::async_runtime::spawn(async move {
                done(choice.await.map(|f| f.path().to_path_buf()));
            });
        });
    })
}

/// The page's only command: one request to the core.
#[tauri::command]
async fn api(
    app: AppHandle,
    core: tauri::State<'_, Arc<Core>>,
    log: tauri::State<'_, Log>,
    req: devhub_core::Request,
) -> Result<devhub_core::Response, ()> {
    let (method, path) = (req.method.clone(), req.path.clone());
    // Cold start ends when the bundled UI has loaded and asks the core for something.
    FIRST_IPC.call_once(|| {
        log.line(&format!(
            "[desktop] first IPC (+{} ms)",
            LAUNCHED.elapsed().as_millis()
        ))
    });
    let res = core.handle(req).await;
    // A language change: redraw the tray menu in the new language now.
    if method == "PATCH" && path.starts_with("/settings") && res.status == 200 {
        let h = app.clone();
        let _ = app.run_on_main_thread(move || {
            let last = h.state::<Tray>().last.lock().unwrap().clone();
            update_tray(&h, last);
        });
    }
    // Smoke tests only: method, path without the query, status. Never bodies.
    if std::env::var_os("DEVHUB_IPC_LOG").is_some() {
        let p = path.split('?').next().unwrap_or("");
        log.line(&format!("[ipc] {method} {p} {}", res.status));
    }
    Ok(res)
}

pub fn show_main(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.unminimize();
        let _ = w.show();
        let _ = w.set_focus();
    }
}

/// Shows a status on the bundled loading page. The page has no script: `#already` / `#failed`
/// switch the text with CSS `:target`, so nothing needs to run in it.
fn show_status(app: &AppHandle, status: &str) {
    #[cfg(windows)]
    let base = "http://tauri.localhost/status.html";
    #[cfg(not(windows))]
    let base = "tauri://localhost/status.html";
    if let (Some(w), Ok(url)) = (
        app.get_webview_window("main"),
        Url::parse(&format!("{base}#{status}")),
    ) {
        let _ = w.navigate(url);
    }
}

fn update_tray(app: &AppHandle, next: Option<TrayNext>) {
    let tray = app.state::<Tray>();
    *tray.last.lock().unwrap() = next.clone();
    let _ = tray.join.set_text(t("Join Google Meet", "เข้าร่วม Google Meet"));
    let _ = tray.open.set_text(t("Open DevHub", "เปิด DevHub"));
    let _ = tray.quit.set_text(t("Quit DevHub", "ออกจาก DevHub"));
    match next {
        Some(n) => {
            let url = n.url.filter(|u| bridge::is_meet_url(u));
            let _ = tray
                .next
                .set_text(devhub_core::tr!(
                    "Next meeting: {}",
                    "ประชุมถัดไป: {}",
                    bridge::clip(&n.label, 48)
                ));
            let _ = tray.next.set_enabled(true);
            let _ = tray.join.set_enabled(url.is_some());
            let _ = tray
                .icon
                .set_tooltip(Some(format!("DevHub · {}", bridge::clip(&n.label, 60))));
            #[cfg(target_os = "macos")]
            let _ = tray
                .icon
                .set_title(bridge::show_in_bar(&n.label).then(|| bridge::clip(&n.label, 24)));
            *tray.meet.lock().unwrap() = url;
        }
        None => {
            let _ = tray.next.set_text(t("No upcoming meeting", "ไม่มีประชุมถัดไป"));
            let _ = tray.next.set_enabled(false);
            let _ = tray.join.set_enabled(false);
            let _ = tray.icon.set_tooltip(Some("DevHub"));
            #[cfg(target_os = "macos")]
            let _ = tray.icon.set_title(None::<&str>);
            *tray.meet.lock().unwrap() = None;
        }
    }
}

fn open_external(app: &AppHandle, url: &Url) {
    if bridge::external_ok(url) {
        let _ = app.opener().open_url(url.as_str(), None::<&str>);
    }
}

/// macOS uses the monochrome template glyph for the menu bar; elsewhere the colour app icon.
fn tray_image(app: &tauri::App) -> tauri::Result<tauri::image::Image<'static>> {
    match app.default_window_icon() {
        Some(i) => Ok(i.clone().to_owned()),
        None => tauri::image::Image::from_bytes(TRAY_ICON),
    }
}

fn build_tray(app: &tauri::App) -> tauri::Result<Tray> {
    // Labels in the current language; `update_tray` sets them again on every refresh.
    let no_meeting = t("No upcoming meeting", "ไม่มีประชุมถัดไป");
    let next = MenuItem::with_id(app, "next", no_meeting, false, None::<&str>)?;
    let join_text = t("Join Google Meet", "เข้าร่วม Google Meet");
    let join = MenuItem::with_id(app, "join", join_text, false, None::<&str>)?;
    let open = MenuItem::with_id(app, "open", t("Open DevHub", "เปิด DevHub"), true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", t("Quit DevHub", "ออกจาก DevHub"), true, None::<&str>)?;
    let sep = PredefinedMenuItem::separator(app)?;
    let menu = Menu::with_items(app, &[&next, &join, &sep, &open, &quit])?;
    let builder = TrayIconBuilder::with_id("main");
    let builder = if cfg!(target_os = "macos") {
        builder.icon_templated(tauri::image::Image::from_bytes(TRAY_ICON)?)
    } else {
        builder.icon(tray_image(app)?)
    };
    let icon = builder
        .tooltip("DevHub")
        .menu(&menu)
        .show_menu_on_left_click(true)
        .on_menu_event(|app, ev| match ev.id().as_ref() {
            "open" | "next" => show_main(app),
            "join" => {
                let url = app.state::<Tray>().meet.lock().unwrap().clone();
                if let Some(u) = url.and_then(|u| Url::parse(&u).ok()) {
                    open_external(app, &u);
                }
            }
            "quit" => app.exit(0),
            _ => {}
        })
        .build(app)?;
    Ok(Tray {
        icon,
        next,
        join,
        open,
        quit,
        meet: Mutex::new(None),
        last: Mutex::new(None),
    })
}

fn setup(app: &mut tauri::App, started: Instant) -> Result<(), Box<dyn std::error::Error>> {
    let handle = app.handle().clone();
    app.manage(Log(Mutex::new(open_log(&handle))));
    let downloads = app.path().download_dir().ok();

    let nav = handle.clone();
    let popup = handle.clone();
    let dl = handle.clone();
    WebviewWindowBuilder::new(app, "main", WebviewUrl::App("index.html".into()))
        .title("DevHub")
        .inner_size(1360.0, 860.0)
        .min_inner_size(960.0, 600.0)
        // Dropped files go to the page (attach to a Claude message), not to Tauri.
        .disable_drag_drop_handler()
        .on_navigation(move |url| {
            if bridge::allowed_in_window(url) {
                return true;
            }
            // A plain link to another site: open it in the system browser instead.
            open_external(&nav, url);
            false
        })
        .on_new_window(move |url, _features| {
            // window.open / target=_blank (Google sign-in, Meet, Notion): system browser only.
            open_external(&popup, &url);
            NewWindowResponse::Deny
        })
        .on_download(move |_webview, ev| match ev {
            DownloadEvent::Requested { url, destination } => {
                let (Some(dir), true) = (downloads.as_ref(), bridge::allowed_in_window(&url))
                else {
                    return false;
                };
                let suggested = destination
                    .file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or("")
                    .to_string();
                *destination = bridge::unique_path(dir, &bridge::safe_download_name(&suggested));
                true
            }
            DownloadEvent::Finished { success, .. } => {
                if success {
                    let _ = dl
                        .notification()
                        .builder()
                        .title(t("Download finished", "ดาวน์โหลดเสร็จแล้ว"))
                        .body(t(
                            "The file was saved in your Downloads folder",
                            "บันทึกไฟล์ไว้ในโฟลเดอร์ Downloads",
                        ))
                        .show();
                }
                true
            }
            _ => true,
        })
        .build()?;

    let tray = build_tray(app)?;
    app.manage(tray);

    // One DevHub per data folder (two would fight over SQLite, the Telegram bot and reminders).
    let dir = data_dir();
    let lock = match devhub_core::lock::acquire(&dir) {
        Ok(l) => l,
        Err(devhub_core::lock::LockError::AlreadyRunning) => {
            handle.state::<Log>().line("[desktop] another DevHub owns the data folder");
            show_status(&handle, "already");
            return Ok(());
        }
        Err(e) => {
            handle.state::<Log>().line(&format!("[desktop] data folder: {e}"));
            show_status(&handle, "failed");
            return Ok(());
        }
    };

    // The core: same data folder and keychain service as before.
    // Finder gives a minimal PATH: find gh / git / claude like a terminal would.
    devhub_core::paths::fix_desktop_path();
    let core = match Core::open(CoreConfig {
        data_dir: dir,
        keychain_service: std::env::var("DEVHUB_KEYCHAIN_SERVICE")
            .ok()
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| devhub_core::secrets::KEYCHAIN_SERVICE.into()),
        memory_secrets: false,
        test_secrets_file: None,
        services: devhub_core::Services::default(),
    }) {
        Ok(c) => c,
        Err(e) => {
            handle.state::<Log>().line(&format!("[desktop] core: {e}"));
            show_status(&handle, "failed");
            return Ok(());
        }
    };
    // Only the release workflow sets this, on a version tag: any other build says "(pre-release)".
    if option_env!("DEVHUB_RELEASE").is_none_or(str::is_empty) {
        let _ = core.prerelease.set(());
    }
    let version = core.version();
    let _ = core.folder_picker.set(folder_picker(handle.clone()));
    app.manage(core.clone());
    let cancel = CancellationToken::new();
    app.manage(Running { _lock: lock, cancel: cancel.clone() });
    let events = handle.clone();
    let relay = core.clone();
    tauri::async_runtime::spawn(async move {
        let mut rx = relay.events.subscribe();
        loop {
            match rx.recv().await {
                Ok(ev) => {
                    let _ = events.emit("devhub://event", ev);
                }
                Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                Err(_) => break,
            }
        }
    });
    let tray_handle = handle.clone();
    tauri::async_runtime::spawn(async move {
        core.start();
        // Tray "next meeting" and 5-minute reminders.
        devhub_core::desktop::start(&core, cancel, move |s| {
            let h = tray_handle.clone();
            let _ = tray_handle.run_on_main_thread(move || match s {
                Signal::Tray(next) => update_tray(&h, next),
                Signal::Notify(n) => {
                    let _ = h.notification().builder().title(&n.title).body(&n.body).show();
                }
            });
        });
    });
    handle.state::<Log>().line(&format!(
        "[desktop] DevHub {version}, core ready (+{} ms)",
        started.elapsed().as_millis()
    ));

    // Unattended runs (CI smoke test): quit after N seconds.
    if let Some(secs) = std::env::var("DEVHUB_EXIT_AFTER")
        .ok()
        .and_then(|s| s.parse::<u64>().ok())
    {
        let h = app.handle().clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_secs(secs));
            h.exit(0);
        });
    }
    Ok(())
}

/// On quit: stop the Telegram bot, the reminders and the Claude sidecar (its stdin closes and
/// the process is killed).
fn shutdown(app: &AppHandle) {
    if let Some(r) = app.try_state::<Running>() {
        r.cancel.cancel();
    }
    if let Some(core) = app.try_state::<Arc<Core>>() {
        let core = core.inner().clone();
        tauri::async_runtime::block_on(async move {
            core.claude.shutdown().await;
            core.telegram.stop(&core).await;
        });
    }
}

pub fn run() {
    let started = *LAUNCHED;
    let app = tauri::Builder::default()
        // Must be first: a second launch focuses the running app instead of starting another one.
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            show_main(app)
        }))
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_opener::init())
        .invoke_handler(tauri::generate_handler![api])
        .on_window_event(|window, event| {
            // Closing the window keeps DevHub in the tray (meeting reminders keep working).
            if let WindowEvent::CloseRequested { api, .. } = event {
                if window.label() == "main" {
                    api.prevent_close();
                    let _ = window.hide();
                }
            }
        })
        .setup(move |app| setup(app, started))
        .build(tauri::generate_context!())
        .expect("build DevHub");

    app.run(|handle, event| match event {
        RunEvent::Exit => shutdown(handle),
        #[cfg(target_os = "macos")]
        RunEvent::Reopen { .. } => show_main(handle),
        _ => {}
    });
}

#[cfg(test)]
mod config_tests {
    //! Security rules 5 and 7, checked on the shipped config.
    use serde_json::Value;

    fn conf() -> Value {
        serde_json::from_str(include_str!("../tauri.conf.json")).unwrap()
    }

    #[test]
    fn csp_is_strict() {
        let c = conf();
        let csp = c["app"]["security"]["csp"].as_str().unwrap();
        let directive = |name: &str| {
            csp.split(';')
                .map(str::trim)
                .find(|d| d.split_whitespace().next() == Some(name))
                .unwrap_or_else(|| panic!("no {name}"))
                .to_string()
        };
        assert!(!csp.contains("unsafe-eval"));
        assert_eq!(directive("script-src"), "script-src 'self'");
        assert_eq!(directive("object-src"), "object-src 'none'");
        assert_eq!(directive("base-uri"), "base-uri 'none'");
        assert_eq!(directive("frame-ancestors"), "frame-ancestors 'none'");
        // The page talks only to the core over IPC: no HTTP, no WebSocket, no localhost port.
        let connect = directive("connect-src");
        assert!(!connect.contains("ws:") && !connect.contains("127.0.0.1") && !connect.contains("https:"), "{connect}");
        assert_eq!(c["app"]["withGlobalTauri"], false);
        assert_eq!(c["app"]["security"]["freezePrototype"], true);
        // The only bundled helper is the Claude sidecar.
        assert_eq!(c["bundle"]["externalBin"], serde_json::json!(["binaries/devhub-claude"]));
    }

    #[test]
    fn the_page_may_only_call_api_and_listen() {
        let cap: Value = serde_json::from_str(include_str!("../capabilities/main.json")).unwrap();
        assert_eq!(cap["windows"], serde_json::json!(["main"]));
        let mut perms: Vec<&str> = cap["permissions"].as_array().unwrap().iter().map(|p| p.as_str().unwrap()).collect();
        perms.sort();
        assert_eq!(perms, ["allow-api", "core:event:allow-listen", "core:event:allow-unlisten"]);
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("capabilities");
        assert_eq!(std::fs::read_dir(dir).unwrap().count(), 1, "one capability file, for the main window only");
    }
}
