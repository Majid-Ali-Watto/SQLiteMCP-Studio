import { Download } from "lucide-react";
import type { ExportFormat } from "../lib/exportFile";

interface Props {
  onExport: (format: ExportFormat) => void;
  disabled?: boolean;
}

export function ExportButtons({ onExport, disabled }: Props) {
  return (
    <div className="flex items-center gap-1 text-xs text-zinc-400">
      <Download size={14} />
      {(["csv", "json"] as const).map((format) => (
        <button
          key={format}
          onClick={() => onExport(format)}
          disabled={disabled}
          title={`Export as ${format.toUpperCase()}`}
          className="rounded border border-zinc-700 px-2 py-0.5 uppercase hover:bg-zinc-800 disabled:opacity-40"
        >
          {format}
        </button>
      ))}
    </div>
  );
}
