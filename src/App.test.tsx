import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import App from "./App";
import { makeDb, schema } from "./test/fixtures";
import type { McpInfo } from "./lib/types";

const mocks = vi.hoisted(() => ({
  api: {
    listDatabases: vi.fn(),
    openDatabase: vi.fn(),
    closeDatabase: vi.fn(),
    getSchema: vi.fn(),
    getTableData: vi.fn(),
    runSqlQuery: vi.fn(),
    setMcpEnabled: vi.fn(),
    setDatabaseMcp: vi.fn(),
    getMcpInfo: vi.fn(),
    regenerateMcpToken: vi.fn(),
  },
  open: vi.fn(),
  confirm: vi.fn(),
}));

vi.mock("./lib/api", () => ({ api: mocks.api }));
vi.mock("@tauri-apps/plugin-dialog", () => ({ open: mocks.open, confirm: mocks.confirm }));
vi.mock("@tauri-apps/api/path", () => ({ homeDir: vi.fn().mockResolvedValue("/home/test") }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn().mockResolvedValue(() => undefined) }));
vi.mock("@tauri-apps/api/webview", () => ({
  getCurrentWebview: () => ({ onDragDropEvent: vi.fn().mockResolvedValue(() => undefined) }),
}));
// CodeMirror needs a real layout engine; the editor itself is not what these tests are about.
vi.mock("./components/SqlEditor", () => ({
  SqlEditor: ({ dbId }: { dbId: number }) => <div data-testid={`sql-editor-${dbId}`} />,
}));

const mcpInfo: McpInfo = {
  enabled: true,
  running: true,
  error: null,
  port: 3333,
  url: "http://127.0.0.1:3333/mcp",
  token: "t",
};
const main = makeDb({ id: 1, alias: "main" });
const team = makeDb({ id: 2, alias: "team", file_name: "team.db", path: "/projects/team.db" });

beforeEach(() => {
  vi.clearAllMocks();
  localStorage.clear();
  mocks.api.listDatabases.mockResolvedValue([]);
  mocks.api.getMcpInfo.mockResolvedValue(mcpInfo);
  mocks.api.getSchema.mockResolvedValue(schema);
  mocks.api.getTableData.mockResolvedValue({ columns: ["id", "name"], rows: [[1, "ann"]], total_rows: 1 });
  mocks.api.closeDatabase.mockResolvedValue(undefined);
});

describe("App", () => {
  it("starts on the database that was active last time", async () => {
    localStorage.setItem("sqlitemcp-studio.prefs", JSON.stringify({ lastActivePath: "/projects/team.db" }));
    mocks.api.listDatabases.mockResolvedValue([main, team]);
    render(<App />);
    await waitFor(() => expect(mocks.api.getSchema).toHaveBeenCalledWith(2));
    expect(mocks.api.getSchema).not.toHaveBeenCalledWith(1);
  });

  it("starts empty and invites the user to open a database", async () => {
    render(<App />);
    expect(await screen.findByText(/Open one or more SQLite databases/)).toBeInTheDocument();
    expect(await screen.findByText("MCP: ON")).toBeInTheDocument();
    expect(screen.queryByRole("switch")).not.toBeInTheDocument();
  });

  it("opens several files from the picker and activates the last one", async () => {
    mocks.open.mockResolvedValue(["/projects/main.db", "/projects/team.db"]);
    mocks.api.openDatabase.mockResolvedValueOnce(main).mockResolvedValueOnce(team);
    render(<App />);
    await userEvent.click(screen.getByText("Open Database"));
    expect((await screen.findAllByTitle("/projects/team.db")).length).toBeGreaterThan(0);
    expect(mocks.api.openDatabase).toHaveBeenCalledTimes(2);
    await waitFor(() => expect(mocks.api.getTableData).toHaveBeenCalledWith(2, "users", 100, 0, undefined, undefined, undefined));
  });

  it("the file picker starts in the home folder, then next to the current database", async () => {
    mocks.open.mockResolvedValue(null);
    mocks.api.listDatabases.mockResolvedValue([]);
    const { unmount } = render(<App />);
    await userEvent.click(screen.getByText("Open Database"));
    expect(mocks.open).toHaveBeenLastCalledWith(expect.objectContaining({ defaultPath: "/home/test", multiple: true }));
    unmount();

    mocks.api.listDatabases.mockResolvedValue([main]);
    render(<App />);
    await waitFor(() => expect(mocks.api.getTableData).toHaveBeenCalled());
    await userEvent.click(screen.getByText("Open Database"));
    expect(mocks.open).toHaveBeenLastCalledWith(expect.objectContaining({ defaultPath: "/projects" }));
  });

  it("switching databases loads data from the chosen one", async () => {
    mocks.api.listDatabases.mockResolvedValue([main, team]);
    render(<App />);
    await waitFor(() => expect(mocks.api.getTableData).toHaveBeenCalledWith(1, "users", 100, 0, undefined, undefined, undefined));
    await userEvent.click(screen.getAllByTitle("/projects/team.db")[0]);
    await waitFor(() => expect(mocks.api.getTableData).toHaveBeenCalledWith(2, "users", 100, 0, undefined, undefined, undefined));
  });

  it("MCP switches act on the active database only", async () => {
    mocks.api.listDatabases.mockResolvedValue([main, team]);
    mocks.api.setDatabaseMcp.mockImplementation(async (id: number, exposed: boolean, readOnly: boolean) => ({
      ...(id === 1 ? main : team),
      mcp_exposed: exposed,
      mcp_read_only: readOnly,
    }));
    render(<App />);
    await userEvent.click(await screen.findByRole("switch", { name: "Shared" }));
    expect(mocks.api.setDatabaseMcp).toHaveBeenCalledExactlyOnceWith(1, false, true);
    expect(await screen.findByRole("switch", { name: "Hidden" })).toBeInTheDocument();
    expect(screen.getByLabelText("Hidden from MCP clients")).toBeInTheDocument();

    await userEvent.click(screen.getAllByTitle("/projects/team.db")[0]);
    expect(await screen.findByRole("switch", { name: "Shared" })).toBeInTheDocument();
  });

  it("closing the active database falls back to a neighbour", async () => {
    mocks.api.listDatabases.mockResolvedValue([main, team]);
    render(<App />);
    await screen.findAllByTitle("/projects/main.db");
    await userEvent.click(screen.getByLabelText("Close main"));
    expect(mocks.api.closeDatabase).toHaveBeenCalledWith(1);
    await waitFor(() => expect(mocks.api.getTableData).toHaveBeenLastCalledWith(2, "users", 100, 0, undefined, undefined, undefined));
    expect(screen.queryByLabelText("Close main")).not.toBeInTheDocument();
  });

  it("the server master switch is independent of database switches", async () => {
    mocks.api.setMcpEnabled.mockResolvedValue(false);
    render(<App />);
    await userEvent.click(await screen.findByText("MCP: ON"));
    expect(mocks.api.setMcpEnabled).toHaveBeenCalledWith(false);
    expect(mocks.api.setDatabaseMcp).not.toHaveBeenCalled();
  });
});
