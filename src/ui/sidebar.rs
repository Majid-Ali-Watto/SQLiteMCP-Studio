//! Left side: the open databases, then the active database's tables, views and indexes.
//! Every row has a right-click menu; the sidebar only reports what was chosen.

use super::icons;
use super::theme::*;
use super::widgets::{badge, icon_button};
use crate::domain::{IndexInfo, Maintenance, ObjectKind, Schema, Snippet, TableInfo};
use crate::export::Format;
use crate::state::OpenDbInfo;
use eframe::egui::{self, Color32, CornerRadius, RichText, Sense, Ui};
use std::collections::HashSet;

/// What the user asked for in the sidebar. Events about a table, view or index refer to the
/// active database (the only one whose schema is listed).
#[derive(Debug, Clone, PartialEq)]
pub enum SidebarEvent {
    Activate(u32),
    NewQuery(u32),
    Refresh(u32),
    Close(u32),
    CloseOthers(u32),
    CloseAll,
    /// Something was copied to the clipboard; the text says what.
    Copied(&'static str),
    Reveal(String),
    SetAccess {
        id: u32,
        exposed: bool,
        read_only: bool,
    },
    Maintain(u32, Maintenance),
    Select(String),
    Snippet(String, Snippet),
    /// Put this SQL in the editor.
    OpenInEditor(String),
    Export(String, Format),
    Rename(String),
    Empty(String),
    Drop(ObjectKind, String),
}

pub struct Sidebar {
    tables_open: bool,
    views_open: bool,
    indexes_open: bool,
    expanded: HashSet<String>,
    /// Only objects whose name contains this (case-insensitive) are listed.
    filter: String,
}

impl Default for Sidebar {
    fn default() -> Self {
        Self {
            tables_open: true,
            views_open: true,
            indexes_open: false,
            expanded: HashSet::new(),
            filter: String::new(),
        }
    }
}

/// Whether `name` passes the sidebar filter.
pub fn matches_filter(name: &str, filter: &str) -> bool {
    let f = filter.trim();
    f.is_empty() || name.to_lowercase().contains(&f.to_lowercase())
}

/// A menu entry; true when clicked (the menu then closes by itself).
fn item(ui: &mut Ui, text: &str) -> bool {
    ui.button(text).clicked()
}

fn copy(ui: &Ui, text: &str, what: &'static str, event: &mut Option<SidebarEvent>) {
    ui.ctx().copy_text(text.to_string());
    *event = Some(SidebarEvent::Copied(what));
}

/// Right-click menu of an open database.
fn db_menu(ui: &mut Ui, db: &OpenDbInfo, count: usize, event: &mut Option<SidebarEvent>) {
    use SidebarEvent::*;
    let id = db.id;
    ui.label(RichText::new(&db.alias).strong().color(ZINC_300));
    ui.separator();
    if item(ui, &format!("{} Open", icons::DATABASE)) {
        *event = Some(Activate(id));
    }
    if item(ui, &format!("{} New SQL query", icons::CODE)) {
        *event = Some(NewQuery(id));
    }
    if item(ui, &format!("{} Refresh", icons::REFRESH)) {
        *event = Some(Refresh(id));
    }
    ui.separator();
    if item(ui, &format!("{} Copy path", icons::COPY)) {
        copy(ui, &db.info.path, "Path", event);
    }
    if item(ui, &format!("{} Show in file manager", icons::FOLDER_OPEN)) {
        *event = Some(Reveal(db.info.path.clone()));
    }
    ui.separator();
    ui.menu_button(format!("{} MCP access", icons::SHIELD), |ui| {
        if ui
            .radio(!db.mcp_exposed, "Hidden from MCP clients")
            .clicked()
        {
            *event = Some(SetAccess {
                id,
                exposed: false,
                read_only: true,
            });
        }
        if ui
            .radio(db.mcp_exposed && db.mcp_read_only, "Shared, read-only")
            .clicked()
        {
            *event = Some(SetAccess {
                id,
                exposed: true,
                read_only: true,
            });
        }
        if ui
            .radio(db.mcp_exposed && !db.mcp_read_only, "Shared, read-write…")
            .clicked()
        {
            *event = Some(SetAccess {
                id,
                exposed: true,
                read_only: false,
            });
        }
    });
    ui.menu_button(format!("{} Maintenance", icons::TOOLS), |ui| {
        if item(ui, "Check integrity") {
            *event = Some(Maintain(id, Maintenance::IntegrityCheck));
        }
        if item(ui, "Optimize (update statistics)") {
            *event = Some(Maintain(id, Maintenance::Optimize));
        }
        if item(ui, "Vacuum (compact the file)") {
            *event = Some(Maintain(id, Maintenance::Vacuum));
        }
    });
    ui.separator();
    if item(ui, &format!("{} Close", icons::CLOSE)) {
        *event = Some(Close(id));
    }
    if ui
        .add_enabled(count > 1, egui::Button::new("Close others"))
        .clicked()
    {
        *event = Some(CloseOthers(id));
    }
    if item(ui, "Close all") {
        *event = Some(CloseAll);
    }
}

/// Right-click menu of a table or view.
fn object_menu(
    ui: &mut Ui,
    info: &TableInfo,
    open: bool,
    event: &mut Option<SidebarEvent>,
    toggle: &mut bool,
) {
    let name = &info.name;
    let is_table = info.kind != "view";
    let kind = info.object_kind();
    if item(ui, &format!("{} Open data", icons::TABLE)) {
        *event = Some(SidebarEvent::Select(name.clone()));
    }
    if item(
        ui,
        if open {
            "Collapse columns"
        } else {
            "Expand columns"
        },
    ) {
        *toggle = true;
    }
    ui.menu_button(format!("{} SQL template", icons::CODE), |ui| {
        let kinds: &[(&str, Snippet)] = if is_table {
            &[
                ("SELECT", Snippet::Select),
                ("INSERT", Snippet::Insert),
                ("UPDATE", Snippet::Update),
                ("DELETE", Snippet::Delete),
            ]
        } else {
            &[("SELECT", Snippet::Select)]
        };
        for (label, k) in kinds {
            if item(ui, label) {
                *event = Some(SidebarEvent::Snippet(name.clone(), *k));
            }
        }
    });
    if let Some(sql) = &info.sql {
        if item(ui, "Show CREATE statement") {
            *event = Some(SidebarEvent::OpenInEditor(format!("{sql};")));
        }
    }
    ui.separator();
    if item(ui, &format!("{} Copy name", icons::COPY)) {
        copy(ui, name, "Name", event);
    }
    if let Some(sql) = &info.sql {
        if item(ui, "Copy CREATE statement") {
            copy(ui, &format!("{sql};"), "CREATE statement", event);
        }
    }
    ui.menu_button(format!("{} Export", icons::DOWNLOAD), |ui| {
        if item(ui, "CSV…") {
            *event = Some(SidebarEvent::Export(name.clone(), Format::Csv));
        }
        if item(ui, "JSON…") {
            *event = Some(SidebarEvent::Export(name.clone(), Format::Json));
        }
    });
    ui.separator();
    if is_table {
        if item(ui, "Rename…") {
            *event = Some(SidebarEvent::Rename(name.clone()));
        }
        if item(ui, "Delete all rows…") {
            *event = Some(SidebarEvent::Empty(name.clone()));
        }
    }
    let drop = RichText::new(format!("{} Drop {}…", icons::TRASH, kind.label())).color(RED_400);
    if ui.button(drop).clicked() {
        *event = Some(SidebarEvent::Drop(kind, name.clone()));
    }
}

fn index_menu(ui: &mut Ui, index: &IndexInfo, event: &mut Option<SidebarEvent>) {
    if item(ui, &format!("{} Copy name", icons::COPY)) {
        copy(ui, &index.name, "Name", event);
    }
    if let Some(sql) = &index.sql {
        if item(ui, "Copy CREATE statement") {
            copy(ui, &format!("{sql};"), "CREATE statement", event);
        }
        if item(ui, "Show CREATE statement") {
            *event = Some(SidebarEvent::OpenInEditor(format!("{sql};")));
        }
        ui.separator();
        let drop = RichText::new(format!("{} Drop index…", icons::TRASH)).color(RED_400);
        if ui.button(drop).clicked() {
            *event = Some(SidebarEvent::Drop(ObjectKind::Index, index.name.clone()));
        }
    }
}

/// MCP access of one database, as a glyph, color and tooltip.
pub fn access_badge(db: &OpenDbInfo) -> (&'static str, Color32, &'static str) {
    if !db.mcp_exposed {
        (icons::HIDDEN, ZINC_500, "Hidden from MCP clients")
    } else if db.mcp_read_only {
        (
            icons::SHIELD,
            EMERALD_400,
            "Shared with MCP clients (read-only)",
        )
    } else {
        (
            icons::WARNING,
            AMBER_400,
            "Shared with MCP clients (read-write)",
        )
    }
}

/// A full-width clickable row, highlighted when selected or hovered. The row's own click
/// area sits under its contents, so buttons inside it still get their clicks. `add` is told
/// whether the pointer is over the row.
fn row(ui: &mut Ui, selected: bool, add: impl FnOnce(&mut Ui, bool)) -> egui::Response {
    ui.scope_builder(egui::UiBuilder::new().sense(Sense::click()), |ui| {
        // contains_pointer, not hovered: the row stays "hovered" while over its buttons.
        let hovered = ui.response().contains_pointer();
        let fill = if selected {
            SKY_SELECTED
        } else if hovered {
            ZINC_800.linear_multiply(0.7)
        } else {
            Color32::TRANSPARENT
        };
        egui::Frame::new()
            .fill(fill)
            .corner_radius(CornerRadius::ZERO)
            .inner_margin(egui::Margin {
                left: 12,
                right: 4,
                top: 1,
                bottom: 1,
            })
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| add(ui, hovered));
            });
    })
    .response
}

impl Sidebar {
    pub fn show(
        &mut self,
        ui: &mut Ui,
        dbs: &[OpenDbInfo],
        active: Option<u32>,
        schema: Option<&Schema>,
        selected: Option<&str>,
    ) -> Option<SidebarEvent> {
        let mut event = None;
        if !dbs.is_empty() {
            egui::Panel::top("db-list")
                .resizable(false)
                .frame(egui::Frame::new().inner_margin(egui::Margin::symmetric(0, 4)))
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    ui.horizontal(|ui| {
                        ui.add_space(12.0);
                        ui.label(
                            RichText::new("DATABASES")
                                .size(SMALL)
                                .strong()
                                .color(ZINC_400),
                        );
                        ui.label(
                            RichText::new(dbs.len().to_string())
                                .size(SMALL)
                                .color(ZINC_600),
                        );
                    });
                    egui::ScrollArea::vertical()
                        .id_salt("db-list-scroll")
                        .max_height(208.0)
                        .show(ui, |ui| {
                            for db in dbs {
                                let is_active = Some(db.id) == active;
                                let mut close = false;
                                let r = row(ui, is_active, |ui, hovered| {
                                    let (glyph, color, tip) = access_badge(db);
                                    ui.label(
                                        RichText::new(icons::DATABASE)
                                            .size(SMALL)
                                            .color(if is_active { SKY_300 } else { ZINC_500 }),
                                    );
                                    let name = RichText::new(&db.alias).color(if is_active {
                                        SKY_100
                                    } else {
                                        ZINC_200
                                    });
                                    let name = if is_active { name.strong() } else { name };
                                    ui.add(egui::Label::new(name).truncate().selectable(false))
                                        .on_hover_text(&db.info.path);
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            // Like before: the close button shows on hover.
                                            let close_tip = format!("Close {}", db.alias);
                                            if hovered {
                                                close = icon_button(ui, icons::CLOSE, &close_tip)
                                                    .clicked();
                                            } else {
                                                ui.add_space(ui.spacing().interact_size.y);
                                            }
                                            ui.label(RichText::new(glyph).size(SMALL).color(color))
                                                .on_hover_text(tip);
                                        },
                                    );
                                });
                                if close {
                                    event = Some(SidebarEvent::Close(db.id));
                                } else if r.clicked() {
                                    event = Some(SidebarEvent::Activate(db.id));
                                }
                                r.context_menu(|ui| db_menu(ui, db, dbs.len(), &mut event));
                            }
                        });
                });
        }

        egui::CentralPanel::no_frame().show(ui, |ui| {
            let Some(schema) = schema else {
                egui::Frame::new()
                    .inner_margin(egui::Margin::same(16))
                    .show(ui, |ui| {
                        ui.label(
                            RichText::new("Open a database to see its schema.").color(ZINC_500),
                        );
                    });
                return;
            };
            let filter = self.filter.clone();
            egui::Frame::new()
                .inner_margin(egui::Margin {
                    left: 12,
                    right: 8,
                    top: 8,
                    bottom: 0,
                })
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(icons::SEARCH).size(SMALL).color(ZINC_500));
                        let clear_w = if self.filter.is_empty() { 0.0 } else { 22.0 };
                        ui.add(
                            egui::TextEdit::singleline(&mut self.filter)
                                .hint_text("Filter tables")
                                .desired_width(ui.available_width() - clear_w),
                        );
                        if !self.filter.is_empty()
                            && icon_button(ui, icons::CLOSE, "Clear filter").clicked()
                        {
                            self.filter.clear();
                        }
                    });
                });
            let tables: Vec<&TableInfo> = schema
                .tables
                .iter()
                .filter(|t| matches_filter(&t.name, &filter))
                .collect();
            let views: Vec<&TableInfo> = schema
                .views
                .iter()
                .filter(|t| matches_filter(&t.name, &filter))
                .collect();
            let indexes: Vec<&IndexInfo> = schema
                .indexes
                .iter()
                .filter(|i| matches_filter(&i.name, &filter) || matches_filter(&i.table, &filter))
                .collect();
            egui::ScrollArea::vertical()
                .id_salt("schema-scroll")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.add_space(8.0);
                    ui.spacing_mut().item_spacing.y = 0.0;
                    if section(ui, "TABLES", tables.len(), &mut self.tables_open) {
                        for t in tables {
                            if let Some(e) = self.object(ui, t, selected == Some(t.name.as_str())) {
                                event = Some(e);
                            }
                        }
                    }
                    if section(ui, "VIEWS", views.len(), &mut self.views_open) {
                        for t in views {
                            if let Some(e) = self.object(ui, t, selected == Some(t.name.as_str())) {
                                event = Some(e);
                            }
                        }
                    }
                    if section(ui, "INDEXES", indexes.len(), &mut self.indexes_open) {
                        for i in indexes {
                            let r = row(ui, false, |ui, _| {
                                ui.add_space(20.0);
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(&i.name).font(mono(MONO)).color(ZINC_400),
                                    )
                                    .truncate()
                                    .selectable(false),
                                );
                                ui.label(
                                    RichText::new(format!("on {}", i.table))
                                        .font(mono(MONO))
                                        .color(ZINC_600),
                                );
                                if i.unique {
                                    badge(ui, "UNIQUE", false);
                                }
                            });
                            r.context_menu(|ui| index_menu(ui, i, &mut event));
                            if let Some(sql) = &i.sql {
                                r.on_hover_text(sql);
                            }
                        }
                    }
                });
        });
        event
    }

    fn object(&mut self, ui: &mut Ui, info: &TableInfo, selected: bool) -> Option<SidebarEvent> {
        let open = self.expanded.contains(&info.name);
        let mut toggle = false;
        let r = row(ui, selected, |ui, _| {
            let arrow = if open {
                icons::EXPANDED
            } else {
                icons::COLLAPSED
            };
            let tip = if open {
                "Collapse columns"
            } else {
                "Expand columns"
            };
            toggle = icon_button(ui, arrow, tip).clicked();
            let (glyph, color) = if info.kind == "view" {
                (icons::VIEW, VIOLET_400)
            } else {
                (icons::TABLE, SKY_400)
            };
            ui.label(RichText::new(glyph).size(SMALL).color(color));
            let name = RichText::new(&info.name).color(if selected { SKY_200 } else { ZINC_200 });
            let name = if selected { name.strong() } else { name };
            ui.add(egui::Label::new(name).truncate().selectable(false));
        });
        let r = r.on_hover_text(format!("Open {}", info.name));
        let mut event = None;
        r.context_menu(|ui| object_menu(ui, info, open, &mut event, &mut toggle));
        if toggle {
            if open {
                self.expanded.remove(&info.name);
            } else {
                self.expanded.insert(info.name.clone());
            }
        } else if r.clicked() {
            event = Some(SidebarEvent::Select(info.name.clone()));
        }
        if open {
            for c in &info.columns {
                let r = row(ui, false, |ui, _| {
                    ui.add_space(28.0);
                    let key = if c.pk > 0 { icons::KEY } else { " " };
                    ui.label(RichText::new(key).size(10.0).color(AMBER_400));
                    ui.add(
                        egui::Label::new(RichText::new(&c.name).font(mono(MONO)).color(ZINC_300))
                            .truncate(),
                    );
                    let ty = if c.data_type.is_empty() {
                        "ANY"
                    } else {
                        &c.data_type
                    };
                    ui.label(RichText::new(ty).font(mono(MONO)).color(ZINC_500));
                    if c.pk > 0 {
                        badge(ui, "PK", true);
                    }
                    if c.not_null && c.pk == 0 {
                        badge(ui, "NN", false);
                    }
                });
                r.context_menu(|ui| {
                    if item(ui, &format!("{} Copy column name", icons::COPY)) {
                        copy(ui, &c.name, "Column name", &mut event);
                    }
                });
            }
            for f in &info.foreign_keys {
                ui.horizontal(|ui| {
                    ui.add_space(40.0);
                    let to = f.to.as_deref().map(|t| format!(".{t}")).unwrap_or_default();
                    ui.add(
                        egui::Label::new(
                            RichText::new(format!("FK {} → {}{to}", f.from, f.table))
                                .font(mono(MONO))
                                .color(ZINC_500),
                        )
                        .truncate(),
                    );
                });
            }
        }
        event
    }
}

/// A collapsible section header. Returns whether its body should be drawn; draws "none" itself
/// when it is open but empty.
fn section(ui: &mut Ui, title: &str, count: usize, open: &mut bool) -> bool {
    let arrow = if *open {
        icons::EXPANDED
    } else {
        icons::COLLAPSED
    };
    let r = row(ui, false, |ui, _| {
        ui.label(RichText::new(arrow).size(SMALL).color(ZINC_400));
        ui.label(RichText::new(title).size(SMALL).strong().color(ZINC_400));
        ui.label(RichText::new(count.to_string()).size(SMALL).color(ZINC_600));
    });
    if r.clicked() {
        *open = !*open;
    }
    ui.add_space(2.0);
    if *open && count == 0 {
        ui.horizontal(|ui| {
            ui.add_space(32.0);
            ui.label(RichText::new("none").size(SMALL).color(ZINC_600));
        });
    }
    *open && count > 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filter_is_case_insensitive_and_empty_matches_all() {
        assert!(matches_filter("Orders", ""));
        assert!(matches_filter("Orders", "  "));
        assert!(matches_filter("Orders", "ord"));
        assert!(matches_filter("order_items", "ITEM"));
        assert!(!matches_filter("users", "ord"));
    }
}
