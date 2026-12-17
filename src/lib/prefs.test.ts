import { beforeEach, describe, expect, it } from "vitest";
import {
  DEFAULT_PAGE_SIZE,
  addSqlHistory,
  clearSqlHistory,
  deleteSavedQuery,
  getLastActivePath,
  getLayout,
  getSavedQueries,
  getTab,
  saveQuery,
  setLayout,
  setTab,
  getPageSize,
  getSqlHistory,
  setLastActivePath,
  setPageSize,
} from "./prefs";

beforeEach(() => localStorage.clear());

describe("prefs", () => {
  it("falls back to defaults and survives corrupt storage", () => {
    expect(getPageSize()).toBe(DEFAULT_PAGE_SIZE);
    expect(getLastActivePath()).toBeNull();
    localStorage.setItem("sqlitemcp-studio.prefs", "{ not json");
    expect(getPageSize()).toBe(DEFAULT_PAGE_SIZE);
    expect(getSqlHistory()).toEqual([]);
  });

  it("stores page size and last database, ignoring invalid page sizes", () => {
    setPageSize(250);
    setLastActivePath("/p/a.db");
    expect(getPageSize()).toBe(250);
    expect(getLastActivePath()).toBe("/p/a.db");
    setPageSize(7);
    expect(getPageSize()).toBe(DEFAULT_PAGE_SIZE);
    expect(getLastActivePath()).toBe("/p/a.db");
  });

  it("keeps the newest queries first without duplicates, capped at 50", () => {
    addSqlHistory("SELECT 1");
    addSqlHistory("SELECT 2");
    addSqlHistory("  SELECT 1  ");
    addSqlHistory("   ");
    expect(getSqlHistory()).toEqual(["SELECT 1", "SELECT 2"]);
    for (let i = 0; i < 60; i++) addSqlHistory(`SELECT ${i + 10}`);
    expect(getSqlHistory()).toHaveLength(50);
    expect(getSqlHistory()[0]).toBe("SELECT 69");
    clearSqlHistory();
    expect(getSqlHistory()).toEqual([]);
  });

  it("stores layout sizes by name and the active tab", () => {
    expect(getLayout("sidebarWidth")).toBeNull();
    expect(getTab()).toBe("data");
    setLayout("sidebarWidth", 320);
    setLayout("sqlEditorHeight", 150);
    setTab("sql");
    expect(getLayout("sidebarWidth")).toBe(320);
    expect(getLayout("sqlEditorHeight")).toBe(150);
    expect(getTab()).toBe("sql");
  });

  it("saves named queries, replacing by name, and deletes them", () => {
    saveQuery("  users ", "SELECT * FROM users");
    saveQuery("posts", "SELECT * FROM posts");
    saveQuery("users", "SELECT id FROM users");
    saveQuery("", "SELECT 1");
    saveQuery("empty", "   ");
    expect(getSavedQueries()).toEqual([
      { name: "users", sql: "SELECT id FROM users" },
      { name: "posts", sql: "SELECT * FROM posts" },
    ]);
    deleteSavedQuery("users");
    expect(getSavedQueries()).toEqual([{ name: "posts", sql: "SELECT * FROM posts" }]);
  });
});
