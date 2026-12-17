import { useState } from "react";
import { confirm } from "@tauri-apps/plugin-dialog";
import { Bookmark, Trash2 } from "lucide-react";
import { deleteSavedQuery, getSavedQueries, saveQuery } from "../lib/prefs";

interface Props {
  /** The text currently in the editor, saved when the user names it. */
  sql: string;
  onLoad: (sql: string) => void;
}

/** Named queries: pick one to load it, "Save" to store the editor text under a name. */
export function SavedQueries({ sql, onLoad }: Props) {
  const [list, setList] = useState(getSavedQueries);
  const [current, setCurrent] = useState<string | null>(null);
  const [naming, setNaming] = useState(false);
  const [draft, setDraft] = useState("");

  const startNaming = () => {
    setDraft(current ?? "");
    setNaming(true);
  };

  const save = () => {
    const name = draft.trim();
    if (!name) return;
    setList(saveQuery(name, sql));
    setCurrent(name.slice(0, 80));
    setNaming(false);
  };

  const remove = async () => {
    if (current === null) return;
    if (!(await confirm(`Delete the saved query "${current}"?`, { title: "Delete saved query", kind: "warning" }))) return;
    setList(deleteSavedQuery(current));
    setCurrent(null);
  };

  return (
    <div className="flex items-center gap-1 text-xs text-zinc-400">
      <Bookmark size={14} />
      {list.length > 0 && (
        <select
          aria-label="Saved queries"
          value={current ?? ""}
          onChange={(e) => {
            const found = list.find((q) => q.name === e.target.value);
            if (found) {
              onLoad(found.sql);
              setCurrent(found.name);
            }
          }}
          className="w-36 rounded border border-zinc-700 bg-zinc-900 px-1.5 py-1 text-zinc-200"
        >
          <option value="">Saved queries</option>
          {list.map((q) => (
            <option key={q.name} value={q.name}>
              {q.name}
            </option>
          ))}
        </select>
      )}
      {naming ? (
        <>
          <input
            autoFocus
            value={draft}
            onChange={(e) => setDraft(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === "Enter") save();
              if (e.key === "Escape") setNaming(false);
            }}
            placeholder="Query name"
            aria-label="Query name"
            maxLength={80}
            className="w-36 rounded border border-sky-600 bg-zinc-950 px-1.5 py-1 text-zinc-100 outline-none"
          />
          <button onClick={save} disabled={!draft.trim()} className="rounded border border-zinc-700 px-2 py-1 hover:bg-zinc-800 disabled:opacity-40">
            Save
          </button>
          <button onClick={() => setNaming(false)} className="rounded border border-zinc-700 px-2 py-1 hover:bg-zinc-800">
            Cancel
          </button>
        </>
      ) : (
        <>
          <button
            onClick={startNaming}
            disabled={!sql.trim()}
            title="Save this query under a name"
            className="rounded border border-zinc-700 px-2 py-1 hover:bg-zinc-800 disabled:opacity-40"
          >
            Save query
          </button>
          {current !== null && (
            <button
              onClick={() => void remove()}
              title="Delete the selected saved query"
              aria-label="Delete saved query"
              className="rounded border border-zinc-700 p-1 hover:bg-zinc-800"
            >
              <Trash2 size={14} />
            </button>
          )}
        </>
      )}
    </div>
  );
}
