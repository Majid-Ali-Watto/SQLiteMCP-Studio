import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { SqlEditor } from "./SqlEditor";

const mocks = vi.hoisted(() => ({
  api: { runSqlQuery: vi.fn(), exportRows: vi.fn() },
  save: vi.fn(),
  confirm: vi.fn(),
}));
vi.mock("../lib/api", () => ({ api: mocks.api }));
vi.mock("@tauri-apps/plugin-dialog", () => ({ save: mocks.save, confirm: mocks.confirm }));
// CodeMirror needs a real layout engine; a textarea stands in for it.
vi.mock("@uiw/react-codemirror", () => ({
  default: ({
    value,
    onChange,
    onStatistics,
  }: {
    value: string;
    onChange: (v: string) => void;
    onStatistics?: (s: { selectionCode: string }) => void;
  }) => (
    <textarea
      aria-label="sql"
      value={value}
      onChange={(e) => onChange(e.target.value)}
      onSelect={(e) => {
        const t = e.currentTarget;
        onStatistics?.({ selectionCode: t.value.slice(t.selectionStart, t.selectionEnd) });
      }}
    />
  ),
}));

const result = {
  columns: ["id", "name"],
  rows: [[1, "ann"]],
  rows_affected: 0,
  execution_time_ms: 1,
  truncated: false,
  returns_rows: true,
};

function renderEditor(notify = vi.fn()) {
  render(<SqlEditor dbId={1} schema={null} onRowCount={() => undefined} onMutated={() => undefined} notify={notify} />);
  return notify;
}

async function runQuery(sql: string) {
  const box = screen.getByLabelText("sql");
  await userEvent.clear(box);
  await userEvent.type(box, sql);
  await userEvent.click(screen.getByText("Run"));
}

beforeEach(() => {
  vi.clearAllMocks();
  localStorage.clear();
  mocks.api.runSqlQuery.mockResolvedValue(result);
});

describe("SqlEditor", () => {
  it("keeps a history of successful queries and loads one back into the editor", async () => {
    renderEditor();
    expect(screen.queryByLabelText("Query history")).not.toBeInTheDocument();
    await runQuery("SELECT 1");
    await runQuery("SELECT 2");
    const history = await screen.findByLabelText("Query history");
    expect(Array.from(history.querySelectorAll("option")).map((o) => o.textContent)).toEqual([
      "History",
      "SELECT 2",
      "SELECT 1",
      "Clear history",
    ]);
    await userEvent.selectOptions(history, "SELECT 1");
    expect(screen.getByLabelText("sql")).toHaveValue("SELECT 1");

    await userEvent.selectOptions(history, "Clear history");
    expect(screen.queryByLabelText("Query history")).not.toBeInTheDocument();
  });

  it("does not record queries that failed", async () => {
    mocks.api.runSqlQuery.mockRejectedValue(new Error("syntax error"));
    renderEditor();
    await runQuery("SELEC 1");
    expect(await screen.findByText("syntax error")).toBeInTheDocument();
    expect(screen.queryByLabelText("Query history")).not.toBeInTheDocument();
  });

  it("exports the current result rows", async () => {
    mocks.save.mockResolvedValue("/tmp/query-result.json");
    mocks.api.exportRows.mockResolvedValue(1);
    const notify = renderEditor();
    expect(screen.queryByTitle("Export as JSON")).not.toBeInTheDocument();
    await runQuery("SELECT 1");
    await userEvent.click(await screen.findByTitle("Export as JSON"));
    await waitFor(() =>
      expect(mocks.api.exportRows).toHaveBeenCalledWith(["id", "name"], [[1, "ann"]], "/tmp/query-result.json", "json"),
    );
    expect(notify).toHaveBeenCalledWith("success", "Exported 1 row to /tmp/query-result.json");
  });

  it("saves a query under a name, loads it later, overwrites and deletes it", async () => {
    mocks.confirm.mockResolvedValue(true);
    renderEditor();
    const box = screen.getByLabelText("sql");
    await userEvent.clear(box);
    await userEvent.type(box, "SELECT 1");
    await userEvent.click(screen.getByText("Save query"));
    await userEvent.type(screen.getByLabelText("Query name"), "first{Enter}");
    const saved = await screen.findByLabelText("Saved queries");
    expect(saved).toHaveValue("first");

    await userEvent.clear(box);
    await userEvent.type(box, "SELECT 2");
    await userEvent.selectOptions(saved, "");
    await userEvent.selectOptions(saved, "first");
    expect(box).toHaveValue("SELECT 1");

    // Saving under the same name replaces it.
    await userEvent.clear(box);
    await userEvent.type(box, "SELECT 3");
    await userEvent.click(screen.getByText("Save query"));
    expect(screen.getByLabelText("Query name")).toHaveValue("first");
    await userEvent.click(screen.getByText("Save"));
    expect(JSON.parse(localStorage.getItem("sqlitemcp-studio.prefs") ?? "{}").savedQueries).toEqual([
      { name: "first", sql: "SELECT 3" },
    ]);

    await userEvent.click(screen.getByLabelText("Delete saved query"));
    await waitFor(() => expect(screen.queryByLabelText("Saved queries")).not.toBeInTheDocument());
  });

  it("keeps the saved query when the delete is not confirmed", async () => {
    mocks.confirm.mockResolvedValue(false);
    renderEditor();
    await userEvent.type(screen.getByLabelText("sql"), "SELECT 1");
    await userEvent.click(screen.getByText("Save query"));
    await userEvent.type(screen.getByLabelText("Query name"), "keep{Enter}");
    await userEvent.click(await screen.findByLabelText("Delete saved query"));
    await waitFor(() => expect(mocks.confirm).toHaveBeenCalled());
    expect(screen.getByLabelText("Saved queries")).toBeInTheDocument();
  });

  it("runs only the selected statement when part of the text is selected", async () => {
    renderEditor();
    const box = screen.getByLabelText("sql") as HTMLTextAreaElement;
    await userEvent.clear(box);
    await userEvent.type(box, "SELECT 1; SELECT 2;");
    expect(screen.getByText("Run")).toBeInTheDocument();

    box.setSelectionRange(10, 19);
    fireEvent.select(box);
    await userEvent.click(await screen.findByText("Run selection"));
    await waitFor(() => expect(mocks.api.runSqlQuery).toHaveBeenLastCalledWith(1, "SELECT 2;"));

    box.setSelectionRange(0, 0);
    fireEvent.select(box);
    await userEvent.click(await screen.findByText("Run"));
    await waitFor(() => expect(mocks.api.runSqlQuery).toHaveBeenLastCalledWith(1, "SELECT 1; SELECT 2;"));
  });
});
