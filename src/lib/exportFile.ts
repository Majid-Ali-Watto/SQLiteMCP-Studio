import { save } from "@tauri-apps/plugin-dialog";

export type ExportFormat = "csv" | "json";

/** Asks where to save an export. Returns null when the user cancels. */
export async function pickExportPath(baseName: string, format: ExportFormat): Promise<string | null> {
  const safe = baseName.replace(/[^\w.-]+/g, "_") || "export";
  return save({
    defaultPath: `${safe}.${format}`,
    filters: [{ name: format.toUpperCase(), extensions: [format] }],
  });
}
