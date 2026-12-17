import { describe, expect, it } from "vitest";
import {
  cellText,
  dirname,
  formatBytes,
  isDbPath,
  mcpConfigClaudeDesktopJson,
  mcpConfigJson,
  tryPrettyJson,
} from "./format";
import type { McpInfo } from "./types";

const info: McpInfo = {
  enabled: true,
  running: true,
  error: null,
  port: 3333,
  url: "http://127.0.0.1:3333/mcp",
  token: "abc123",
};

describe("formatBytes", () => {
  it.each([
    [0, "0 B"],
    [1023, "1023 B"],
    [1024, "1.0 KB"],
    [1536, "1.5 KB"],
    [10 * 1024, "10 KB"],
    [5 * 1024 * 1024, "5.0 MB"],
    [3 * 1024 ** 3, "3.0 GB"],
  ])("%d -> %s", (n, expected) => {
    expect(formatBytes(n)).toBe(expected);
  });
});

describe("cellText", () => {
  it("renders every JSON value kind", () => {
    expect(cellText(null)).toBe("NULL");
    expect(cellText("hi")).toBe("hi");
    expect(cellText(42)).toBe("42");
    expect(cellText(true)).toBe("true");
    expect(cellText({ a: 1 })).toBe('{"a":1}');
  });
});

describe("tryPrettyJson", () => {
  it("pretty-prints JSON objects and arrays stored as text", () => {
    expect(tryPrettyJson('{"a":1}')).toBe('{\n  "a": 1\n}');
    expect(tryPrettyJson(" [1,2] ")).toBe("[\n  1,\n  2\n]");
  });
  it("returns null for anything that is not JSON object/array text", () => {
    expect(tryPrettyJson("plain")).toBeNull();
    expect(tryPrettyJson("{broken")).toBeNull();
    expect(tryPrettyJson("123")).toBeNull();
    expect(tryPrettyJson(null)).toBeNull();
    expect(tryPrettyJson(7)).toBeNull();
  });
});

describe("MCP config snippets", () => {
  it("default config has the URL and a bearer header", () => {
    const cfg = JSON.parse(mcpConfigJson(info));
    expect(cfg.mcpServers["sqlite-viewer"]).toEqual({
      url: "http://127.0.0.1:3333/mcp",
      headers: { Authorization: "Bearer abc123" },
    });
  });
  it("Claude Desktop config goes through mcp-remote with the same header", () => {
    const cfg = JSON.parse(mcpConfigClaudeDesktopJson(info));
    const server = cfg.mcpServers["sqlite-viewer"];
    expect(server.command).toBe("npx");
    expect(server.args).toEqual(["mcp-remote", info.url, "--header", "Authorization: Bearer abc123"]);
  });
});

describe("dirname", () => {
  it.each([
    ["/home/me/app/data.db", "/home/me/app"],
    ["C:\\Users\\me\\data.db", "C:\\Users\\me"],
    ["/data.db", "/"],
    ["data.db", ""],
  ])("%s -> %s", (path, expected) => {
    expect(dirname(path)).toBe(expected);
  });
});

describe("isDbPath", () => {
  it("accepts SQLite extensions case-insensitively", () => {
    for (const p of ["/a/b.db", "C:\\x\\y.SQLITE", "z.sqlite3", "q.db3"]) expect(isDbPath(p)).toBe(true);
  });
  it("rejects everything else", () => {
    for (const p of ["/a/b.txt", "noext", "/a/b.db.bak", ""]) expect(isDbPath(p)).toBe(false);
  });
});
