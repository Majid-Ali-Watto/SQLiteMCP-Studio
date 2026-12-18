//! Icons as glyphs from egui's bundled fonts (no image assets to load or keep in memory).
//! A test checks every glyph exists, so none renders as a missing-character box.

pub const DATABASE: &str = "🗄";
pub const FOLDER_OPEN: &str = "🗁";
pub const REFRESH: &str = "🔄";
pub const SEARCH: &str = "🔍";
pub const CLOSE: &str = "🗙";
pub const PREV: &str = "⏴";
pub const NEXT: &str = "⏵";
pub const EXPANDED: &str = "⏷";
pub const COLLAPSED: &str = "⏵";
pub const MENU_UP: &str = "⏶";
pub const PLAY: &str = "▶";
pub const CLOCK: &str = "⏱";
pub const HISTORY: &str = "🕘";
pub const BOOKMARK: &str = "🔖";
pub const TRASH: &str = "🗑";
pub const COPY: &str = "🗐";
pub const CHECK: &str = "✔";
pub const KEY: &str = "🔑";
pub const TABLE: &str = "⊞";
pub const VIEW: &str = "👁";
pub const HIDDEN: &str = "🚫";
pub const SHIELD: &str = "🛡";
pub const WARNING: &str = "⚠";
pub const DOWNLOAD: &str = "⬇";
pub const SORT_ASC: &str = "⬆";
pub const SORT_DESC: &str = "⬇";
pub const CODE: &str = "📝";
pub const TOOLS: &str = "🔧";
pub const PLUS: &str = "➕";
pub const NEW_FILE: &str = "🗋";

#[cfg(test)]
pub const ALL: &[&str] = &[
    DATABASE,
    FOLDER_OPEN,
    REFRESH,
    SEARCH,
    CLOSE,
    PREV,
    NEXT,
    EXPANDED,
    COLLAPSED,
    MENU_UP,
    PLAY,
    CLOCK,
    HISTORY,
    BOOKMARK,
    TRASH,
    COPY,
    CHECK,
    KEY,
    TABLE,
    VIEW,
    HIDDEN,
    SHIELD,
    WARNING,
    DOWNLOAD,
    SORT_ASC,
    SORT_DESC,
    CODE,
    TOOLS,
    PLUS,
    NEW_FILE,
];
