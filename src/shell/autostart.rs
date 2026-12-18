//! "Start at login": a freedesktop autostart entry that runs the app with `--hidden`.
//! Same file name and format earlier versions wrote, so an existing choice is kept.

use super::paths::config_home;
use super::startup::HIDDEN_ARG;
use std::path::PathBuf;

const ENTRY_NAME: &str = "SQLiteMCP Studio";

fn entry_path() -> PathBuf {
    config_home()
        .join("autostart")
        .join(format!("{ENTRY_NAME}.desktop"))
}

pub fn is_enabled() -> bool {
    entry_path().is_file()
}

/// Turns the login entry on or off.
pub fn set_enabled(enabled: bool) -> std::io::Result<()> {
    let path = entry_path();
    if !enabled {
        return match std::fs::remove_file(&path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        };
    }
    let exe = std::env::current_exe()?;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(&path, entry(&exe.to_string_lossy()))
}

fn entry(exe: &str) -> String {
    // Desktop-entry Exec quoting: wrap in double quotes, escape `"`, `` ` ``, `$` and `\`.
    let mut quoted = String::from('"');
    for c in exe.chars() {
        if matches!(c, '"' | '`' | '$' | '\\') {
            quoted.push('\\');
        }
        quoted.push(c);
    }
    quoted.push('"');
    format!(
        "[Desktop Entry]\nType=Application\nVersion=1.0\nName={ENTRY_NAME}\n\
         Comment={ENTRY_NAME} startup script\nExec={quoted} {HIDDEN_ARG}\n\
         StartupNotify=false\nTerminal=false\n"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entry_starts_hidden_and_quotes_the_path() {
        let e = entry("/opt/my apps/sqlitemcp-studio");
        assert!(
            e.contains("Exec=\"/opt/my apps/sqlitemcp-studio\" --hidden\n"),
            "{e}"
        );
        assert!(entry("/a/$b").contains("Exec=\"/a/\\$b\""));
    }
}
