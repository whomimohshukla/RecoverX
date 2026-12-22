import { spawn, type ChildProcessWithoutNullStreams } from "node:child_process";
import { randomUUID } from "node:crypto";
import { EventEmitter } from "node:events";
import { existsSync } from "node:fs";
import path from "node:path";
import { app } from "electron";

import {
  EngineEventSchema,
  EngineInfoSchema,
  EngineMessageSchema,
  PROTOCOL_VERSION,
  type EngineErrorPayload,
  type EngineEvent,
  type EngineStatus
} from "../../shared/contracts";

const DEFAULT_REQUEST_TIMEOUT_MS = 20_000;
const HANDSHAKE_TIMEOUT_MS = 10_000;
const MAX_STDERR_TAIL = 4_000;
const STDERR_LINE_PREVIEW = 500;
// Preview responses carry up to 8 MiB of base64-encoded payload plus metadata,
// so the per-line stdout buffer must be comfortably larger than one response.
const MAX_STDOUT_LINE_CHARS = 64 * 1024 * 1024;

export class EngineClientError extends Error {
  readonly payload: EngineErrorPayload;

  constructor(payload: EngineErrorPayload) {
    super(payload.message);
    this.name = "EngineClientError";
    this.payload = payload;
  }
}

interface PendingRequest {
  method: string;
  resolve: (value: unknown) => void;
  reject: (error: Error) => void;
  timer: NodeJS.Timeout;
  cleanup: () => void;
}

interface RequestOptions {
  timeoutMs?: number;
  signal?: AbortSignal;
}

/**
 * Owns the native `recoverx-engine` child process and speaks the validated
 * NDJSON protocol over stdin/stdout. Structured stderr is NEVER mixed into
 * protocol stdout. Pending requests are rejected on crash, timeout or abort.
 */
export class EngineClient extends EventEmitter {
  private child: ChildProcessWithoutNullStreams | null = null;
  private state: EngineStatus["state"] = "stopped";
  private info: EngineStatus["info"] = null;
  private lastError: EngineErrorPayload | null = null;
  private resolvedPath: string | null = null;
  private stdoutBuffer = "";
  private stderrTail = "";
  private pending = new Map<string, PendingRequest>();
  private startingPromise: Promise<EngineStatus> | null = null;
  private stopping = false;

  getStatus(): EngineStatus {
    return {
      state: this.state,
      info: this.info,
      error: this.lastError,
      enginePath: this.resolvedPath
    };
  }

  onEvent(listener: (event: EngineEvent) => void): () => void {
    this.on("event", listener);
    return () => this.off("event", listener);
  }

  async ensureStarted(): Promise<EngineStatus> {
    if (this.state === "ready" && this.child) return this.getStatus();
    if (this.startingPromise) return this.startingPromise;
    this.startingPromise = this.start().finally(() => {
      this.startingPromise = null;
    });
    return this.startingPromise;
  }

  async start(): Promise<EngineStatus> {
    if (this.state === "ready" && this.child) return this.getStatus();
    this.resolvedPath = this.resolveEnginePath();
    this.lastError = null;
    this.updateStatus("starting");

    if (!this.resolvedPath) {
      return this.fail(
        "ENGINE_NOT_FOUND",
        "The RecoverX native engine binary was not found. Build it with `npm run native:build` or reinstall RecoverX."
      );
    }

    this.stopping = false;
    this.stdoutBuffer = "";
    this.stderrTail = "";

    let child: ChildProcessWithoutNullStreams;
    try {
      child = spawn(this.resolvedPath, ["serve"], {
        stdio: ["pipe", "pipe", "pipe"],
        windowsHide: true,
        env: process.env
      });
    } catch (error) {
      return this.fail(
        "ENGINE_START_FAILED",
        `Failed to launch native engine: ${error instanceof Error ? error.message : String(error)}`
      );
    }
    this.child = child;

    const spawned = new Promise<void>((resolve, reject) => {
      const onSpawn = () => {
        child.off("error", onError);
        resolve();
      };
      const onError = (error: Error) => {
        child.off("spawn", onSpawn);
        reject(error);
      };
      child.once("spawn", onSpawn);
      child.once("error", onError);
    });

    child.stdout.setEncoding("utf8");
    child.stdout.on("data", (chunk: string) => this.handleStdout(chunk));
    child.stderr.setEncoding("utf8");
    child.stderr.on("data", (chunk: string) => this.handleStderr(chunk));
    child.on("error", (error) => {
      console.error(`[engine] process error: ${error.message}`);
    });
    child.on("exit", (code, signal) => this.handleExit(child, code, signal));

    try {
      await spawned;
    } catch (error) {
      this.child = null;
      return this.fail(
        "ENGINE_START_FAILED",
        `Could not start native engine at ${this.resolvedPath}: ${
          error instanceof Error ? error.message : String(error)
        }`
      );
    }

    try {
      const rawInfo = await this.sendRawRequest("engine.info", {}, HANDSHAKE_TIMEOUT_MS);
      const parsedInfo = EngineInfoSchema.safeParse(rawInfo);
      if (!parsedInfo.success) {
        throw new EngineClientError({
          code: "ENGINE_PROTOCOL_ERROR",
          message: "Native engine returned an invalid engine.info response",
          details: parsedInfo.error.issues.slice(0, 5),
          recoverable: false
        });
      }
      if (parsedInfo.data.protocolVersion !== PROTOCOL_VERSION) {
        throw new EngineClientError({
          code: "ENGINE_PROTOCOL_MISMATCH",
          message: `Engine protocol ${parsedInfo.data.protocolVersion} is not compatible with desktop protocol ${PROTOCOL_VERSION}`,
          recoverable: false
        });
      }
      this.info = parsedInfo.data;
      this.lastError = null;
      this.updateStatus("ready");
      return this.getStatus();
    } catch (error) {
      const payload = toPayload(error, "ENGINE_START_FAILED");
      this.killChild(child);
      this.child = null;
      this.info = null;
      this.lastError = payload;
      this.updateStatus("error");
      return this.getStatus();
    }
  }

  async request<T = unknown>(
    method: string,
    params: Record<string, unknown>,
    options: RequestOptions = {}
  ): Promise<T> {
    const status = await this.ensureStarted();
    if (status.state !== "ready") {
      throw new EngineClientError(
        status.error ?? {
          code: "ENGINE_UNAVAILABLE",
          message: "Native engine is not ready",
          recoverable: true
        }
      );
    }
    return (await this.sendRawRequest(
      method,
      params,
      options.timeoutMs ?? DEFAULT_REQUEST_TIMEOUT_MS,
      options.signal
    )) as T;
  }

  async restart(): Promise<EngineStatus> {
    await this.stop();
    return this.start();
  }

  async stop(): Promise<void> {
    const child = this.child;
    if (!child) {
      this.info = null;
      this.lastError = null;
      this.updateStatus("stopped");
      return;
    }
    this.stopping = true;
    this.rejectAll(
      new EngineClientError({
        code: "ENGINE_STOPPED",
        message: "Native engine was stopped",
        recoverable: false
      })
    );

    await new Promise<void>((resolve) => {
      let settled = false;
      const finish = () => {
        if (settled) return;
        settled = true;
        clearTimeout(timer);
        resolve();
      };
      const timer = setTimeout(() => {
        try {
          child.kill();
        } catch {
          // Process already exited.
        }
        finish();
      }, 1_500);
      child.once("exit", finish);
      try {
        child.stdin.end();
      } catch {
        // stdin already closed.
      }
    });

    if (this.child === child) this.child = null;
    this.info = null;
    this.lastError = null;
    this.updateStatus("stopped");
  }

  private sendRawRequest(
    method: string,
    params: Record<string, unknown>,
    timeoutMs: number,
    signal?: AbortSignal
  ): Promise<unknown> {
    return new Promise((resolve, reject) => {
      const child = this.child;
      if (!child || !child.stdin.writable) {
        reject(
          new EngineClientError({
            code: "ENGINE_CRASHED",
            message: "Native engine is not running",
            recoverable: true
          })
        );
        return;
      }
      if (signal?.aborted) {
        reject(
          new EngineClientError({
            code: "ENGINE_CANCELLED",
            message: "Request was cancelled",
            recoverable: true
          })
        );
        return;
      }

      const id = randomUUID();
      const cleanup = () => {
        const entry = this.pending.get(id);
        if (entry) clearTimeout(entry.timer);
        this.pending.delete(id);
        if (signal) signal.removeEventListener("abort", onAbort);
      };
      const onAbort = () => {
        cleanup();
        reject(
          new EngineClientError({
            code: "ENGINE_CANCELLED",
            message: "Request was cancelled",
            recoverable: true
          })
        );
      };
      const timer = setTimeout(() => {
        cleanup();
        reject(
          new EngineClientError({
            code: "ENGINE_TIMEOUT",
            message: `Native engine did not respond to ${method} within ${timeoutMs}ms`,
            recoverable: true
          })
        );
      }, timeoutMs);

      this.pending.set(id, { method, resolve, reject, timer, cleanup });
      if (signal) signal.addEventListener("abort", onAbort, { once: true });

      const line = `${JSON.stringify({ id, method, params })}\n`;
      child.stdin.write(line, (error?: Error | null) => {
        if (error) {
          cleanup();
          reject(
            new EngineClientError({
              code: "ENGINE_CRASHED",
              message: `Failed to write to native engine: ${error.message}`,
              recoverable: true
            })
          );
        }
      });
    });
  }

  private handleStdout(chunk: string): void {
    this.stdoutBuffer += chunk;
    let newlineIndex = this.stdoutBuffer.indexOf("\n");
    while (newlineIndex !== -1) {
      const line = this.stdoutBuffer.slice(0, newlineIndex).replace(/\r$/, "").trim();
      this.stdoutBuffer = this.stdoutBuffer.slice(newlineIndex + 1);
      if (line.length > 0) this.handleLine(line);
      newlineIndex = this.stdoutBuffer.indexOf("\n");
    }
    if (this.stdoutBuffer.length > MAX_STDOUT_LINE_CHARS) {
      console.error("[engine] stdout line exceeded 64MB without newline; discarding buffer");
      this.stdoutBuffer = "";
    }
  }

  private handleLine(line: string): void {
    let raw: unknown;
    try {
      raw = JSON.parse(line);
    } catch {
      console.error("[engine] discarded non-JSON stdout line");
      return;
    }
    const parsed = EngineMessageSchema.safeParse(raw);
    if (!parsed.success) {
      console.error("[engine] discarded stdout line that failed protocol validation");
      return;
    }
    const message = parsed.data;
    if ("event" in message) {
      const event = EngineEventSchema.parse(message.event);
      this.emit("event", event);
      return;
    }
    const entry = this.pending.get(message.id);
    if (!entry) {
      console.warn(`[engine] response for unknown request id ${message.id}`);
      return;
    }
    entry.cleanup();
    if ("error" in message) {
      entry.reject(new EngineClientError(message.error));
    } else {
      entry.resolve(message.result);
    }
  }

  private handleStderr(chunk: string): void {
    this.stderrTail = (this.stderrTail + chunk).slice(-MAX_STDERR_TAIL);
    for (const line of chunk.split(/\r?\n/)) {
      const trimmed = line.trim();
      if (!trimmed) continue;
      console.warn(`[engine] ${trimmed.slice(0, STDERR_LINE_PREVIEW)}`);
    }
  }

  private handleExit(
    child: ChildProcessWithoutNullStreams,
    code: number | null,
    signal: NodeJS.Signals | null
  ): void {
    if (this.child !== child) return;
    this.child = null;
    const wasStopping = this.stopping;
    const exitDetail = `exit code ${code ?? "null"}${signal ? `, signal ${signal}` : ""}`;
    if (!wasStopping) {
      console.error(`[engine] native engine exited unexpectedly (${exitDetail})`);
    }
    this.rejectAll(
      new EngineClientError({
        code: wasStopping ? "ENGINE_STOPPED" : "ENGINE_CRASHED",
        message: wasStopping
          ? "Native engine was stopped"
          : `Native engine exited unexpectedly (${exitDetail})`,
        details: this.stderrTail.trim() ? { stderr: this.stderrTail.trim() } : undefined,
        recoverable: !wasStopping
      })
    );
    this.info = null;
    if (wasStopping) {
      this.lastError = null;
      this.updateStatus("stopped");
    } else {
      this.lastError = {
        code: "ENGINE_CRASHED",
        message: `Native engine exited unexpectedly (${exitDetail})`,
        details: this.stderrTail.trim() ? { stderr: this.stderrTail.trim() } : undefined,
        recoverable: true
      };
      this.updateStatus("error");
    }
  }

  private rejectAll(error: EngineClientError): void {
    const entries = [...this.pending.values()];
    this.pending.clear();
    for (const entry of entries) {
      entry.cleanup();
      entry.reject(error);
    }
  }

  private killChild(child: ChildProcessWithoutNullStreams): void {
    try {
      child.stdin.end();
      child.kill();
    } catch {
      // Process already gone.
    }
  }

  private fail(code: string, message: string): EngineStatus {
    const payload: EngineErrorPayload = { code, message, recoverable: false };
    this.info = null;
    this.lastError = payload;
    this.updateStatus("error");
    return this.getStatus();
  }

  private updateStatus(nextState: EngineStatus["state"]): void {
    this.state = nextState;
    this.emit("status", this.getStatus());
  }

  private resolveEnginePath(): string | null {
    const executable = process.platform === "win32" ? "recoverx-engine.exe" : "recoverx-engine";
    const candidates: string[] = [];
    if (process.env.RECOVERX_ENGINE_PATH) {
      candidates.push(process.env.RECOVERX_ENGINE_PATH);
    }
    if (app.isPackaged) {
      candidates.push(path.join(process.resourcesPath, "bin", executable));
    }
    const appPath = app.getAppPath();
    candidates.push(
      path.join(appPath, "resources", "bin", executable),
      path.join(__dirname, "..", "..", "resources", "bin", executable),
      path.join(appPath, "..", "native", "target", "release", executable),
      path.join(appPath, "..", "native", "target", "debug", executable)
    );
    for (const candidate of candidates) {
      if (existsSync(candidate)) return path.resolve(candidate);
    }
    return null;
  }
}

export function toPayload(error: unknown, fallbackCode = "ENGINE_ERROR"): EngineErrorPayload {
  if (error instanceof EngineClientError) return error.payload;
  if (error instanceof Error) {
    return {
      code: fallbackCode,
      message: error.message,
      recoverable: false
    };
  }
  return {
    code: fallbackCode,
    message: String(error),
    recoverable: false
  };
}
