import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { DataGrid } from "./DataGrid";

const columns = ["id", "name", "avatar"];
const rows = [
  [1, "ann", null],
  [2, "bob", "<BLOB: 10 bytes>"],
];

describe("DataGrid", () => {
  it("renders headers, values, NULL and blob placeholders", () => {
    render(<DataGrid columns={columns} rows={rows} />);
    for (const c of columns) expect(screen.getByText(c)).toBeInTheDocument();
    expect(screen.getByText("ann")).toBeInTheDocument();
    expect(screen.getByText("NULL")).toBeInTheDocument();
    expect(screen.getByText("<BLOB: 10 bytes>")).toBeInTheDocument();
  });

  it("numbers rows starting after the page offset", () => {
    render(<DataGrid columns={columns} rows={rows} rowOffset={100} />);
    expect(screen.getByText("101")).toBeInTheDocument();
    expect(screen.getByText("102")).toBeInTheDocument();
  });

  it("reports the clicked cell", async () => {
    const onCellClick = vi.fn();
    render(<DataGrid columns={columns} rows={rows} onCellClick={onCellClick} />);
    await userEvent.click(screen.getByText("bob"));
    expect(onCellClick).toHaveBeenCalledWith({ column: "name", value: "bob", rowIndex: 1 });
  });

  it("sorts through header clicks when sorting is enabled", async () => {
    const onSort = vi.fn();
    render(<DataGrid columns={columns} rows={rows} onSort={onSort} />);
    await userEvent.click(screen.getByTitle("name"));
    expect(onSort).toHaveBeenCalledWith("name");
  });

  it("header is inert without a sort handler", () => {
    render(<DataGrid columns={columns} rows={rows} />);
    expect(screen.getByTitle("name")).toBeDisabled();
  });

  it("shows an empty state when there are no rows", () => {
    render(<DataGrid columns={columns} rows={[]} />);
    expect(screen.getByText("No rows")).toBeInTheDocument();
  });

  it("only renders the visible window of a large result", () => {
    const many = Array.from({ length: 5000 }, (_, i) => [i, `user${i}`, null]);
    render(<DataGrid columns={columns} rows={many} />);
    expect(screen.getByText("user0")).toBeInTheDocument();
    expect(screen.queryByText("user4999")).not.toBeInTheDocument();
    expect(document.querySelectorAll("[style*='translateY']").length).toBeLessThan(100);
  });
});
