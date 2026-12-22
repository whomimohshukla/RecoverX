import { spawnSync } from "node:child_process";
import { statSync } from "node:fs";

/** True when the Chromium SUID sandbox helper is owned by root with mode 4755. */
export function hasConfiguredSuidSandbox(sandboxPath) {
  try {
    const info = statSync(sandboxPath);
    return info.uid === 0 && (info.mode & 0o4000) !== 0;
  } catch {
    return false;
  }
}

/** True when this host allows unprivileged user namespaces (Chromium's fallback sandbox). */
export function canUseUserNamespaces() {
  const probe = spawnSync("unshare", ["-Ur", "--", "true"], { stdio: "ignore" });
  return probe.status === 0;
}

/**
 * On Linux, Chromium aborts before the app starts if neither the SUID helper is
 * configured nor unprivileged user namespaces are available (for example on
 * Ubuntu 24.04 with AppArmor userns restrictions and a user-owned helper).
 */
export function linuxNeedsNoSandbox(sandboxPath) {
  if (process.platform !== "linux") return false;
  if (process.env.RECOVERX_FORCE_NO_SANDBOX === "1") return true;
  return !hasConfiguredSuidSandbox(sandboxPath) && !canUseUserNamespaces();
}

export function sandboxFixHint(sandboxPaths) {
  const paths = sandboxPaths.filter(Boolean);
  const quoted = paths.map((entry) => `"${entry}"`).join(" ");
  return (
    `[recoverx] Linux Chromium sandbox is not usable on this host; launching with --no-sandbox (reduced process isolation).\n` +
    `[recoverx] To restore the full sandbox, run once:\n` +
    `  sudo chown root:root ${quoted}\n` +
    `  sudo chmod 4755 ${quoted}\n`
  );
}
