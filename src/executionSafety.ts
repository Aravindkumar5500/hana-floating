import { useCallback, useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";

export type RiskLevel = "low" | "medium" | "high" | "critical";

export type ExecutionState =
  | "pending"
  | "awaiting_approval"
  | "approved"
  | "running"
  | "completed"
  | "denied"
  | "cancelled"
  | "failed"
  | "timed_out";

export type ApprovalRequestEvent = {
  approvalId: string;
  executionId: string;
  toolName: string;
  target: string;
  safeArgs: Record<string, unknown>;
  risk: RiskLevel;
  reason: string;
  expiresAtMs: number;
};

export type ExecutionStatusEvent = {
  executionId: string;
  toolName: string;
  state: ExecutionState;
  message?: string | null;
};

export function createExecutionId(): string {
  return `exec_${crypto.randomUUID()}`;
}

export async function executeGuardedTool(
  toolName: string,
  args: Record<string, unknown>,
  executionId?: string,
): Promise<string> {
  return invoke<string>("execute_guarded_tool", {
    executionId: executionId ?? createExecutionId(),
    toolName,
    args,
    approvalId: null,
  });
}

export async function resolveExecutionApproval(approvalId: string, approved: boolean): Promise<string> {
  return invoke<string>("resolve_execution_approval", { approvalId, approved });
}

export async function cancelExecution(executionId: string): Promise<void> {
  return invoke<void>("cancel_execution", { executionId });
}

export function isApprovalExpired(req: ApprovalRequestEvent, nowMs = Date.now()): boolean {
  return nowMs >= req.expiresAtMs;
}

export function useExecutionSafety() {
  const [pendingApproval, setPendingApproval] = useState<ApprovalRequestEvent | null>(null);
  const [executionStatus, setExecutionStatus] = useState<ExecutionStatusEvent | null>(null);
  const [resolving, setResolving] = useState(false);

  useEffect(() => {
    if (!("__TAURI_INTERNALS__" in window)) return;
    const unlistenReq = listen<ApprovalRequestEvent>("execution://approval-requested", (event) => {
      setPendingApproval(event.payload);
    });
    const unlistenStatus = listen<ExecutionStatusEvent>("execution://status", (event) => {
      setExecutionStatus(event.payload);
      const terminal =
        event.payload.state === "completed" ||
        event.payload.state === "denied" ||
        event.payload.state === "cancelled" ||
        event.payload.state === "failed" ||
        event.payload.state === "timed_out";
      if (terminal) {
        setPendingApproval((curr) => (curr?.executionId === event.payload.executionId ? null : curr));
      }
    });
    return () => {
      void unlistenReq.then((fn) => fn());
      void unlistenStatus.then((fn) => fn());
    };
  }, []);

  const approve = useCallback(async (approvalId: string) => {
    setResolving(true);
    try {
      await resolveExecutionApproval(approvalId, true);
      setPendingApproval((curr) => (curr?.approvalId === approvalId ? null : curr));
    } finally {
      setResolving(false);
    }
  }, []);

  const deny = useCallback(async (approvalId: string) => {
    setResolving(true);
    try {
      await resolveExecutionApproval(approvalId, false);
      setPendingApproval((curr) => (curr?.approvalId === approvalId ? null : curr));
    } finally {
      setResolving(false);
    }
  }, []);

  const cancel = useCallback(async (executionId: string) => {
    try {
      await cancelExecution(executionId);
      setPendingApproval((curr) => (curr?.executionId === executionId ? null : curr));
    } catch {
      // Execution may already have completed.
    }
  }, []);

  return {
    pendingApproval,
    executionStatus,
    resolving,
    approve,
    deny,
    cancel,
  };
}
