import { ShieldAlert } from "lucide-react";

import type { EngineInfo } from "@shared/contracts";
import { Badge } from "@/components/ui/badge";

export function PermissionNotice({ info }: { info: EngineInfo }) {
  if (info.elevated) return null;
  const windows = info.platform === "windows";
  return (
    <div className="glass-subtle flex flex-col gap-3 rounded-2xl border-warning/20 bg-gradient-to-r from-warning/[0.07] via-transparent to-transparent p-4 sm:flex-row sm:items-start">
      <div className="grid size-9 shrink-0 place-items-center rounded-xl border border-warning/25 bg-warning/10 text-warning">
        <ShieldAlert className="size-4.5" />
      </div>
      <div className="min-w-0 flex-1">
        <div className="flex flex-wrap items-center gap-2">
          <p className="text-[13px] font-semibold text-foreground">Standard permissions detected</p>
          <Badge variant="warning" className="text-[10px]">
            {windows ? "Administrator required for raw disks" : "Root required for raw disks"}
          </Badge>
        </div>
        <p className="mt-1.5 text-xs leading-relaxed text-muted-foreground">
          Device discovery works without elevation, but opening raw devices read-only requires elevated privileges.{" "}
          {windows
            ? "Right-click RecoverX and choose “Run as administrator”, or start it from an elevated terminal, to enable raw read access."
            : "Restart RecoverX with root privileges (for example `sudo npm run dev` in a development build) or grant your user read access to the block devices through a udev rule. RecoverX never requests write access."}
        </p>
        <p className="mt-1 text-[11px] leading-relaxed text-muted-foreground/75">
          Elevation is used only for read-only device handles. No repair, format or write operation is performed.
        </p>
      </div>
    </div>
  );
}
