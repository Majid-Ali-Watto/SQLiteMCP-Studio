import { act, fireEvent, render, screen } from "@testing-library/react";
import { beforeEach, describe, expect, it } from "vitest";
import { useDragResize } from "./useDragResize";
import { getLayout, setLayout } from "../lib/prefs";

function Probe({ storageKey }: { storageKey?: string }) {
  const { size, onPointerDown } = useDragResize(200, 100, 400, "x", false, storageKey);
  return (
    <div data-testid="handle" onPointerDown={onPointerDown}>
      {size}
    </div>
  );
}

const drag = (by: number) => {
  // jsdom has no PointerEvent, so a MouseEvent with the same name carries the coordinates.
  fireEvent(screen.getByTestId("handle"), new MouseEvent("pointerdown", { clientX: 0, bubbles: true }));
  act(() => {
    window.dispatchEvent(new MouseEvent("pointermove", { clientX: by }));
    window.dispatchEvent(new MouseEvent("pointerup"));
  });
};

beforeEach(() => localStorage.clear());

describe("useDragResize", () => {
  it("remembers the size after a drag when given a storage key", () => {
    const { unmount } = render(<Probe storageKey="sidebarWidth" />);
    expect(screen.getByTestId("handle")).toHaveTextContent("200");
    drag(60);
    expect(screen.getByTestId("handle")).toHaveTextContent("260");
    expect(getLayout("sidebarWidth")).toBe(260);
    unmount();
    render(<Probe storageKey="sidebarWidth" />);
    expect(screen.getByTestId("handle")).toHaveTextContent("260");
  });

  it("clamps a stored size to the allowed range and stores nothing without a key", () => {
    setLayout("sidebarWidth", 9999);
    const { unmount } = render(<Probe storageKey="sidebarWidth" />);
    expect(screen.getByTestId("handle")).toHaveTextContent("400");
    unmount();
    localStorage.clear();
    render(<Probe />);
    drag(30);
    expect(localStorage.getItem("sqlitemcp-studio.prefs")).toBeNull();
  });
});
