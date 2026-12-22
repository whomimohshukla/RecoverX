import { spawnSync } from "node:child_process";
import { existsSync, mkdirSync, copyFileSync, chmodSync, renameSync } from "node:fs";
import path from "node:path";
import process from "node:process";
import { fileURLToPath } from "node:url";

const desktopDir = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const rootDir = path.resolve(desktopDir, "..");
const manifest = path.join(rootDir, "native", "Cargo.toml");
const target = process.env.RECOVERX_RUST_TARGET || "";
const rustupCargo = process.env.HOME
  ? path.join(process.env.HOME, ".cargo", "bin", process.platform === "win32" ? "cargo.exe" : "cargo")
  : "";
// Keep the fallback so `npm run dev` works from shells that do not source
// ~/.cargo/env (for example zsh without the rustup env snippet).
const cargo = process.env.CARGO || (rustupCargo && existsSync(rustupCargo) ? rustupCargo : "cargo");
const args = ["build", "--manifest-path", manifest, "--release", "--bin", "recoverx-engine"];
if (target) args.push("--target", target);

const result = spawnSync(cargo, args, { stdio: "inherit", cwd: rootDir });
if (result.status !== 0) {
  console.error("Failed to build the RecoverX native engine. Ensure Rust is installed (https://rustup.rs).");
  process.exit(result.status ?? 1);
}

const exe = process.platform === "win32" ? "recoverx-engine.exe" : "recoverx-engine";
const profileDir = target ? path.join(rootDir, "native", "target", target, "release") : path.join(rootDir, "native", "target", "release");
const built = path.join(profileDir, exe);
const binDir = path.join(desktopDir, "resources", "bin");
if (!existsSync(built)) {
  console.error(`Engine binary not found at ${built}`);
  process.exit(1);
}
mkdirSync(binDir, { recursive: true });
const destination = path.join(binDir, exe);
// Copy to a fresh inode and rename into place so a still-running engine binary
// never causes ETXTBSY on Linux; the old process keeps its unlinked inode.
const temporary = `${destination}.tmp-${process.pid}`;
copyFileSync(built, temporary);
if (process.platform !== "win32") chmodSync(temporary, 0o755);
renameSync(temporary, destination);
console.log(`Copied native engine to ${destination}`);
