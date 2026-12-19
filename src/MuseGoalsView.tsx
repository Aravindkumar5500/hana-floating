import { useState } from "react";
import type { MuseGoal, MuseReminder, MuseStep } from "./museAgent";

type Props = {
  goals: MuseGoal[];
  reminders: MuseReminder[];
  busy: boolean;
  onStartGoal: (goalText: string) => Promise<void>;
  onApproveStep: (goalId: string, stepId: string) => Promise<void>;
  onRejectStep: (goalId: string, stepId: string) => void;
  onDeleteGoal: (goalId: string) => void;
  onToggleReminder: (reminderId: string) => void;
  onDeleteReminder: (reminderId: string) => void;
};

const STEP_BADGE: Record<MuseStep["status"], string> = {
  pending: "○ Pending",
  running: "◌ Running",
  awaiting_approval: "⚠ Needs Approval",
  done: "✓ Done",
  rejected: "✕ Rejected",
  failed: "! Failed",
};

export default function MuseGoalsView({
  goals,
  reminders,
  busy,
  onStartGoal,
  onApproveStep,
  onRejectStep,
  onDeleteGoal,
  onToggleReminder,
  onDeleteReminder,
}: Props) {
  const [goalInput, setGoalInput] = useState("");

  const submit = async (e: React.FormEvent) => {
    e.preventDefault();
    const trimmed = goalInput.trim();
    if (!trimmed || busy) return;
    setGoalInput("");
    await onStartGoal(trimmed);
  };

  return (
    <div className="muse-layout">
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
          placeholder="Give Muse a multi-step goal (e.g. “Review my notes and save a sprint plan” or “Remind me in 15 min to review PRs”)…"
        />
        <div className="composer-footer">
          <span>Read steps run autonomously · Write actions pause for your approval</span>
          <button disabled={!goalInput.trim() || busy}>{busy ? "Running…" : "Start Goal →"}</button>
        </div>
      </form>

      <div className="task-suggestions">
        <span>MUSE TEMPLATES</span>
        <button type="button" onClick={() => void onStartGoal("Review my notes and save a weekly plan")} disabled={busy}>
          ◎ Plan from notes
        </button>
        <button type="button" onClick={() => void onStartGoal("Find readme files and save a project summary")} disabled={busy}>
          ▤ Summarize workspace docs
        </button>
        <button type="button" onClick={() => void onStartGoal("Remind me in 15 min to take a stretch break")} disabled={busy}>
          ◷ 15m Sentinel reminder
        </button>
      </div>

      <div className="muse-columns">
        <section className="muse-goals-col" aria-label="Autonomous goals">
          <h3>Active &amp; Recent Goals</h3>
          {goals.length === 0 && (
            <div className="empty-state">
              No goals yet. Give Muse a multi-step objective above — it will plan steps, run read-only checks, and ask for approval before writing notes or reminders.
            </div>
          )}
          {goals.map((goal) => (
            <article key={goal.id} className={`muse-goal-card status-${goal.status}`}>
              <header className="muse-goal-head">
                <div>
                  <strong>{goal.title}</strong>
                  <small>{new Date(goal.updatedAt).toLocaleString()}</small>
                </div>
                <div className="muse-goal-meta">
                  <span className={`muse-pill pill-${goal.status}`}>
                    {goal.status === "awaiting_approval"
                      ? "Approval needed"
                      : goal.status === "running"
                        ? "Running"
                        : goal.status === "done"
                          ? "Completed"
                          : "Paused"}
                  </span>
                  <button type="button" className="subtle-button" onClick={() => onDeleteGoal(goal.id)} aria-label="Remove goal">
                    ×
                  </button>
                </div>
              </header>

              <ol className="muse-steps">
                {goal.steps.map((step) => (
                  <li key={step.id} className={`muse-step step-${step.status}`}>
                    <div className="muse-step-row">
                      <span>{step.title}</span>
                      <small>{STEP_BADGE[step.status]}</small>
                    </div>
                    {step.output && <pre className="muse-step-output">{step.output}</pre>}
                    {step.status === "awaiting_approval" && (
                      <div className="muse-approval-bar">
                        <span>Approve this {step.kind.replace("_", " ")} action?</span>
                        <div>
                          <button type="button" className="primary-button" onClick={() => void onApproveStep(goal.id, step.id)}>
                            Approve
                          </button>
                          <button type="button" className="subtle-button" onClick={() => onRejectStep(goal.id, step.id)}>
                            Reject
                          </button>
                        </div>
                      </div>
                    )}
                  </li>
                ))}
              </ol>
            </article>
          ))}
        </section>

        <aside className="muse-sentinel-col" aria-label="Sentinel reminders">
          <h3>Sentinel Watch</h3>
          {reminders.length === 0 && (
            <div className="empty-state">
              No scheduled reminders. Try “Remind me in 15 min to check build” — Mochi will nudge you when due.
            </div>
          )}
          {reminders.map((rem) => {
            const overdue = !rem.done && rem.dueAt <= Date.now();
            return (
              <div key={rem.id} className={`muse-reminder-card ${rem.done ? "is-done" : overdue ? "is-due" : ""}`}>
                <div>
                  <strong>{rem.text}</strong>
                  <small>
                    {rem.done
                      ? "Completed"
                      : overdue
                        ? "Due now!"
                        : `Due ${new Date(rem.dueAt).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" })}`}
                  </small>
                </div>
                <div className="muse-reminder-actions">
                  <button type="button" className="subtle-button" onClick={() => onToggleReminder(rem.id)}>
                    {rem.done ? "Reopen" : "Done"}
                  </button>
                  <button type="button" className="subtle-button" onClick={() => onDeleteReminder(rem.id)} aria-label="Delete reminder">
                    ×
                  </button>
                </div>
              </div>
            );
          })}
        </aside>
      </div>
    </div>
  );
}
