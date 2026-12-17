import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { DatabaseList } from "./DatabaseList";
import { makeDb } from "../test/fixtures";

const dbs = [
  makeDb({ id: 1, alias: "main" }),
  makeDb({ id: 2, alias: "team", mcp_read_only: false }),
  makeDb({ id: 3, alias: "secret", mcp_exposed: false }),
];

describe("DatabaseList", () => {
  it("renders nothing when no database is open", () => {
    const { container } = render(<DatabaseList dbs={[]} activeId={null} onActivate={vi.fn()} onClose={vi.fn()} />);
    expect(container).toBeEmptyDOMElement();
  });

  it("shows each database's MCP access state", () => {
    render(<DatabaseList dbs={dbs} activeId={1} onActivate={vi.fn()} onClose={vi.fn()} />);
    expect(screen.getByLabelText("Shared with MCP clients (read-only)")).toBeInTheDocument();
    expect(screen.getByLabelText("Shared with MCP clients (read-write)")).toBeInTheDocument();
    expect(screen.getByLabelText("Hidden from MCP clients")).toBeInTheDocument();
  });

  it("activates and closes the clicked database only", async () => {
    const onActivate = vi.fn();
    const onClose = vi.fn();
    render(<DatabaseList dbs={dbs} activeId={1} onActivate={onActivate} onClose={onClose} />);
    await userEvent.click(screen.getByText("team"));
    expect(onActivate).toHaveBeenCalledExactlyOnceWith(2);
    await userEvent.click(screen.getByLabelText("Close secret"));
    expect(onClose).toHaveBeenCalledExactlyOnceWith(3);
    expect(onActivate).toHaveBeenCalledTimes(1);
  });
});
