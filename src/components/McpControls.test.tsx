import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { McpControls } from "./McpControls";
import { makeDb } from "../test/fixtures";
import type { McpInfo } from "../lib/types";

const confirmMock = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/plugin-dialog", () => ({ confirm: confirmMock }));

const running: McpInfo = {
  enabled: true,
  running: true,
  error: null,
  port: 3333,
  url: "http://127.0.0.1:3333/mcp",
  token: "t",
};

function setup(over: { info?: Partial<McpInfo>; db?: ReturnType<typeof makeDb> | null } = {}) {
  const handlers = {
    onServerEnabled: vi.fn().mockResolvedValue(undefined),
    onDbAccess: vi.fn().mockResolvedValue(undefined),
    onCopyConfig: vi.fn().mockResolvedValue(undefined),
    onCopyUrl: vi.fn().mockResolvedValue(undefined),
    onRegenerateToken: vi.fn().mockResolvedValue(undefined),
  };
  render(
    <McpControls
      info={{ ...running, ...over.info }}
      db={over.db === undefined ? makeDb() : over.db}
      {...handlers}
    />,
  );
  return handlers;
}

beforeEach(() => confirmMock.mockReset());

describe("server status", () => {
  it.each([
    [{}, "MCP: ON"],
    [{ enabled: false }, "MCP: OFF"],
    [{ running: false }, "MCP: STARTING"],
    [{ error: "port in use", running: false }, "MCP: ERROR"],
  ])("%j shows %s", (info, label) => {
    setup({ info });
    expect(screen.getByText(label)).toBeInTheDocument();
  });

  it("the indicator toggles the master switch", async () => {
    const h = setup();
    await userEvent.click(screen.getByText("MCP: ON"));
    expect(h.onServerEnabled).toHaveBeenCalledWith(false);
  });
});

describe("per-database access", () => {
  it("shows no database switches without a database", () => {
    setup({ db: null });
    expect(screen.queryByRole("switch")).not.toBeInTheDocument();
  });

  it("hiding a database keeps its read-only flag", async () => {
    const h = setup();
    await userEvent.click(screen.getByRole("switch", { name: "Shared" }));
    expect(h.onDbAccess).toHaveBeenCalledWith(false, true);
  });

  it("a hidden database cannot be switched to Read-Write", () => {
    setup({ db: makeDb({ mcp_exposed: false }) });
    expect(screen.getByRole("switch", { name: "Hidden" })).toBeInTheDocument();
    expect(screen.getByRole("switch", { name: "Read-Only" })).toBeDisabled();
  });

  it("enabling Read-Write asks first and does nothing when declined", async () => {
    confirmMock.mockResolvedValue(false);
    const h = setup();
    await userEvent.click(screen.getByRole("switch", { name: "Read-Only" }));
    expect(confirmMock).toHaveBeenCalledOnce();
    expect(confirmMock.mock.calls[0][0]).toContain('"main"');
    expect(h.onDbAccess).not.toHaveBeenCalled();
  });

  it("enabling Read-Write applies once confirmed", async () => {
    confirmMock.mockResolvedValue(true);
    const h = setup();
    await userEvent.click(screen.getByRole("switch", { name: "Read-Only" }));
    expect(h.onDbAccess).toHaveBeenCalledWith(true, false);
  });

  it("going back to Read-Only needs no confirmation", async () => {
    const h = setup({ db: makeDb({ mcp_read_only: false }) });
    await userEvent.click(screen.getByRole("switch", { name: "Read-Write" }));
    expect(confirmMock).not.toHaveBeenCalled();
    expect(h.onDbAccess).toHaveBeenCalledWith(true, true);
  });
});

describe("config menu", () => {
  it("copies the default and Claude Desktop configs", async () => {
    const h = setup();
    await userEvent.click(screen.getByText("Copy MCP Config"));
    expect(h.onCopyConfig).toHaveBeenCalledWith("default");
    await userEvent.click(screen.getByLabelText("More MCP options"));
    await userEvent.click(screen.getByText(/Claude Desktop/));
    expect(h.onCopyConfig).toHaveBeenCalledWith("claude-desktop");
  });
});
