import { useSyncExternalStore } from "react";

import {
  EngineErrorPayloadSchema,
  ImageReportSchema,
  RecoveryReportSchema,
  ScanProgressSchema,
  ScanResultSchema,
  type EngineErrorPayload,
  type EngineEvent,
  type ImageReport,
  type RecoveryReport,
  type ScanProgress,
  type ScanResult
} from "@shared/contracts";

/**
 * Operation events can arrive over the engine event channel *before* the
 * `scan.start` / `recovery.export` / `imaging.start` invocation resolves with
 * the operation id. This store indexes every event by `requestId` regardless
 * of whether the renderer has seen that id yet, so subscribers always observe
 * the complete sequence once they know the id.
 */
export type OperationTerminal =
  | { kind: "scan"; result: ScanResult }
  | { kind: "export"; result: RecoveryReport }
  | { kind: "imaging"; result: ImageReport }
  | { kind: "error"; error: EngineErrorPayload };

export interface OperationState {
  operationId: string;
  progress: ScanProgress | null;
  terminal: OperationTerminal | null;
}

const MAX_OPERATIONS = 64;

let operations = new Map<string, OperationState>();
const listeners = new Set<() => void>();

function notify(): void {
  for (const listener of listeners) listener();
}

function upsert(
  operationId: string,
  update: (current: OperationState) => OperationState
): OperationState {
  const existing = operations.get(operationId);
  const current: OperationState = existing ?? {
    operationId,
    progress: null,
    terminal: null
  };
  const next = update(current);
  if (existing && next === existing) return existing;

  const nextMap = new Map(operations);
  nextMap.delete(operationId);
  nextMap.set(operationId, next);
  while (nextMap.size > MAX_OPERATIONS) {
    const oldest = nextMap.keys().next().value;
    if (oldest === undefined) break;
    nextMap.delete(oldest);
  }
  operations = nextMap;
  notify();
  return next;
}

/** Register an operation id as soon as the engine has accepted the request. */
export function ensureOperation(operationId: string): void {
  if (!operationId) return;
  if (operations.has(operationId)) return;
  upsert(operationId, (current) => current);
}

/**
 * Consume a validated engine event. Progress and terminal events for the three
 * long-running operations are parsed with the shared Zod contracts; malformed
 * payloads are dropped instead of producing partial/fake state.
 */
export function ingestEngineEvent(event: EngineEvent): boolean {
  const operationId = event.requestId;
  if (!operationId) return false;

  switch (event.type) {
    case "operation.progress": {
      const parsed = ScanProgressSchema.safeParse(event.payload);
      if (!parsed.success) return false;
      upsert(operationId, (current) => {
        if (current.terminal) return current;
        return { ...current, progress: parsed.data };
      });
      return true;
    }
    case "scan.completed": {
      const parsed = ScanResultSchema.safeParse(event.payload);
      if (!parsed.success) return false;
      upsert(operationId, (current) => {
        if (current.terminal) return current;
        return { ...current, terminal: { kind: "scan", result: parsed.data } };
      });
      return true;
    }
    case "recovery.completed": {
      const parsed = RecoveryReportSchema.safeParse(event.payload);
      if (!parsed.success) return false;
      upsert(operationId, (current) => {
        if (current.terminal) return current;
        return { ...current, terminal: { kind: "export", result: parsed.data } };
      });
      return true;
    }
    case "imaging.completed": {
      const parsed = ImageReportSchema.safeParse(event.payload);
      if (!parsed.success) return false;
      upsert(operationId, (current) => {
        if (current.terminal) return current;
        return { ...current, terminal: { kind: "imaging", result: parsed.data } };
      });
      return true;
    }
    case "operation.failed": {
      const parsed = EngineErrorPayloadSchema.safeParse(event.payload);
      if (!parsed.success) return false;
      upsert(operationId, (current) => {
        if (current.terminal) return current;
        return { ...current, terminal: { kind: "error", error: parsed.data } };
      });
      return true;
    }
    default:
      return false;
  }
}

export function getOperation(operationId: string): OperationState | undefined {
  return operations.get(operationId);
}

export function subscribeOperations(listener: () => void): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

/** Reset helper for tests. */
export function resetOperationStore(): void {
  operations = new Map();
  notify();
}

export function useOperation(operationId: string | null): OperationState | undefined {
  return useSyncExternalStore(
    subscribeOperations,
    () => (operationId ? operations.get(operationId) : undefined),
    () => undefined
  );
}
