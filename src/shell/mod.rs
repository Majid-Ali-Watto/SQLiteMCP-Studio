//! The desktop process: startup, the MCP server task, tray, single instance, and the window
//! lifecycle. The window (and its GPU context) exists only while it is open; the process keeps
//! serving MCP from the tray in between.

#[cfg(target_os = "linux")]
mod autostart;
pub mod icon;
pub mod paths;
#[cfg(unix)]
mod single_instance;
mod startup;
#[cfg(target_os = "linux")]
mod tray;

use crate::mcp::{self, AuditLog, McpCtx, McpRuntime, McpWrite};
use crate::state::{self, new_shared_state, SettingsStore, SharedState};
use crate::ui;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// Something the backend tells the open window.
#[derive(Debug, Clone)]
pub enum UiEvent {
    /// An MCP client changed data in a database.
    McpWrite(McpWrite),
}

enum Command {
    Show,
    Quit,
}

/// Handle to the running app, shared by the tray, the single-instance listener, the MCP
/// server and the window. Cheap to clone.
#[derive(Clone)]
pub struct Shell {
    inner: Arc<Inner>,
}

struct Inner {
    commands: Mutex<mpsc::Sender<Command>>,
    /// The open window's context; `None` while no window exists.
    window: Mutex<Option<egui::Context>>,
    events: Mutex<Vec<UiEvent>>,
    quitting: AtomicBool,
}

use eframe::egui;

impl Shell {
    fn new() -> (Self, mpsc::Receiver<Command>) {
        let (tx, rx) = mpsc::channel();
        let shell = Self {
            inner: Arc::new(Inner {
                commands: Mutex::new(tx),
                window: Mutex::new(None),
                events: Mutex::new(Vec::new()),
                quitting: AtomicBool::new(false),
            }),
        };
        (shell, rx)
    }

    fn window(&self) -> Option<egui::Context> {
        self.inner
            .window
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    fn send(&self, cmd: Command) {
        let _ = self
            .inner
            .commands
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .send(cmd);
    }

    /// Brings the window to the front, opening it if it is closed.
    pub fn show(&self) {
        match self.window() {
            Some(ctx) => {
                ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
                ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
                ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                ctx.request_repaint();
            }
            None => self.send(Command::Show),
        }
    }

    /// Closes the window (if open) and ends the process.
    pub fn quit(&self) {
        self.inner.quitting.store(true, Ordering::SeqCst);
        if let Some(ctx) = self.window() {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        self.send(Command::Quit);
    }

    /// Passes an event to the window. Dropped when no window is open: it would be stale by the
    /// time one opens (the window reads current state when it starts).
    pub fn notify(&self, event: UiEvent) {
        if let Some(ctx) = self.window() {
            self.inner
                .events
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .push(event);
            ctx.request_repaint();
        }
    }

    /// Called by the window when it starts.
    pub(crate) fn attach(&self, ctx: egui::Context) {
        *self.inner.window.lock().unwrap_or_else(|e| e.into_inner()) = Some(ctx);
    }

    fn detach(&self) {
        *self.inner.window.lock().unwrap_or_else(|e| e.into_inner()) = None;
        self.inner
            .events
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clear();
    }

    /// Events since the last call, oldest first.
    pub(crate) fn take_events(&self) -> Vec<UiEvent> {
        std::mem::take(&mut *self.inner.events.lock().unwrap_or_else(|e| e.into_inner()))
    }

    fn quitting(&self) -> bool {
        self.inner.quitting.load(Ordering::SeqCst)
    }

    /// A shell with no tray or process behind it, for UI tests.
    #[cfg(test)]
    pub(crate) fn for_tests() -> Self {
        Self::new().0
    }
}

/// The MCP server is light: two async workers are plenty, and idle blocking threads (SQLite
/// work for tool calls and the UI) exit after a few seconds instead of lingering.
fn build_runtime() -> std::io::Result<tokio::runtime::Runtime> {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .max_blocking_threads(8)
        .thread_keep_alive(Duration::from_secs(5))
        .thread_name("sqlitemcp-worker")
        .enable_all()
        .build()
}

/// After the window closes, give the memory it used back to the OS. glibc otherwise keeps
/// freed heap pages mapped, and the tray-only process would stay at its peak size.
fn release_memory() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    // SAFETY: malloc_trim only walks the allocator's own free lists; it has no preconditions.
    unsafe {
        libc::malloc_trim(0);
    }
}

pub fn run() {
    #[cfg(unix)]
    let instance = match single_instance::claim() {
        Ok(listener) => listener,
        Err(single_instance::AlreadyRunning) => return,
    };

    let runtime = match build_runtime() {
        Ok(rt) => rt,
        Err(e) => {
            eprintln!("Cannot start: {e}");
            std::process::exit(1);
        }
    };
    let data_dir = paths::data_dir();
    let shared: SharedState = new_shared_state();
    state::lock(&shared).set_settings_store(SettingsStore::load(data_dir.join("db-access.json")));
    startup::restore_open_databases(&shared);
    startup::open_databases_from_args(&shared);

    let mcp_runtime = match McpRuntime::init(&data_dir, startup::configured_port()) {
        Ok(rt) => rt,
        Err(e) => {
            eprintln!("Cannot create the MCP token in {}: {e}", data_dir.display());
            std::process::exit(1);
        }
    };

    let (shell, commands) = Shell::new();
    let notify = shell.clone();
    runtime.spawn(mcp::serve(McpCtx {
        state: shared.clone(),
        runtime: mcp_runtime.clone(),
        on_write: Arc::new(move |write| notify.notify(UiEvent::McpWrite(write))),
        audit: AuditLog::new(data_dir.join("mcp-audit.log")),
    }));

    #[cfg(unix)]
    if let Some(listener) = instance {
        single_instance::listen(listener, shell.clone());
    }
    #[cfg(target_os = "linux")]
    tray::spawn(runtime.handle(), shell.clone());

    let ctx = ui::Context {
        state: shared,
        mcp: mcp_runtime,
        shell: shell.clone(),
        runtime: runtime.handle().clone(),
        data_dir,
    };

    // The window loop: open on request, and in between just wait. The event loop belongs to
    // this (main) thread for the whole run.
    let mut open = !startup::started_hidden();
    loop {
        if open {
            // A window failure (missing display libraries, a GPU driver error) must not take
            // the MCP server down with it: the process keeps serving from the tray.
            let window =
                std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| ui::run_window(&ctx)));
            match window {
                Ok(Ok(())) => {}
                Ok(Err(e)) => eprintln!("Cannot open the window: {e}"),
                Err(_) => eprintln!("Cannot open the window: it crashed (see above)"),
            }
            shell.detach();
            release_memory();
            // Without a tray there is no way back to a closed window, so closing it quits.
            if cfg!(not(target_os = "linux")) {
                break;
            }
        }
        if shell.quitting() {
            break;
        }
        match commands.recv() {
            Ok(Command::Show) => open = true,
            Ok(Command::Quit) | Err(_) => break,
        }
    }

    #[cfg(unix)]
    single_instance::release();
    // Stops the MCP server and any worker threads.
    runtime.shutdown_timeout(Duration::from_secs(1));
}
