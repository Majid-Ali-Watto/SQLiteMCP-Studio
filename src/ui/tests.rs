//! The window's logic driven headlessly: a real `App` with a real backend and a temp-file
//! database, rendered frame by frame into an egui context without a screen.

use super::app::App;
use super::backend::Backend;
use super::icons;
use super::prefs::{Prefs, Tab};
use super::sidebar::SidebarEvent;
use crate::domain::{Maintenance, ObjectKind, Snippet};
use crate::mcp::McpRuntime;
use crate::shell::{Shell, UiEvent};
use crate::state::new_shared_state;
use eframe::egui;
use std::time::{Duration, Instant};

struct Harness {
    ctx: egui::Context,
    app: App,
    shell: Shell,
    _rt: tokio::runtime::Runtime,
    _dir: tempfile::TempDir,
    db_path: String,
}

impl Harness {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("shop.db");
        let conn = rusqlite::Connection::open(&db_path).unwrap();
        conn.execute_batch(
            "CREATE TABLE items (id INTEGER PRIMARY KEY, name TEXT NOT NULL);
             INSERT INTO items (name) VALUES ('apple'), ('pear'), ('plum');
             CREATE TABLE notes (body TEXT);
             CREATE VIEW item_names AS SELECT name FROM items;",
        )
        .unwrap();
        drop(conn);

        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .unwrap();
        let ctx = egui::Context::default();
        super::theme::apply(&ctx);
        let mcp = McpRuntime::with_token(0, "t".into(), dir.path().join("mcp-token"));
        let shell = Shell::for_tests();
        shell.attach(ctx.clone());
        let backend = Backend::new(
            new_shared_state(),
            mcp,
            rt.handle().clone(),
            ctx.clone(),
            None,
        );
        let app = App::new(backend, shell.clone(), Prefs::in_memory());
        Self {
            ctx,
            app,
            shell,
            _rt: rt,
            _dir: dir,
            db_path: db_path.to_string_lossy().into_owned(),
        }
    }

    fn frame(&mut self) {
        self.frame_with(Vec::new());
    }

    fn frame_with(&mut self, events: Vec<egui::Event>) {
        let input = egui::RawInput {
            events,
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1400.0, 880.0),
            )),
            ..Default::default()
        };
        let app = &mut self.app;
        let mut out = self.ctx.run_ui(input, |ui| {
            app.update(ui.ctx());
            app.ui(ui);
        });
        // No GPU here: textures are not uploaded anywhere.
        out.textures_delta.clear();
    }

    /// Renders frames until `done` holds (background jobs finish on worker threads).
    fn until(&mut self, what: &str, done: impl Fn(&App) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            self.frame();
            if done(&self.app) {
                return;
            }
            assert!(Instant::now() < deadline, "timed out waiting for: {what}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn open_db(&mut self) {
        let path = self.db_path.clone();
        self.app.open_paths_for_test(vec![path]);
        self.until("database loaded", |a| {
            a.workspace().schema().is_some() && a.browser().total_rows().is_some()
        });
    }
}

#[test]
fn opening_a_database_shows_its_first_table() {
    let mut h = Harness::new();
    h.frame();
    assert!(h.app.workspace().dbs.is_empty());
    h.open_db();
    let ws = h.app.workspace();
    assert_eq!(ws.dbs.len(), 1);
    assert_eq!(ws.dbs[0].alias, "shop");
    assert_eq!(ws.selected(), Some("items"));
    assert_eq!(ws.schema().unwrap().views[0].name, "item_names");
    assert_eq!(h.app.browser().total_rows(), Some(3));
}

#[test]
fn a_write_in_the_sql_editor_refreshes_the_data_browser() {
    let mut h = Harness::new();
    h.open_db();
    let id = h.app.workspace().active.unwrap();
    let editor = h.app.editor_mut(id).unwrap();
    editor.set_text("INSERT INTO items (name) VALUES ('fig')");
    h.app.run_sql(id);
    h.until("insert applied and data reloaded", |a| {
        a.browser().total_rows() == Some(4)
    });
    let editor = h.app.editor_mut(id).unwrap();
    assert!(!editor.running());
    assert_eq!(editor.result().unwrap().rows_affected, 1);
    assert_eq!(editor.row_count(), None, "statements report no row count");
}

#[test]
fn sql_errors_are_shown_in_the_editor() {
    let mut h = Harness::new();
    h.open_db();
    let id = h.app.workspace().active.unwrap();
    h.app.editor_mut(id).unwrap().set_text("SELECT * FROM nope");
    h.app.run_sql(id);
    let deadline = Instant::now() + Duration::from_secs(5);
    while h.app.editor_mut(id).unwrap().error().is_none() {
        assert!(Instant::now() < deadline);
        h.frame();
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(h
        .app
        .editor_mut(id)
        .unwrap()
        .error()
        .unwrap()
        .contains("nope"));
}

#[test]
fn closing_the_last_database_empties_the_workspace() {
    let mut h = Harness::new();
    h.open_db();
    let id = h.app.workspace().active.unwrap();
    h.app.close_for_test(id);
    h.until("closed", |a| a.workspace().dbs.is_empty());
    assert_eq!(h.app.workspace().active, None);
}

#[test]
fn mcp_writes_show_a_toast_and_refresh() {
    let mut h = Harness::new();
    h.open_db();
    h.shell.notify(UiEvent::McpWrite(crate::mcp::McpWrite {
        database: "shop".into(),
        sql: "DELETE   FROM items\n WHERE id = 1".into(),
        rows_affected: 1,
    }));
    h.frame();
    assert_eq!(
        h.app.toasts().texts(),
        ["MCP wrote to shop (1 row): DELETE FROM items WHERE id = 1"]
    );
}

impl Harness {
    fn has_toast(&self, text: &str) -> bool {
        self.app.toasts().texts().iter().any(|t| t.contains(text))
    }

    fn table_names(&self) -> Vec<String> {
        self.app
            .workspace()
            .schema()
            .map(|s| s.tables.iter().map(|t| t.name.clone()).collect())
            .unwrap_or_default()
    }
}

#[test]
fn sidebar_templates_and_create_statements_go_to_the_editor() {
    let mut h = Harness::new();
    h.open_db();
    let id = h.app.workspace().active.unwrap();
    h.app
        .sidebar_event_for_test(SidebarEvent::Snippet("items".into(), Snippet::Select));
    assert_eq!(h.app.tab(), Tab::Sql);
    h.until("template inserted", |a| {
        a.editor(id).unwrap().text().contains("FROM \"items\"")
    });
    // The untouched starter text was replaced, not appended to.
    assert!(!h.app.editor(id).unwrap().text().contains("sqlite_master"));
    h.app.sidebar_event_for_test(SidebarEvent::OpenInEditor(
        "CREATE TABLE notes (body TEXT);".into(),
    ));
    h.frame();
    let text = h.app.editor(id).unwrap().text();
    assert!(text.starts_with("SELECT \"id\", \"name\""));
    assert!(text.ends_with("CREATE TABLE notes (body TEXT);\n"));
    // A view only gets SELECT; anything else is reported.
    h.app
        .sidebar_event_for_test(SidebarEvent::Snippet("item_names".into(), Snippet::Delete));
    h.until("error toast", |a| {
        a.toasts().texts().iter().any(|t| t.contains("only SELECT"))
    });
}

#[test]
fn rename_empty_and_drop_from_the_sidebar() {
    let mut h = Harness::new();
    h.open_db();
    h.app
        .sidebar_event_for_test(SidebarEvent::Rename("items".into()));
    h.app.rename_for_test("products");
    // The schema reloads in its own background job, so wait for it too, not only the selection.
    h.until("renamed, selected and schema reloaded", |a| {
        a.workspace().selected() == Some("products")
            && a.browser().total_rows() == Some(3)
            && a.workspace()
                .schema()
                .is_some_and(|s| s.tables.iter().any(|t| t.name == "products"))
    });
    assert!(!h.table_names().contains(&"items".to_string()));
    assert!(h.has_toast("Renamed items to products"));

    h.app
        .sidebar_event_for_test(SidebarEvent::Empty("products".into()));
    let ctx = h.ctx.clone();
    h.app.confirm_for_test(&ctx);
    h.until("emptied", |a| a.browser().total_rows() == Some(0));
    assert!(h.has_toast("Deleted 3 rows from products"));

    h.app
        .sidebar_event_for_test(SidebarEvent::Drop(ObjectKind::Table, "notes".into()));
    h.app.confirm_for_test(&ctx);
    h.until("dropped", |a| {
        a.workspace()
            .schema()
            .is_some_and(|s| s.tables.iter().all(|t| t.name != "notes"))
    });
    assert!(h.has_toast("Dropped table notes"));
}

#[test]
fn maintenance_reports_its_result() {
    let mut h = Harness::new();
    h.open_db();
    let id = h.app.workspace().active.unwrap();
    for op in [
        Maintenance::IntegrityCheck,
        Maintenance::Optimize,
        Maintenance::Vacuum,
    ] {
        h.app.sidebar_event_for_test(SidebarEvent::Maintain(id, op));
    }
    h.until("three reports", |a| {
        let t = a.toasts().texts();
        t.iter().any(|t| t.contains("Integrity check passed"))
            && t.iter().any(|t| t.contains("Statistics updated"))
            && t.iter().any(|t| t.contains("Vacuum done"))
    });
}

#[test]
fn rows_are_added_with_the_form_and_deleted_by_key() {
    let mut h = Harness::new();
    h.open_db();
    let info = h.app.workspace().selected_info().unwrap().clone();
    h.app.with_browser(|b, _| {
        b.open_form(&info);
        b.form_mut().unwrap().set("name", "fig", false);
    });
    h.app.with_browser(|b, cx| b.submit_form(cx));
    h.until("row added", |a| a.browser().total_rows() == Some(4));
    assert!(h.has_toast("Row added"));

    h.app
        .with_browser(|b, cx| b.delete_row_for_test(cx, 0))
        .unwrap();
    h.until("row deleted", |a| a.browser().total_rows() == Some(3));
    assert!(h.has_toast("Row deleted"));
}

#[test]
fn new_databases_are_created_and_opened() {
    let mut h = Harness::new();
    let path = h._dir.path().join("fresh.db");
    h.app.create_for_test(path.to_string_lossy().into_owned());
    h.until("created", |a| a.workspace().dbs.len() == 1);
    assert_eq!(h.app.workspace().dbs[0].alias, "fresh");
    assert!(path.exists());
    // Creating over an existing file is refused.
    h.app.create_for_test(path.to_string_lossy().into_owned());
    h.until("refused", |a| {
        a.toasts()
            .texts()
            .iter()
            .any(|t| t.contains("already exists"))
    });
}

#[test]
fn close_others_keeps_one_database() {
    let mut h = Harness::new();
    h.open_db();
    let keep = h.app.workspace().active.unwrap();
    let other = h._dir.path().join("other.db");
    h.app.create_for_test(other.to_string_lossy().into_owned());
    h.until("two open", |a| a.workspace().dbs.len() == 2);
    h.app
        .sidebar_event_for_test(SidebarEvent::CloseOthers(keep));
    h.until("one left", |a| a.workspace().dbs.len() == 1);
    assert_eq!(h.app.workspace().active, Some(keep));
}

/// Right-clicks at `pos` and reports whether a menu opened (then closes it).
fn right_click_opens_menu(h: &mut Harness, pos: egui::Pos2) -> bool {
    let button = |pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Secondary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    h.frame_with(vec![egui::Event::PointerMoved(pos)]);
    h.frame_with(vec![button(true)]);
    h.frame_with(vec![button(false)]);
    h.frame();
    let open = egui::Popup::is_any_open(&h.ctx);
    h.frame_with(vec![egui::Event::Key {
        key: egui::Key::Escape,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    }]);
    h.frame();
    open
}

#[test]
fn right_click_menus_open_on_the_sidebar_and_grid() {
    let mut h = Harness::new();
    h.open_db();
    h.frame();
    // Sidebar: databases, then tables and views; the grid's header and first rows.
    let sidebar = (60..400)
        .step_by(12)
        .filter(|&y| right_click_opens_menu(&mut h, egui::pos2(120.0, y as f32)))
        .count();
    assert!(sidebar >= 4, "only {sidebar} sidebar rows had a menu");
    let grid = (100..260)
        .step_by(14)
        .filter(|&y| right_click_opens_menu(&mut h, egui::pos2(500.0, y as f32)))
        .count();
    assert!(grid >= 3, "only {grid} grid rows had a menu");
}

#[test]
fn every_icon_glyph_exists_in_the_bundled_fonts() {
    let ctx = egui::Context::default();
    ctx.run_ui(egui::RawInput::default(), |_| {})
        .textures_delta
        .clear();
    assert!(
        ctx.fonts_mut(|f| f.has_glyph(&egui::FontId::proportional(14.0), 'A')),
        "fonts not loaded"
    );
    let missing: Vec<String> = icons::ALL
        .iter()
        .filter(|g| {
            let c = g.chars().next().unwrap_or(' ');
            let font = egui::FontId::proportional(14.0);
            // Fallback fonts load on first use.
            ctx.fonts_mut(|f| {
                f.layout_no_wrap(g.to_string(), font.clone(), egui::Color32::WHITE);
                !f.has_glyph(&font, c)
            })
        })
        .map(|g| format!("{g} U+{:04X}", g.chars().next().unwrap_or(' ') as u32))
        .collect();
    assert!(
        missing.is_empty(),
        "glyphs missing from the fonts: {missing:?}"
    );
}
