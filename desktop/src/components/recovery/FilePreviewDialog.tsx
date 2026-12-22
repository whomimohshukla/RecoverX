import { useEffect, useMemo } from "react";
import { FileText, Image as ImageIcon, Loader2, Music, Video } from "lucide-react";

import type { RecoverableFile } from "@shared/contracts";
import { ErrorNotice } from "@/components/ErrorNotice";
import { Badge } from "@/components/ui/badge";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogHeader,
  DialogTitle
} from "@/components/ui/dialog";
import { formatBytes } from "@/lib/format";
import { decodeBase64ToText, formatHexPreview, previewDataUri } from "@/lib/preview";
import { usePreviewFile } from "@/lib/queries";
import { toEngineErrorPayload } from "@/lib/recoverx";

const PREVIEW_MAX_BYTES = 512 * 1024;

interface FilePreviewDialogProps {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  scanId: string | null;
  file: RecoverableFile | null;
}

export function FilePreviewDialog({ open, onOpenChange, scanId, file }: FilePreviewDialogProps) {
  const preview = usePreviewFile();
  const fileId = file?.id ?? null;

  useEffect(() => {
    if (!open || !scanId || !fileId) return;
    preview.reset();
    preview.mutate({ scanId, fileId, maxBytes: PREVIEW_MAX_BYTES });
    // `preview` is a TanStack mutation object; only re-run when the target changes.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [open, scanId, fileId]);

  const data = preview.data && preview.data.fileId === fileId && preview.data.scanId === scanId ? preview.data : null;
  const isText = Boolean(data && (data.mimeType.startsWith("text/") || data.mimeType.includes("json") || data.mimeType.includes("xml")));
  const isImage = Boolean(data && data.mimeType.startsWith("image/"));
  const isAudio = Boolean(data && data.mimeType.startsWith("audio/"));
  const isVideo = Boolean(data && data.mimeType.startsWith("video/"));

  const decodedText = useMemo(() => {
    if (!data || !isText) return null;
    return decodeBase64ToText(data.dataBase64);
  }, [data, isText]);

  const hexPreview = useMemo(() => {
    if (!data || isText || isImage || isAudio || isVideo) return null;
    return formatHexPreview(data.dataBase64, 512);
  }, [data, isText, isImage, isAudio, isVideo]);

  const errorPayload = preview.isError ? toEngineErrorPayload(preview.error) : null;

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent className="w-[min(94vw,780px)]">
        <DialogHeader>
          <div className="flex flex-wrap items-center gap-2">
            <Badge variant="default" className="text-[10px]">
              Real source bytes
            </Badge>
            {data && (
              <Badge variant={data.truncated ? "warning" : "success"} className="text-[10px]">
                {data.truncated ? "Preview truncated" : "Complete file preview"}
              </Badge>
            )}
          </div>
          <DialogTitle className="mt-1 break-all">{file?.name ?? "File preview"}</DialogTitle>
          <DialogDescription>
            {file?.originalPath ? file.originalPath : "Recovered entry from the active scan session"} ·{" "}
            {file ? formatBytes(file.sizeBytes) : ""} · read directly from the source in read-only mode.
          </DialogDescription>
        </DialogHeader>

        {file && (
          <div className="flex flex-wrap gap-2 text-[11px] text-muted-foreground">
            <span className="rounded-md border border-border bg-black/20 px-2 py-1">
              Kind: <span className="text-secondary-foreground">{file.kind}</span>
            </span>
            <span className="rounded-md border border-border bg-black/20 px-2 py-1">
              Recoverability: <span className="text-secondary-foreground">{file.recoverability}</span>
            </span>
            <span className="rounded-md border border-border bg-black/20 px-2 py-1">
              {file.deleted ? "Deleted entry" : "Live entry"}
            </span>
          </div>
        )}

        {preview.isPending && (
          <div className="flex items-center gap-2 rounded-xl border border-border bg-black/20 px-4 py-6 text-xs text-muted-foreground">
            <Loader2 className="size-4 animate-spin text-primary" />
            Reading preview bytes from the source…
          </div>
        )}

        {errorPayload && <ErrorNotice error={errorPayload} />}

        {data && (
          <div className="space-y-3">
            <div className="flex flex-wrap items-center gap-2 text-[11px] text-muted-foreground">
              <span className="font-mono">{data.mimeType}</span>
              <span>·</span>
              <span>
                {formatBytes(data.bytesReturned)} returned of {formatBytes(data.sizeBytes)}
              </span>
              {data.truncated && <span>· capped at {formatBytes(PREVIEW_MAX_BYTES)} per preview request</span>}
            </div>

            {isImage && (
              <div className="flex max-h-[58vh] items-center justify-center overflow-auto rounded-xl border border-border bg-black/35 p-3">
                <img
                  src={previewDataUri(data.mimeType, data.dataBase64)}
                  alt={`Preview of ${data.name}`}
                  className="max-h-[54vh] max-w-full rounded-lg object-contain"
                />
                <span className="sr-only">
                  <ImageIcon className="size-4" />
                </span>
              </div>
            )}

            {isText && decodedText && (
              <div className="max-h-[52vh] overflow-auto rounded-xl border border-border bg-black/35">
                <pre className="p-4 font-mono text-[11.5px] leading-relaxed break-words whitespace-pre-wrap text-secondary-foreground">
                  {decodedText.text || "(empty file)"}
                </pre>
                {decodedText.clipped && (
                  <p className="border-t border-border px-4 py-2 text-[11px] text-muted-foreground">
                    Text display clipped to 200,000 bytes. Export the file to view the complete content.
                  </p>
                )}
              </div>
            )}

            {isAudio && (
              <div className="rounded-xl border border-border bg-black/25 p-4">
                <div className="mb-2 flex items-center gap-2 text-xs text-muted-foreground">
                  <Music className="size-4 text-primary" />
                  Audio preview from recovered bytes
                </div>
                <audio controls src={previewDataUri(data.mimeType, data.dataBase64)} className="w-full" />
              </div>
            )}

            {isVideo && (
              <div className="rounded-xl border border-border bg-black/25 p-3">
                <div className="mb-2 flex items-center gap-2 text-xs text-muted-foreground">
                  <Video className="size-4 text-primary" />
                  Video preview from recovered bytes
                </div>
                <video controls src={previewDataUri(data.mimeType, data.dataBase64)} className="max-h-[52vh] w-full rounded-lg" />
              </div>
            )}

            {!isText && !isImage && !isAudio && !isVideo && (
              <div className="space-y-2">
                <div className="flex items-start gap-2 rounded-xl border border-border bg-black/20 px-4 py-3">
                  <FileText className="mt-0.5 size-4 shrink-0 text-primary" />
                  <p className="text-xs leading-relaxed text-muted-foreground">
                    Inline rendering is not available for <span className="font-mono">{data.mimeType}</span>. Showing the
                    leading bytes read from the source; export the file to inspect it with a dedicated application.
                  </p>
                </div>
                {hexPreview && (
                  <pre className="max-h-[42vh] overflow-auto rounded-xl border border-border bg-black/35 p-4 font-mono text-[11px] leading-relaxed text-secondary-foreground">
                    {hexPreview || "(no bytes returned)"}
                  </pre>
                )}
              </div>
            )}
          </div>
        )}
      </DialogContent>
    </Dialog>
  );
}
