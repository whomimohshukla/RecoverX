import { useEffect, useRef, useState } from "react";
import { Eye, File as FileIcon } from "lucide-react";

import type { FileKind, Recoverability, RecoverableFile } from "@shared/contracts";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { formatBytes } from "@/lib/format";

const ROW_HEIGHT = 46;
const VIEWPORT_MAX = 420;
const OVERSCAN = 6;

const KIND_LABEL: Record<FileKind, string> = {
  document: "Document",
  image: "Image",
  video: "Video",
  audio: "Audio",
  archive: "Archive",
  other: "Other",
  unknown: "Unknown"
};

function recoverabilityVariant(recoverability: Recoverability) {
  switch (recoverability) {
    case "excellent":
      return "success" as const;
    case "good":
      return "default" as const;
    case "partial":
      return "warning" as const;
    case "overwritten":
      return "danger" as const;
  }
}

interface FileResultsTableProps {
  files: RecoverableFile[];
  selectedIds: Set<string>;
  onToggle: (fileId: string) => void;
  onToggleAll: (selected: boolean) => void;
  onPreview: (file: RecoverableFile) => void;
}

export function FileResultsTable({
  files,
  selectedIds,
  onToggle,
  onToggleAll,
  onPreview
}: FileResultsTableProps) {
  const [scrollTop, setScrollTop] = useState(0);
  const headerCheckbox = useRef<HTMLInputElement>(null);

  const selectedCount = files.reduce((count, file) => count + (selectedIds.has(file.id) ? 1 : 0), 0);
  const allSelected = files.length > 0 && selectedCount === files.length;
  const someSelected = selectedCount > 0 && !allSelected;

  useEffect(() => {
    if (headerCheckbox.current) headerCheckbox.current.indeterminate = someSelected;
  }, [someSelected]);

  useEffect(() => {
    setScrollTop(0);
  }, [files]);

  const viewportHeight = Math.min(Math.max(files.length * ROW_HEIGHT, ROW_HEIGHT), VIEWPORT_MAX);
  const startIndex = Math.max(0, Math.floor(scrollTop / ROW_HEIGHT) - OVERSCAN);
  const endIndex = Math.min(
    files.length,
    startIndex + Math.ceil(viewportHeight / ROW_HEIGHT) + OVERSCAN * 2
  );
  const visible = files.slice(startIndex, endIndex);

  if (files.length === 0) {
    return (
      <div className="rounded-xl border border-dashed border-border px-4 py-8 text-center text-xs text-muted-foreground">
        No files match the current filters.
      </div>
    );
  }

  return (
    <div className="overflow-x-auto rounded-xl border border-border bg-black/20">
      <div className="min-w-[780px]">
        <div className="grid grid-cols-[36px_minmax(0,1fr)_96px_92px_112px_88px_92px] items-center gap-2 border-b border-border bg-white/[0.02] px-3 py-2 text-[10.5px] font-medium tracking-wide text-muted-foreground uppercase">
          <input
            ref={headerCheckbox}
            type="checkbox"
            aria-label="Select all filtered files"
            checked={allSelected}
            onChange={(event) => onToggleAll(event.target.checked)}
            className="size-3.5 accent-primary"
          />
          <span>Name / original path</span>
          <span>Kind</span>
          <span className="text-right">Size</span>
          <span>Recoverability</span>
          <span>State</span>
          <span className="text-right">Preview</span>
        </div>

        <div
          className="overflow-y-auto"
          style={{ height: viewportHeight }}
          onScroll={(event) => setScrollTop(event.currentTarget.scrollTop)}
          data-testid="file-results-scroll"
        >
          <div className="relative" style={{ height: files.length * ROW_HEIGHT }}>
            {visible.map((file, index) => {
              const rowIndex = startIndex + index;
              const checked = selectedIds.has(file.id);
              return (
                <div
                  key={file.id}
                  role="row"
                  className="absolute right-0 left-0 grid grid-cols-[36px_minmax(0,1fr)_96px_92px_112px_88px_92px] items-center gap-2 border-b border-border/50 px-3 text-[12px] hover:bg-white/[0.025]"
                  style={{ top: rowIndex * ROW_HEIGHT, height: ROW_HEIGHT }}
                >
                  <input
                    type="checkbox"
                    aria-label={`Select ${file.name}`}
                    checked={checked}
                    onChange={() => onToggle(file.id)}
                    className="size-3.5 accent-primary"
                  />
                  <div className="flex min-w-0 items-center gap-2">
                    <FileIcon className="size-3.5 shrink-0 text-muted-foreground" />
                    <div className="min-w-0">
                      <p className="truncate font-medium text-foreground" title={file.name}>
                        {file.name}
                      </p>
                      <p
                        className="truncate font-mono text-[10px] text-muted-foreground"
                        title={file.originalPath ?? undefined}
                      >
                        {file.originalPath ?? `offset ${file.sourceOffset ?? "—"}`}
                      </p>
                    </div>
                  </div>
                  <span className="text-muted-foreground">{KIND_LABEL[file.kind]}</span>
                  <span className="text-right font-mono text-[11px] text-secondary-foreground">
                    {formatBytes(file.sizeBytes)}
                  </span>
                  <span>
                    <Badge variant={recoverabilityVariant(file.recoverability)} className="text-[10px] capitalize">
                      {file.recoverability}
                    </Badge>
                  </span>
                  <span className="text-[11px] text-muted-foreground">
                    {file.deleted ? "Deleted" : "Live"}
                  </span>
                  <div className="flex justify-end">
                    <Button
                      variant="secondary"
                      size="sm"
                      className="h-7 px-2.5 text-[11px]"
                      aria-label={`Preview ${file.name}`}
                      onClick={() => onPreview(file)}
                    >
                      <Eye className="size-3.5" />
                      Preview
                    </Button>
                  </div>
                </div>
              );
            })}
          </div>
        </div>
      </div>
    </div>
  );
}
