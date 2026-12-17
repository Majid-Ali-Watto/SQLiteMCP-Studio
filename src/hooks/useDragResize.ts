import { useCallback, useRef, useState } from "react";
import { getLayout, setLayout } from "../lib/prefs";

/**
 * Drag-to-resize helper for splitters. `invert` grows the size when dragging toward the origin.
 * With a `storageKey` the size is remembered between launches.
 */
export function useDragResize(
  initial: number,
  min: number,
  max: number,
  axis: "x" | "y",
  invert = false,
  storageKey?: string,
) {
  const [size, setSize] = useState(() => {
    const saved = storageKey ? getLayout(storageKey) : null;
    return saved === null ? initial : Math.min(max, Math.max(min, saved));
  });
  const sizeRef = useRef(size);
  sizeRef.current = size;

  const onPointerDown = useCallback(
    (e: React.PointerEvent) => {
      e.preventDefault();
      const start = axis === "x" ? e.clientX : e.clientY;
      const startSize = sizeRef.current;
      let latest = startSize;
      const move = (ev: PointerEvent) => {
        const cur = axis === "x" ? ev.clientX : ev.clientY;
        const next = startSize + (invert ? -1 : 1) * (cur - start);
        latest = Math.min(max, Math.max(min, next));
        setSize(latest);
      };
      const up = () => {
        window.removeEventListener("pointermove", move);
        window.removeEventListener("pointerup", up);
        document.body.style.userSelect = "";
        if (storageKey) setLayout(storageKey, Math.round(latest));
      };
      document.body.style.userSelect = "none";
      window.addEventListener("pointermove", move);
      window.addEventListener("pointerup", up);
    },
    [axis, invert, max, min, storageKey],
  );

  return { size, onPointerDown };
}
