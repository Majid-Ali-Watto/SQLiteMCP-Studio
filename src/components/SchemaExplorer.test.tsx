import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { SchemaExplorer } from "./SchemaExplorer";
import { schema } from "../test/fixtures";

describe("SchemaExplorer", () => {
  it("prompts to open a database when there is no schema", () => {
    render(<SchemaExplorer schema={null} selected={null} onSelect={vi.fn()} />);
    expect(screen.getByText(/Open a database/)).toBeInTheDocument();
  });

  it("lists tables and views and selects on click", async () => {
    const onSelect = vi.fn();
    render(<SchemaExplorer schema={schema} selected="users" onSelect={onSelect} />);
    expect(screen.getByText("users")).toBeInTheDocument();
    expect(screen.getByText("active_users")).toBeInTheDocument();
    await userEvent.click(screen.getByText("posts"));
    expect(onSelect).toHaveBeenCalledWith("posts");
  });

  it("expanding a table shows column types, PK badges and foreign keys", async () => {
    render(<SchemaExplorer schema={schema} selected={null} onSelect={vi.fn()} />);
    const expand = screen.getAllByLabelText("Expand columns");
    await userEvent.click(expand[0]);
    expect(screen.getByText("PK")).toBeInTheDocument();
    expect(screen.getByText("NN")).toBeInTheDocument();
    await userEvent.click(screen.getAllByLabelText("Expand columns")[0]);
    expect(screen.getByText(/FK user_id → users\.id/)).toBeInTheDocument();
  });
});
