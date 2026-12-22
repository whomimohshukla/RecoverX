import { AlertTriangle, CheckCircle2, FileSearch, FolderCheck, HardDrive, LockKeyhole } from "lucide-react";

import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle
} from "@/components/ui/dialog";

const STEPS = [
  {
    icon: HardDrive,
    title: "1 · Select the source drive",
    body: "RecoverX enumerates real disks and partitions from the operating system (sysfs on Linux, SetupAPI and volume APIs on Windows). The system disk is flagged so you do not confuse it with removable media."
  },
  {
    icon: LockKeyhole,
    title: "2 · Scan with read-only handles",
    body: "Every source is opened for reading only. Quick, deep and signature scans run in the native Rust engine with cooperative cancellation and real progress events."
  },
  {
    icon: FileSearch,
    title: "3 · Preview and choose files",
    body: "Recoverable files are listed with their original path, size and recoverability. Previews read real bytes from the source on demand and are never fabricated placeholders."
  },
  {
    icon: FolderCheck,
    title: "4 · Export to a verified destination",
    body: "The safety validator rejects destinations on the source disk or any of its mount points. Export writes a temporary file, re-reads it and verifies SHA-256 before reporting success."
  }
];

export function RecoveryGuideDialog({
  open,
  onOpenChange
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
}) {
  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent className="w-[min(94vw,720px)]">
        <DialogHeader>
          <div className="flex items-center gap-2">
            <Badge variant="default">Safety model</Badge>
            <Badge variant="outline">Native engine</Badge>
          </div>
          <DialogTitle className="mt-1">How RecoverX recovers data safely</DialogTitle>
          <DialogDescription>
            Recovery is a read-only investigation followed by a verified copy. RecoverX never modifies the source
            device, never auto-repairs or formats it, and never saves recovered files back onto it.
          </DialogDescription>
        </DialogHeader>

        <div className="grid gap-3 sm:grid-cols-2">
          {STEPS.map(({ icon: Icon, title, body }) => (
            <div key={title} className="rounded-xl border border-border bg-white/[0.025] p-4">
              <div className="flex items-center gap-2.5">
                <div className="grid size-8 place-items-center rounded-lg border border-primary/20 bg-primary/10 text-primary">
                  <Icon className="size-4" />
                </div>
                <h4 className="text-[13px] font-semibold text-foreground">{title}</h4>
              </div>
              <p className="mt-2.5 text-xs leading-relaxed text-muted-foreground">{body}</p>
            </div>
          ))}
        </div>

        <div className="rounded-xl border border-warning/20 bg-warning/[0.06] p-4">
          <div className="flex items-start gap-3">
            <AlertTriangle className="mt-0.5 size-4 shrink-0 text-warning" />
            <div className="space-y-1.5 text-xs leading-relaxed text-muted-foreground">
              <p>
                <span className="font-medium text-secondary-foreground">Stop using the drive immediately.</span> New
                writes can overwrite the exact sectors that still hold deleted files.
              </p>
              <p>
                <span className="font-medium text-secondary-foreground">SSD TRIM warning.</span> Solid-state drives may
                discard deleted blocks in the background. If TRIM was enabled, recoverability can drop quickly and
                some files may be unrecoverable.
              </p>
              <p>
                <span className="font-medium text-secondary-foreground">Overwritten data cannot be recovered.</span>{" "}
                RecoverX reports real errors and real recoverability; it never fakes a successful recovery.
              </p>
            </div>
          </div>
        </div>

        <div className="flex items-start gap-2.5 rounded-xl border border-success/15 bg-success/[0.05] p-3.5">
          <CheckCircle2 className="mt-0.5 size-4 shrink-0 text-success" />
          <p className="text-xs leading-relaxed text-muted-foreground">
            <span className="font-medium text-secondary-foreground">Implemented in the native engine:</span> device
            discovery, read-only block access, MBR/GPT and filesystem detection, quick/deep/signature scans, preview,
            verified export, disk imaging with bad-block maps and read-only SMART queries, all behind validated IPC.
          </p>
        </div>

        <DialogFooter>
          <Button onClick={() => onOpenChange(false)}>Understood</Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
