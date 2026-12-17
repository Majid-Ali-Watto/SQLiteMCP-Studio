import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { DataBrowser } from "./DataBrowser";
import { schema } from "../test/fixtures";
import type { TableInfo } from "../lib/types";

const mocks = vi.hoisted(() => ({
  api: { getTableData: vi.fn(), exportTable: vi.fn(), updateCell: vi.fn() },
  save: vi.fn(),
}));
vi.mock("../lib/api", () => ({ api: mocks.api }));
vi.mock("@tauri-apps/plugin-dialog", () => ({ save: mocks.save }));

const data = { columns: ["id", "name"], rows: [[1, "ann"]], total_rows: 1 };

const users: TableInfo = schema.tables[0];

function renderBrowser(notify = vi.fn(), info: TableInfo | null = users) {
  render(<DataBrowser dbId={1} table="users" info={info} refreshKey={0} onTotalRows={() => undefined} notify={notify} />);
  return notify;
}

beforeEach(() => {
  vi.clearAllMocks();
  localStorage.clear();
  mocks.api.getTableData.mockResolvedValue(data);
});

describe("DataBrowser", () => {
  it("searches all columns after a pause and goes back to page one", async () => {
    renderBrowser();
    await waitFor(() => expect(mocks.api.getTableData).toHaveBeenCalledWith(1, "users", 100, 0, undefined, undefined, undefined));
    mocks.api.getTableData.mockResolvedValue({ columns: ["id", "name"], rows: [], total_rows: 0 });
    await userEvent.type(screen.getByLabelText("Search all columns"), "zed");
    await waitFor(() => expect(mocks.api.getTableData).toHaveBeenLastCalledWith(1, "users", 100, 0, undefined, undefined, "zed"));
    expect(mocks.api.getTableData).toHaveBeenCalledTimes(2);
    expect(await screen.findByText(/No rows match/)).toBeInTheDocument();

    await userEvent.click(screen.getByLabelText("Clear search"));
    await waitFor(() => expect(mocks.api.getTableData).toHaveBeenLastCalledWith(1, "users", 100, 0, undefined, undefined, undefined));
  });

  it("remembers the page size", async () => {
    const { unmount } = render(<DataBrowser dbId={1} table="users" info={users} refreshKey={0} onTotalRows={() => undefined} notify={vi.fn()} />);
    await userEvent.selectOptions(await screen.findByLabelText("Rows per page"), "250");
    unmount();
    renderBrowser();
    await waitFor(() => expect(mocks.api.getTableData).toHaveBeenLastCalledWith(1, "users", 250, 0, undefined, undefined, undefined));
  });

  it("exports the whole table to the chosen file", async () => {
    mocks.save.mockResolvedValue("/tmp/users.csv");
    mocks.api.exportTable.mockResolvedValue(3);
    const notify = renderBrowser();
    await userEvent.click(await screen.findByTitle("Export as CSV"));
    await waitFor(() => expect(mocks.api.exportTable).toHaveBeenCalledWith(1, "users", "/tmp/users.csv", "csv"));
    expect(mocks.save).toHaveBeenCalledWith(expect.objectContaining({ defaultPath: "users.csv" }));
    expect(notify).toHaveBeenCalledWith("success", "Exported 3 rows to /tmp/users.csv");
  });

  it("does nothing when the save dialog is cancelled and reports failures", async () => {
    mocks.save.mockResolvedValueOnce(null);
    const notify = renderBrowser();
    await userEvent.click(await screen.findByTitle("Export as JSON"));
    await waitFor(() => expect(mocks.save).toHaveBeenCalled());
    expect(mocks.api.exportTable).not.toHaveBeenCalled();

    mocks.save.mockResolvedValueOnce("/tmp/users.json");
    mocks.api.exportTable.mockRejectedValue(new Error("disk full"));
    await userEvent.click(screen.getByTitle("Export as JSON"));
    await waitFor(() => expect(notify).toHaveBeenCalledWith("error", "disk full"));
  });

  it("edits a cell by double-click and reloads the page", async () => {
    mocks.api.updateCell.mockResolvedValue(undefined);
    renderBrowser();
    expect(await screen.findByText("Double-click a cell to edit")).toBeInTheDocument();
    await userEvent.dblClick(await screen.findByText("ann"));
    const input = screen.getByLabelText("Edit cell");
    await userEvent.clear(input);
    await userEvent.type(input, "anna{Enter}");
    await waitFor(() => expect(mocks.api.updateCell).toHaveBeenCalledWith(1, "users", [{ column: "id", value: 1 }], "name", "anna"));
    await waitFor(() => expect(mocks.api.getTableData).toHaveBeenCalledTimes(2));
    expect(screen.queryByLabelText("Edit cell")).not.toBeInTheDocument();
  });

  it("writes nothing when the edit is cancelled or unchanged, and sets NULL on request", async () => {
    mocks.api.updateCell.mockResolvedValue(undefined);
    renderBrowser();
    await userEvent.dblClick((await screen.findAllByText("ann"))[0]);
    await userEvent.type(screen.getByLabelText("Edit cell"), "zzz{Escape}");
    expect(screen.queryByLabelText("Edit cell")).not.toBeInTheDocument();
    await userEvent.dblClick(screen.getAllByText("ann")[0]);
    await userEvent.type(screen.getByLabelText("Edit cell"), "{Enter}");
    expect(mocks.api.updateCell).not.toHaveBeenCalled();

    await userEvent.dblClick(screen.getAllByText("ann")[0]);
    await userEvent.click(screen.getByTitle("Set to NULL"));
    await waitFor(() => expect(mocks.api.updateCell).toHaveBeenCalledWith(1, "users", [{ column: "id", value: 1 }], "name", null));
  });

  it("shows the error and keeps the grid when the database refuses the edit", async () => {
    mocks.api.updateCell.mockRejectedValue(new Error("NOT NULL constraint failed"));
    const notify = renderBrowser();
    await userEvent.dblClick(await screen.findByText("ann"));
    await userEvent.type(screen.getByLabelText("Edit cell"), "x{Enter}");
    await waitFor(() => expect(notify).toHaveBeenCalledWith("error", "NOT NULL constraint failed"));
    expect(mocks.api.getTableData).toHaveBeenCalledTimes(1);
  });

  it("is read-only for views and tables without a primary key", async () => {
    const noKey: TableInfo = { ...users, columns: users.columns.map((c) => ({ ...c, pk: 0 })) };
    renderBrowser(vi.fn(), noKey);
    expect(await screen.findByText("Read-only: the table has no primary key")).toBeInTheDocument();
    await userEvent.dblClick(await screen.findByText("ann"));
    expect(screen.queryByLabelText("Edit cell")).not.toBeInTheDocument();
  });

  it("never edits BLOB cells", async () => {
    mocks.api.getTableData.mockResolvedValue({ columns: ["id", "avatar"], rows: [[1, "<BLOB: 2 bytes>"]], total_rows: 1 });
    renderBrowser();
    await userEvent.dblClick(await screen.findByText("<BLOB: 2 bytes>"));
    expect(screen.queryByLabelText("Edit cell")).not.toBeInTheDocument();
  });
});
