import { useRef } from "react";
import { Ban, Check, Loader2, ShieldAlert, X } from "lucide-react";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Card } from "@/components/ui/card";
import { useQuinciPopoverMotion } from "@/lib/motion";
import { cn } from "@/lib/utils";
import { isApprovalExpired, type ApprovalRequestEvent, type ExecutionStatusEvent } from "../executionSafety";

type Props = {
  approval: ApprovalRequestEvent | null;
  status: ExecutionStatusEvent | null;
  resolving: boolean;
  onApprove: (approvalId: string) => void;
  onDeny: (approvalId: string) => void;
  onCancel: (executionId: string) => void;
  compact?: boolean;
};

function formatArgs(safeArgs: Record<string, unknown>): string {
  const entries = Object.entries(safeArgs ?? {}).filter(([, v]) => v !== null && v !== undefined && v !== "");
  if (entries.length === 0) return "none";
  return entries.map(([k, v]) => `${k}: ${String(v)}`).join(", ");
}

function riskVariant(risk: string): "destructive" | "warning" | "info" {
  if (risk === "high" || risk === "critical") return "destructive";
  if (risk === "medium") return "warning";
  return "info";
}

export default function ApprovalCard({
  approval,
  status,
  resolving,
  onApprove,
  onDeny,
  onCancel,
  compact = false,
}: Props) {
  const cardRef = useRef<HTMLDivElement>(null);
  const expired = approval ? isApprovalExpired(approval) : false;
  const isRunning = status?.state === "running" || status?.state === "approved" || status?.state === "awaiting_approval";

  useQuinciPopoverMotion(cardRef, [approval?.approvalId, isRunning]);

  if (!approval && !isRunning) return null;

  return (
    <Card
      ref={cardRef}
      role="region"
      aria-label="Execution approval"
      className={cn(
        "exec-approval-card border-[rgba(217,119,6,0.34)] bg-gradient-to-b from-[#FFFDF7] to-[#FFFFFF] shadow-[var(--q-shadow-sm)]",
        compact ? "is-compact mx-2.5 my-1.5 p-2.5" : "my-2 p-3.5",
      )}
    >
      {approval && (
        <div className={cn("flex flex-col", compact ? "gap-2" : "gap-2.5")}>
          <div className="exec-approval-head mb-0 flex items-center justify-between gap-2">
            <div className="flex min-w-0 items-center gap-1.5">
              <span
                className="grid h-6 w-6 shrink-0 place-items-center rounded-md border border-[rgba(217,119,6,0.28)] bg-[var(--q-warning-soft)] text-[var(--q-warning)]"
                aria-hidden="true"
              >
                <ShieldAlert className="h-3.5 w-3.5" />
              </span>
              <strong className="truncate text-xs font-semibold text-[var(--q-ink-primary)]">
                {approval.toolName}
              </strong>
            </div>
            <Badge variant={riskVariant(approval.risk)} className={cn("exec-risk-pill uppercase", `risk-${approval.risk}`)}>
              {approval.risk}
            </Badge>
          </div>

          <div className="exec-approval-body grid gap-1 rounded-lg border border-[var(--q-border)] bg-[var(--q-bg-surface-subtle)] px-2.5 py-2 text-[11px]">
            <div className="flex items-baseline gap-1.5 overflow-hidden">
              <small className="shrink-0 font-semibold text-[var(--q-ink-muted)]">Target:</small>
              <span className="truncate font-mono text-[10.5px] text-[var(--q-ink-primary)]">{approval.target}</span>
            </div>
            <div className="flex items-baseline gap-1.5 overflow-hidden">
              <small className="shrink-0 font-semibold text-[var(--q-ink-muted)]">Args:</small>
              <span className="truncate font-mono text-[10.5px] text-[var(--q-ink-secondary)]">
                {formatArgs(approval.safeArgs)}
              </span>
            </div>
            <div
              className={cn(
                "exec-approval-reason mt-0.5 text-[11px] font-medium leading-snug",
                expired ? "text-[var(--q-danger)]" : "text-[#92400E]",
              )}
            >
              {expired ? "Approval request expired." : approval.reason}
            </div>
          </div>

          <div className="muse-approval-bar mt-0 flex flex-wrap items-center justify-between gap-2 rounded-lg border border-[rgba(79,70,229,0.16)] bg-[var(--q-accent-soft)] px-2.5 py-1.5">
            <span className="font-mono text-[10px] font-semibold uppercase tracking-wide text-[var(--q-accent)]">
              {status?.state ?? "awaiting_approval"}
            </span>
            <div className="flex flex-wrap items-center gap-1.5">
              <Button
                type="button"
                size="sm"
                className="h-7 gap-1 px-2.5"
                disabled={resolving || expired}
                onClick={() => onApprove(approval.approvalId)}
              >
                <Check className="h-3 w-3" aria-hidden="true" />
                <span>Approve</span>
              </Button>
              <Button
                type="button"
                variant="subtle"
                size="sm"
                className="h-7 gap-1 px-2.5"
                disabled={resolving}
                onClick={() => onDeny(approval.approvalId)}
              >
                <X className="h-3 w-3 text-[var(--q-danger)]" aria-hidden="true" />
                <span>Deny</span>
              </Button>
              <Button
                type="button"
                variant="ghost"
                size="sm"
                className="h-7 gap-1 px-2 text-[var(--q-ink-secondary)]"
                onClick={() => onCancel(approval.executionId)}
              >
                <Ban className="h-3 w-3" aria-hidden="true" />
                <span>Cancel</span>
              </Button>
            </div>
          </div>
        </div>
      )}

      {!approval && isRunning && status && (
        <div className="muse-approval-bar mt-0 flex items-center justify-between gap-2 rounded-lg border border-[rgba(79,70,229,0.18)] bg-[var(--q-accent-soft)] px-2.5 py-1.5">
          <span className="inline-flex items-center gap-1.5 text-[11px] font-semibold text-[var(--q-accent)]">
            <Loader2 className="h-3.5 w-3.5 animate-spin" aria-hidden="true" />
            <span>
              {status.toolName}: {status.state}
            </span>
          </span>
          <div>
            <Button
              type="button"
              variant="subtle"
              size="sm"
              className="h-7 gap-1 px-2.5"
              onClick={() => onCancel(status.executionId)}
            >
              <Ban className="h-3 w-3" aria-hidden="true" />
              <span>Cancel</span>
            </Button>
          </div>
        </div>
      )}
    </Card>
  );
}
