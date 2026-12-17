import { act, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { EditorView } from "@codemirror/view";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { SqlEditor } from "./SqlEditor";

const mocks = vi.hoisted(() => ({ api: { runSqlQuery: vi.fn(), exportRows: vi.fn() } }));
vi.mock("../lib/api", () => ({ api: mocks.api }));
vi.mock("@tauri-apps/plugin-dialog", () => ({ save: vi.fn(), confirm: vi.fn() }));

beforeEach(() => {
  vi.clearAllMocks();
  localStorage.clear();
  mocks.api.runSqlQuery.mockResolvedValue({
    columns: ["a"], rows: [[1]], rows_affected: 0, execution_time_ms: 1, truncated: false, returns_rows: true,
  });
});

// Uses the real CodeMirror: a selection made in the editor must decide what runs.
describe("SqlEditor with the real CodeMirror", () => {
  it("runs only the selected line", async () => {
    const { container } = render(<SqlEditor dbId={1} schema={null} onRowCount={() => undefined} onMutated={() => undefined} notify={() => undefined} />);
    const dom = container.querySelector<HTMLElement>(".cm-editor");
    const view = dom && EditorView.findFromDOM(dom);
    expect(view).toBeTruthy();
    if (!view) return;
    const doc = "SELECT 1;\n\nSELECT 2";
    act(() => view.dispatch({ changes: { from: 0, to: view.state.doc.length, insert: doc } }));
    act(() => view.dispatch({ selection: { anchor: 0, head: 9 } }));
    await userEvent.click(await screen.findByText("Run selection"));
    await waitFor(() => expect(mocks.api.runSqlQuery).toHaveBeenLastCalledWith(1, "SELECT 1;"));

    act(() => view.dispatch({ selection: { anchor: 3 } }));
    await userEvent.click(await screen.findByText("Run"));
    await waitFor(() => expect(mocks.api.runSqlQuery).toHaveBeenLastCalledWith(1, doc));
  });
});
