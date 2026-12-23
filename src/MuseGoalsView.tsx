import { useRef, useState } from "react";
import Chip from "@mui/material/Chip";
import LinearProgress from "@mui/material/LinearProgress";
import {
  AlarmClock,
  AlertCircle,
  AlertTriangle,
  Ban,
  BellRing,
  BookOpen,
  Check,
  CheckCircle2,
  Circle,
  FileText,
  Loader2,
  Pause,
  Play,
  RotateCcw,
  Target,
  X,
  XCircle,
} from "lucide-react";
import { Button } from "@/components/ui/button";
import { Card } from "@/components/ui/card";
import { useQuinciStagger } from "@/lib/motion";
import type { GoalRecord, GoalStatus, GoalStepStatus } from "./agentClient";
import type { MuseReminder } from "./museAgent";

type Props = {
  goals: GoalRecord[];
  reminders: MuseReminder[];
  busy: boolean;
  goalError?: string;
  onStartGoal: (goalText: string) => Promise<void>;
  onApproveStep: (goalId: string, stepId: string) => Promise<void>;
  onRejectStep: (goalId: string, stepId: string) => Promise<void>;
  onPauseGoal: (goalId: string) => Promise<void>;
  onResumeGoal: (goalId: string) => Promise<void>;
  onCancelGoal: (goalId: string) => Promise<void>;
  onRetryStep: (goalId: string, stepId: string) => Promise<void>;
  onDeleteGoal: (goalId: string) => Promise<void>;
  onToggleReminder: (reminderId: string) => void;
  onDeleteReminder: (reminderId: string) => void;
};

const STEP_BADGE: Record<GoalStepStatus, string> = {
  pending: "Pending",
  running: "Running",
  waiting_for_approval: "Needs Approval",
  completed: "Completed",
  failed: "Failed",
  rejected: "Rejected",
  cancelled: "Cancelled",
};

const GOAL_BADGE: Record<GoalStatus, string> = {
  draft: "Draft",
  planned: "Planned",
  ready: "Ready",
  running: "Running",
  paused: "Paused",
  waiting_for_approval: "Approval needed",
  completed: "Completed",
  failed: "Failed",
  cancelled: "Cancelled",
};

function StepIcon({ status }: { status: GoalStepStatus }) {
  switch (status) {
    case "completed":
      return <CheckCircle2 className="h-3.5 w-3.5 shrink-0 text-[var(--q-success)]" aria-hidden="true" />;
    case "running":
      return <Loader2 className="h-3.5 w-3.5 shrink-0 animate-spin text-[var(--q-accent)]" aria-hidden="true" />;
    case "waiting_for_approval":
      return <AlertTriangle className="h-3.5 w-3.5 shrink-0 text-[var(--q-warning)]" aria-hidden="true" />;
    case "failed":
      return <AlertCircle className="h-3.5 w-3.5 shrink-0 text-[var(--q-danger)]" aria-hidden="true" />;
    case "rejected":
      return <XCircle className="h-3.5 w-3.5 shrink-0 text-[var(--q-danger)]" aria-hidden="true" />;
    case "cancelled":
      return <Ban className="h-3.5 w-3.5 shrink-0 text-[var(--q-ink-muted)]" aria-hidden="true" />;
    default:
      return <Circle className="h-3.5 w-3.5 shrink-0 text-[var(--q-ink-muted)]" aria-hidden="true" />;
  }
}

export default function MuseGoalsView({
  goals,
  reminders,
  busy,
  goalError = "",
  onStartGoal,
  onApproveStep,
  onRejectStep,
  onPauseGoal,
  onResumeGoal,
  onCancelGoal,
  onRetryStep,
  onDeleteGoal,
  onToggleReminder,
  onDeleteReminder,
}: Props) {
  const containerRef = useRef<HTMLDivElement>(null);
  const [goalInput, setGoalInput] = useState("");
  const [busyStepIds, setBusyStepIds] = useState<Record<string, boolean>>({});
  const [busyGoalIds, setBusyGoalIds] = useState<Record<string, boolean>>({});

  useQuinciStagger(containerRef, ".muse-goal-card, .muse-reminder-card", [goals.length, reminders.length]);

  const runStepAction = async (stepId: string, action: () => Promise<void>) => {
    if (busyStepIds[stepId]) return;
    setBusyStepIds((prev) => ({ ...prev, [stepId]: true }));
    try {
      await action();
    } finally {
      setBusyStepIds((prev) => {
        const next = { ...prev };
        delete next[stepId];
        return next;
      });
    }
  };

  const runGoalAction = async (goalId: string, action: () => Promise<void>) => {
    if (busyGoalIds[goalId]) return;
    setBusyGoalIds((prev) => ({ ...prev, [goalId]: true }));
    try {
      await action();
    } finally {
      setBusyGoalIds((prev) => {
        const next = { ...prev };
        delete next[goalId];
        return next;
      });
    }
  };

  const submit = async (e: React.FormEvent) => {
    e.preventDefault();
    const trimmed = goalInput.trim();
    if (!trimmed || busy) return;
    setGoalInput("");
    await onStartGoal(trimmed);
  };

  return (
    <div ref={containerRef} className="muse-layout">
      <form className="task-composer" onSubmit={(e) => void submit(e)}>
        <textarea
          aria-label="Describe an autonomous goal"
          value={goalInput}
          onChange={(e) => setGoalInput(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === "Enter" && !e.shiftKey) {
              e.preventDefault();
              void submit(e);
            }
          }}
          placeholder="Give Hana a multi-step goal (e.g. “Review my notes and save a sprint plan” or “Remind me in 15 min to review PRs”)…"
        />
        <div className="composer-footer">
          <span>Read steps run safely · Write and action steps pause for your approval</span>
          <button disabled={!goalInput.trim() || busy}>{busy ? "Running…" : "Start Goal →"}</button>
        </div>
      </form>

      {goalError && (
        <div className="rounded-lg border border-[rgba(220,38,38,0.22)] bg-[var(--q-danger-soft)] px-3 py-2 text-xs font-medium text-[var(--q-danger)]">
          {goalError}
        </div>
      )}

      <div className="task-suggestions">
        <span>GOAL TEMPLATES</span>
        <button
          type="button"
          className="inline-flex items-center gap-1.5"
          onClick={() => void onStartGoal("Review my notes and save a weekly plan")}
          disabled={busy}
        >
          <BookOpen className="h-3.5 w-3.5 text-[var(--q-accent)]" aria-hidden="true" />
          Plan from notes
        </button>
        <button
          type="button"
          className="inline-flex items-center gap-1.5"
          onClick={() => void onStartGoal("Find readme files and save a project summary")}
          disabled={busy}
        >
          <FileText className="h-3.5 w-3.5 text-[var(--q-info)]" aria-hidden="true" />
          Summarize workspace docs
        </button>
        <button
          type="button"
          className="inline-flex items-center gap-1.5"
          onClick={() => void onStartGoal("Remind me in 15 min to take a stretch break")}
          disabled={busy}
        >
          <AlarmClock className="h-3.5 w-3.5 text-[var(--q-warning)]" aria-hidden="true" />
          15m reminder
        </button>
      </div>

      <div className="muse-columns">
        <section className="muse-goals-col" aria-label="Autonomous goals">
          <div className="flex items-center justify-between gap-2">
            <h3 className="flex items-center gap-1.5">
              <Target className="h-4 w-4 text-[var(--q-accent)]" aria-hidden="true" />
              Active &amp; Recent Goals
            </h3>
            <span className="text-[11px] font-medium text-[var(--q-ink-muted)] tabular-nums">
              {goals.length} {goals.length === 1 ? "goal" : "goals"}
            </span>
          </div>
          {goals.length === 0 && (
            <div className="empty-state rounded-xl border border-dashed border-[var(--q-border-strong)] bg-[var(--q-bg-surface)]">
              No goals yet. Give Hana a multi-step objective above — it will plan steps, run read-only checks, and ask for approval before writing or taking actions.
            </div>
          )}
          {goals.map((goal) => {
            const goalBusy = Boolean(busyGoalIds[goal.id]);
            const canPause = goal.status === "running" || goal.status === "ready";
            const canResume = goal.status === "paused";
            const canCancel =
              goal.status === "running" ||
              goal.status === "ready" ||
              goal.status === "paused" ||
              goal.status === "waiting_for_approval";
            const canDelete = goal.status !== "running";
            const doneCount = goal.steps.filter((s) => s.status === "completed").length;
            const totalSteps = Math.max(goal.steps.length, 1);
            const progressPct = Math.round((doneCount / totalSteps) * 100);

            return (
              <Card key={goal.id} className={`muse-goal-card status-${goal.status}`}>
                <header className="muse-goal-head">
                  <div className="min-w-0 flex-1">
                    <strong>{goal.objective}</strong>
                    <small>
                      {doneCount}/{goal.steps.length} steps · {new Date(goal.updatedAtMs).toLocaleString()}
                    </small>
                  </div>
                  <div className="muse-goal-meta">
                    <span className={`muse-pill pill-${goal.status === "completed" ? "done" : goal.status}`}>
                      {GOAL_BADGE[goal.status]}
                    </span>
                    {canPause && (
                      <Button
                        type="button"
                        variant="subtle"
                        size="sm"
                        disabled={goalBusy}
                        onClick={() => void runGoalAction(goal.id, () => onPauseGoal(goal.id))}
                      >
                        <Pause className="h-3 w-3" aria-hidden="true" />
                        Pause
                      </Button>
                    )}
                    {canResume && (
                      <Button
                        type="button"
                        variant="subtle"
                        size="sm"
                        disabled={goalBusy}
                        onClick={() => void runGoalAction(goal.id, () => onResumeGoal(goal.id))}
                      >
                        <Play className="h-3 w-3" aria-hidden="true" />
                        Resume
                      </Button>
                    )}
                    {canCancel && (
                      <Button
                        type="button"
                        variant="subtle"
                        size="sm"
                        disabled={goalBusy}
                        onClick={() => void runGoalAction(goal.id, () => onCancelGoal(goal.id))}
                      >
                        Cancel
                      </Button>
                    )}
                    {canDelete && (
                      <Button
                        type="button"
                        variant="subtle"
                        size="icon"
                        disabled={goalBusy}
                        onClick={() => void runGoalAction(goal.id, () => onDeleteGoal(goal.id))}
                        aria-label="Remove goal"
                      >
                        <X className="h-3.5 w-3.5" aria-hidden="true" />
                      </Button>
                    )}
                  </div>
                </header>

                {goal.steps.length > 0 && (
                  <LinearProgress
                    variant={goal.status === "running" && doneCount === 0 ? "indeterminate" : "determinate"}
                    value={progressPct}
                    color={
                      goal.status === "waiting_for_approval"
                        ? "warning"
                        : goal.status === "completed"
                          ? "success"
                          : goal.status === "failed"
                            ? "error"
                            : "primary"
                    }
                  />
                )}

                {goal.lastError && (
                  <div className="rounded-lg border border-[rgba(220,38,38,0.22)] bg-[var(--q-danger-soft)] px-3 py-2 text-[11px] font-medium text-[var(--q-danger)]">
                    {goal.lastError}
                  </div>
                )}

                <ol className="muse-steps m-0 list-none space-y-2 p-0">
                  {goal.steps.map((step, idx) => {
                    const stepBusy = Boolean(busyStepIds[step.id]);
                    const canRetry = step.status === "failed" && step.retryCount < step.maxRetries;
                    return (
                      <li
                        key={step.id}
                        className={`muse-step step-${step.status} rounded-lg border border-[var(--q-border)] bg-[var(--q-bg-surface-subtle)] px-3 py-2.5`}
                      >
                        <div className="muse-step-row">
                          <span className="flex min-w-0 items-center gap-2 font-medium">
                            <StepIcon status={step.status} />
                            <span className="text-[10.5px] font-semibold text-[var(--q-ink-muted)] tabular-nums">
                              {idx + 1}.
                            </span>
                            <span className="truncate">
                              {step.title}
                              {step.toolName && step.kind === "tool_action" ? ` (${step.toolName})` : ""}
                            </span>
                          </span>
                          <small className="shrink-0">
                            <Chip
                              size="small"
                              label={STEP_BADGE[step.status]}
                              color={
                                step.status === "completed"
                                  ? "success"
                                  : step.status === "waiting_for_approval"
                                    ? "warning"
                                    : step.status === "failed" || step.status === "rejected"
                                      ? "error"
                                      : step.status === "running"
                                        ? "primary"
                                        : "default"
                              }
                              variant="outlined"
                              sx={{ height: 20, fontSize: "0.625rem" }}
                            />
                          </small>
                        </div>
                        {step.output && <pre className="muse-step-output">{step.output}</pre>}
                        {step.error && (
                          <div className="mt-1.5 rounded-md border border-[rgba(220,38,38,0.2)] bg-[var(--q-danger-soft)] px-2.5 py-1.5 text-[11px] text-[var(--q-danger)]">
                            {step.error}
                          </div>
                        )}
                        {step.status === "waiting_for_approval" && (
                          <div className="muse-approval-bar">
                            <span className="flex items-center gap-1.5">
                              <AlertTriangle className="h-3.5 w-3.5 shrink-0 text-[var(--q-warning)]" aria-hidden="true" />
                              Approve this {step.kind.replace("_", " ")} action?
                            </span>
                            <div className="flex items-center gap-1.5">
                              <Button
                                type="button"
                                size="sm"
                                disabled={stepBusy}
                                onClick={() => void runStepAction(step.id, () => onApproveStep(goal.id, step.id))}
                              >
                                {stepBusy ? "Approving…" : "Approve"}
                              </Button>
                              <Button
                                type="button"
                                variant="subtle"
                                size="sm"
                                disabled={stepBusy}
                                onClick={() => void runStepAction(step.id, () => onRejectStep(goal.id, step.id))}
                              >
                                Reject
                              </Button>
                            </div>
                          </div>
                        )}
                        {canRetry && (
                          <div className="muse-approval-bar">
                            <span>
                              Step failed ({step.retryCount}/{step.maxRetries} retries used)
                            </span>
                            <div>
                              <Button
                                type="button"
                                variant="subtle"
                                size="sm"
                                disabled={stepBusy}
                                onClick={() => void runStepAction(step.id, () => onRetryStep(goal.id, step.id))}
                              >
                                <RotateCcw className="h-3 w-3" aria-hidden="true" />
                                Retry
                              </Button>
                            </div>
                          </div>
                        )}
                      </li>
                    );
                  })}
                </ol>
              </Card>
            );
          })}
        </section>

        <aside className="muse-sentinel-col" aria-label="Sentinel reminders">
          <div className="flex items-center justify-between gap-2">
            <h3 className="flex items-center gap-1.5">
              <BellRing className="h-4 w-4 text-[var(--q-warning)]" aria-hidden="true" />
              Sentinel Watch
            </h3>
            <span className="text-[11px] font-medium text-[var(--q-ink-muted)] tabular-nums">
              {reminders.filter((r) => !r.done).length} active
            </span>
          </div>
          {reminders.length === 0 && (
            <div className="empty-state rounded-xl border border-dashed border-[var(--q-border-strong)] bg-[var(--q-bg-surface)]">
              No scheduled reminders. Try “Remind me in 15 min to check build” — Hana will nudge you when due.
            </div>
          )}
          {reminders.map((rem) => {
            const overdue = !rem.done && rem.dueAt <= Date.now();
            return (
              <div key={rem.id} className={`muse-reminder-card ${rem.done ? "is-done" : overdue ? "is-due" : ""}`}>
                <div className="min-w-0 flex-1">
                  <strong className={rem.done ? "line-through text-[var(--q-ink-muted)]" : ""}>{rem.text}</strong>
                  <small>
                    {rem.done
                      ? "Completed"
                      : overdue
                        ? "Due now!"
                        : `Due ${new Date(rem.dueAt).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" })}`}
                  </small>
                </div>
                <div className="muse-reminder-actions">
                  <Button type="button" variant="subtle" size="sm" onClick={() => onToggleReminder(rem.id)}>
                    {rem.done ? (
                      <>
                        <RotateCcw className="h-3 w-3" aria-hidden="true" />
                        Reopen
                      </>
                    ) : (
                      <>
                        <Check className="h-3 w-3" aria-hidden="true" />
                        Done
                      </>
                    )}
                  </Button>
                  <Button
                    type="button"
                    variant="subtle"
                    size="icon"
                    onClick={() => onDeleteReminder(rem.id)}
                    aria-label="Delete reminder"
                  >
                    <X className="h-3.5 w-3.5" aria-hidden="true" />
                  </Button>
                </div>
              </div>
            );
          })}
        </aside>
      </div>
    </div>
  );
}
