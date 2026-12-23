import { useRef, useState } from "react";
import Chip from "@mui/material/Chip";
import Divider from "@mui/material/Divider";
import {
  Bell,
  CalendarClock,
  Check,
  Clock,
  Mail,
  Pencil,
  Plus,
  Sparkles,
  Trash2,
  Undo2,
  X,
} from "lucide-react";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card";
import { Input } from "@/components/ui/input";
import { useQuinciStagger } from "@/lib/motion";
import {
  notificationMeta,
  todayISO,
  type DailyTask,
  type NotificationKind,
  type PetNotification,
  type ScheduleMeeting,
} from "./notifications";
import {
  localTimezoneName,
  type ProactiveContextSummary,
  type ProactiveReminder,
} from "./proactive";

type Props = {
  notifications: PetNotification[];
  meetings: ScheduleMeeting[];
  tasks: DailyTask[];
  proactiveReminders?: ProactiveReminder[];
  proactiveSummary?: ProactiveContextSummary | null;
  proactiveError?: string;
  onCreateReminder?: (input: { title: string; description: string; scheduledAtMs: number; timezone: string }) => Promise<void>;
  onUpdateReminder?: (input: { id: string; title: string; description: string; scheduledAtMs: number; timezone: string }) => Promise<void>;
  onCompleteReminder?: (id: string) => Promise<void>;
  onSnoozeReminder?: (id: string, minutes: number) => Promise<void>;
  onDeleteReminder?: (id: string) => Promise<void>;
  onAddMeeting: (title: string, timeHHMM: string) => void;
  onToggleMeeting: (id: string) => void;
  onDeleteMeeting: (id: string) => void;
  onAddTask: (title: string, priority: "high" | "normal") => void;
  onToggleTask: (id: string) => void;
  onDeleteTask: (id: string) => void;
  onDismissNotification: (id: string) => void;
  onClearNotifications: () => void;
  onSendTestAlert: (kind: NotificationKind) => void;
};

function formatReminderDescription(description: string): string {
  const trimmed = description.trim();
  if (!trimmed) return "";
  if (/^scheduled from goal\s+goal_[a-z0-9_-]+$/i.test(trimmed)) {
    return "Scheduled from autonomous goal";
  }
  return trimmed.replace(/\bgoal_[a-z0-9_-]{8,}\b/gi, "autonomous goal");
}

function reminderChipProps(status: ProactiveReminder["status"]): {
  label: string;
  color: "error" | "warning" | "success" | "default" | "info";
} {
  switch (status) {
    case "due":
      return { label: "DUE", color: "error" };
    case "snoozed":
      return { label: "SNOOZED", color: "warning" };
    case "completed":
      return { label: "COMPLETED", color: "success" };
    case "cancelled":
      return { label: "CANCELLED", color: "default" };
    default:
      return { label: "PENDING", color: "info" };
  }
}

export default function TodayAlertsView({
  notifications,
  meetings,
  tasks,
  proactiveReminders = [],
  proactiveSummary = null,
  proactiveError = "",
  onCreateReminder,
  onUpdateReminder,
  onCompleteReminder,
  onSnoozeReminder,
  onDeleteReminder,
  onAddMeeting,
  onToggleMeeting,
  onDeleteMeeting,
  onAddTask,
  onToggleTask,
  onDeleteTask,
  onDismissNotification,
  onClearNotifications,
  onSendTestAlert,
}: Props) {
  const containerRef = useRef<HTMLDivElement>(null);
  const [meetingTitle, setMeetingTitle] = useState("");
  const [meetingTime, setMeetingTime] = useState(() => {
    const d = new Date(Date.now() + 10 * 60_000);
    return `${String(d.getHours()).padStart(2, "0")}:${String(d.getMinutes()).padStart(2, "0")}`;
  });
  const [taskTitle, setTaskTitle] = useState("");
  const [taskPriority, setTaskPriority] = useState<"high" | "normal">("high");
  const [remTitle, setRemTitle] = useState("");
  const [remDesc, setRemDesc] = useState("");
  const [remTime, setRemTime] = useState(() => {
    const d = new Date(Date.now() + 15 * 60_000);
    const pad = (n: number) => String(n).padStart(2, "0");
    return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}T${pad(d.getHours())}:${pad(d.getMinutes())}`;
  });
  const [editingRemId, setEditingRemId] = useState<string | null>(null);
  const [busyReminderIds, setBusyReminderIds] = useState<Record<string, boolean>>({});

  useQuinciStagger(containerRef, ".quinci-inbox-panel", []);

  const runReminderAction = async (id: string, action: () => Promise<void>) => {
    if (busyReminderIds[id]) return;
    setBusyReminderIds((prev) => ({ ...prev, [id]: true }));
    try {
      await action();
    } finally {
      setBusyReminderIds((prev) => {
        const next = { ...prev };
        delete next[id];
        return next;
      });
    }
  };

  const nowMs = Date.now();
  const overdueReminders = proactiveReminders.filter(
    (r) => r.status === "due" || ((r.status === "pending" || r.status === "snoozed") && r.scheduledAtMs <= nowMs),
  );
  const upcomingReminders = proactiveReminders.filter(
    (r) => (r.status === "pending" || r.status === "snoozed") && r.scheduledAtMs > nowMs,
  );
  const completedReminders = proactiveReminders.filter(
    (r) => r.status === "completed" || r.status === "cancelled",
  );

  const todayMeetings = meetings
    .filter((m) => m.dateISO === todayISO())
    .sort((a, b) => a.timeHHMM.localeCompare(b.timeHHMM));
  const unreadCount = notifications.filter((n) => !n.read && !n.dismissed).length;
  const orderedReminders = [...overdueReminders, ...upcomingReminders, ...completedReminders];

  return (
    <div ref={containerRef} className="inbox-layout">
      <div className="quinci-inbox-panel flex flex-wrap items-center justify-between gap-3 rounded-xl border border-[var(--q-border)] bg-[var(--q-bg-surface)] px-4 py-2.5 shadow-[var(--q-shadow-xs)]">
        <div className="flex min-w-0 flex-1 items-center gap-2.5">
          <span className="grid h-7 w-7 shrink-0 place-items-center rounded-lg bg-[var(--q-accent-soft)] text-[var(--q-accent)]">
            <Bell className="h-3.5 w-3.5" aria-hidden="true" />
          </span>
          <div className="min-w-0">
            <strong className="block text-xs font-semibold text-[var(--q-ink-primary)]">
              Live Pet Heads-Up Alerts
            </strong>
            <span className="block truncate text-[11px] text-[var(--q-ink-secondary)]">
              Meetings, priority tasks, and incoming messages surface above your pet. Connect an account for live sync.
            </span>
          </div>
        </div>
        <div className="inbox-test-btns flex flex-wrap items-center gap-1.5">
          <Button type="button" variant="subtle" size="sm" onClick={() => onSendTestAlert("mail")}>
            <Mail className="h-3.5 w-3.5 text-[var(--q-info)]" aria-hidden="true" />
            Test Mail
          </Button>
          <Button type="button" variant="subtle" size="sm" onClick={() => onSendTestAlert("meeting")}>
            <CalendarClock className="h-3.5 w-3.5 text-[var(--q-warning)]" aria-hidden="true" />
            Test Meeting
          </Button>
          <Button type="button" variant="subtle" size="sm" onClick={() => onSendTestAlert("message")}>
            <Sparkles className="h-3.5 w-3.5 text-[var(--q-accent)]" aria-hidden="true" />
            Test Message
          </Button>
        </div>
      </div>

      <div className="inbox-grid">
        <Card className="inbox-panel quinci-inbox-panel">
          <CardHeader className="inbox-panel-head flex-row items-center justify-between space-y-0 p-0">
            <CardTitle>Today’s Meetings</CardTitle>
            <Badge variant="secondary" className="tabular-nums">
              {todayMeetings.filter((m) => !m.done).length} upcoming
            </Badge>
          </CardHeader>
          <Divider />
          <form
            className="inbox-add-row items-center"
            onSubmit={(e) => {
              e.preventDefault();
              if (!meetingTitle.trim()) return;
              onAddMeeting(meetingTitle.trim(), meetingTime);
              setMeetingTitle("");
            }}
          >
            <Input
              value={meetingTitle}
              onChange={(e) => setMeetingTitle(e.target.value)}
              placeholder="Meeting title (e.g. Standup)"
              aria-label="Meeting title"
              className="min-w-[140px] flex-1"
            />
            <input
              type="time"
              value={meetingTime}
              onChange={(e) => setMeetingTime(e.target.value)}
              aria-label="Meeting time"
              className="h-8 rounded-lg border border-[var(--q-border-strong)] bg-[var(--q-bg-surface)] px-2.5 text-xs text-[var(--q-ink-primary)] shadow-[var(--q-shadow-xs)] tabular-nums"
            />
            <Button type="submit" size="default">
              <Plus className="h-3.5 w-3.5" aria-hidden="true" />
              Add
            </Button>
          </form>
          <CardContent className="inbox-list p-0">
            {todayMeetings.length === 0 && (
              <div className="empty-state rounded-lg border border-dashed border-[var(--q-border)] bg-[var(--q-bg-surface-subtle)]">
                No meetings scheduled for today. Add one to get a banner alert 10 min before and at start time.
              </div>
            )}
            {todayMeetings.map((m) => (
              <div key={m.id} className={`inbox-item ${m.done ? "is-done" : ""}`}>
                <span className="inbox-time-badge">{m.timeHHMM}</span>
                <strong className={m.done ? "line-through text-[var(--q-ink-muted)]" : ""}>{m.title}</strong>
                <div className="inbox-item-actions">
                  <Button type="button" variant="subtle" size="sm" onClick={() => onToggleMeeting(m.id)}>
                    {m.done ? (
                      <>
                        <Undo2 className="h-3 w-3" aria-hidden="true" />
                        Undo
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
                    onClick={() => onDeleteMeeting(m.id)}
                    aria-label="Delete meeting"
                  >
                    <X className="h-3.5 w-3.5" aria-hidden="true" />
                  </Button>
                </div>
              </div>
            ))}
          </CardContent>
        </Card>

        <Card className="inbox-panel quinci-inbox-panel">
          <CardHeader className="inbox-panel-head flex-row items-center justify-between space-y-0 p-0">
            <CardTitle>Today’s Plan &amp; Priority Tasks</CardTitle>
            <Badge variant="secondary" className="tabular-nums">
              {tasks.filter((t) => !t.done).length} open
            </Badge>
          </CardHeader>
          <Divider />
          <form
            className="inbox-add-row items-center"
            onSubmit={(e) => {
              e.preventDefault();
              if (!taskTitle.trim()) return;
              onAddTask(taskTitle.trim(), taskPriority);
              setTaskTitle("");
            }}
          >
            <Input
              value={taskTitle}
              onChange={(e) => setTaskTitle(e.target.value)}
              placeholder="Important task for today…"
              aria-label="Task title"
              className="min-w-[140px] flex-1"
            />
            <select
              value={taskPriority}
              onChange={(e) => setTaskPriority(e.target.value as "high" | "normal")}
              aria-label="Task priority"
              className="h-8 rounded-lg border border-[var(--q-border-strong)] bg-[var(--q-bg-surface)] px-2.5 text-xs font-medium text-[var(--q-ink-primary)] shadow-[var(--q-shadow-xs)]"
            >
              <option value="high">High</option>
              <option value="normal">Normal</option>
            </select>
            <Button type="submit" size="default">
              <Plus className="h-3.5 w-3.5" aria-hidden="true" />
              Add
            </Button>
          </form>
          <CardContent className="inbox-list p-0">
            {tasks.length === 0 && (
              <div className="empty-state rounded-lg border border-dashed border-[var(--q-border)] bg-[var(--q-bg-surface-subtle)]">
                Add your key priorities for today. Ask “today plan” in chat to see them anytime.
              </div>
            )}
            {tasks.map((t) => (
              <div key={t.id} className={`inbox-item ${t.done ? "is-done" : ""}`}>
                <Badge variant={t.priority === "high" ? "destructive" : "success"} className="shrink-0 uppercase">
                  {t.priority === "high" ? "HIGH" : "PLAN"}
                </Badge>
                <strong className={t.done ? "line-through text-[var(--q-ink-muted)]" : ""}>{t.title}</strong>
                <div className="inbox-item-actions">
                  <Button type="button" variant="subtle" size="sm" onClick={() => onToggleTask(t.id)}>
                    {t.done ? (
                      <>
                        <Undo2 className="h-3 w-3" aria-hidden="true" />
                        Undo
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
                    onClick={() => onDeleteTask(t.id)}
                    aria-label="Delete task"
                  >
                    <X className="h-3.5 w-3.5" aria-hidden="true" />
                  </Button>
                </div>
              </div>
            ))}
          </CardContent>
        </Card>

        <Card className="inbox-panel inbox-panel-wide quinci-inbox-panel">
          <CardHeader className="inbox-panel-head flex-row items-center justify-between space-y-0 p-0">
            <CardTitle>Proactive Reminders</CardTitle>
            <small className="text-[11px] text-[var(--q-ink-muted)] tabular-nums">
              {proactiveSummary?.monitoringPaused
                ? "Monitoring paused · Reminders preserved"
                : `${overdueReminders.length} due · ${upcomingReminders.length} upcoming · ${completedReminders.length} completed`}
            </small>
          </CardHeader>
          <Divider />
          {proactiveSummary?.suggestion && (
            <div className="rounded-lg border border-[rgba(79,70,229,0.2)] bg-[var(--q-accent-soft)] px-3 py-2 text-[11.5px] font-medium text-[var(--q-accent)]">
              {proactiveSummary.suggestion}
            </div>
          )}
          {proactiveError && (
            <div className="rounded-lg border border-[rgba(220,38,38,0.2)] bg-[var(--q-danger-soft)] px-3 py-2 text-[11.5px] font-medium text-[var(--q-danger)]">
              {proactiveError}
            </div>
          )}
          {onCreateReminder && (
            <form
              className="inbox-add-row items-center"
              onSubmit={(e) => {
                e.preventDefault();
                const ms = new Date(remTime).getTime();
                if (!remTitle.trim() || !Number.isFinite(ms)) return;
                const tz = localTimezoneName();
                if (editingRemId && onUpdateReminder) {
                  void onUpdateReminder({
                    id: editingRemId,
                    title: remTitle.trim(),
                    description: remDesc.trim(),
                    scheduledAtMs: ms,
                    timezone: tz,
                  }).then(() => {
                    setEditingRemId(null);
                    setRemTitle("");
                    setRemDesc("");
                  });
                } else {
                  void onCreateReminder({
                    title: remTitle.trim(),
                    description: remDesc.trim(),
                    scheduledAtMs: ms,
                    timezone: tz,
                  }).then(() => {
                    setRemTitle("");
                    setRemDesc("");
                  });
                }
              }}
            >
              <Input
                value={remTitle}
                onChange={(e) => setRemTitle(e.target.value)}
                placeholder="Reminder title…"
                aria-label="Proactive reminder title"
                className="min-w-[160px] flex-1"
              />
              <Input
                value={remDesc}
                onChange={(e) => setRemDesc(e.target.value)}
                placeholder="Optional notes…"
                aria-label="Proactive reminder description"
                className="min-w-[140px] flex-[0.8]"
              />
              <input
                type="datetime-local"
                value={remTime}
                onChange={(e) => setRemTime(e.target.value)}
                aria-label="Proactive reminder date and time"
                className="h-8 rounded-lg border border-[var(--q-border-strong)] bg-[var(--q-bg-surface)] px-2.5 text-xs text-[var(--q-ink-primary)] shadow-[var(--q-shadow-xs)] tabular-nums"
              />
              <Button type="submit" size="default">
                {editingRemId ? "Update" : "Schedule"}
              </Button>
              {editingRemId && (
                <Button
                  type="button"
                  variant="subtle"
                  size="default"
                  onClick={() => {
                    setEditingRemId(null);
                    setRemTitle("");
                    setRemDesc("");
                  }}
                >
                  Cancel
                </Button>
              )}
            </form>
          )}
          <CardContent className="inbox-list flex flex-col gap-2.5 p-0" style={{ maxHeight: "none", overflow: "visible" }}>
            {proactiveReminders.length === 0 && (
              <div className="empty-state rounded-lg border border-dashed border-[var(--q-border)] bg-[var(--q-bg-surface-subtle)]">
                No proactive reminders scheduled yet. Create one above — Rust persists and triggers it even when windows are hidden in the tray.
              </div>
            )}
            {orderedReminders.map((r) => {
              const isEligibleForSnooze = r.status === "pending" || r.status === "due" || r.status === "snoozed";
              const isDone = r.status === "completed" || r.status === "cancelled";
              const isBusy = Boolean(busyReminderIds[r.id]);
              const chip = reminderChipProps(r.status);
              const friendlyDescription = formatReminderDescription(r.description);

              return (
                <div
                  key={r.id}
                  className={`inbox-item ${r.status === "completed" ? "is-done" : ""} flex items-center gap-3 rounded-[10px] border border-[var(--q-border)] bg-[var(--q-bg-surface-subtle)] px-3.5 py-3`}
                  style={{ minHeight: 52, textDecoration: "none" }}
                >
                  <Chip
                    label={chip.label}
                    color={chip.color}
                    size="small"
                    variant="outlined"
                    sx={{
                      fontWeight: 700,
                      fontSize: "0.625rem",
                      letterSpacing: "0.04em",
                      height: 22,
                      flexShrink: 0,
                      textDecoration: "none",
                    }}
                  />
                  <div className="min-w-0 flex-1" style={{ textDecoration: "none" }}>
                    <strong
                      className={
                        isDone
                          ? "block text-xs font-semibold text-[var(--q-ink-muted)] line-through"
                          : "block text-xs font-semibold text-[var(--q-ink-primary)]"
                      }
                    >
                      {r.title}
                    </strong>
                    <small
                      className="mt-0.5 block text-[11px] text-[var(--q-ink-muted)] tabular-nums"
                      style={{ textDecoration: "none" }}
                    >
                      {new Date(r.scheduledAtMs).toLocaleString()} ({r.timezone})
                      {friendlyDescription ? ` — ${friendlyDescription}` : ""}
                    </small>
                  </div>
                  <div className="inbox-item-actions shrink-0" style={{ textDecoration: "none" }}>
                    {isEligibleForSnooze && onCompleteReminder && (
                      <Button
                        type="button"
                        variant="subtle"
                        size="sm"
                        disabled={isBusy}
                        onClick={() => void runReminderAction(r.id, () => onCompleteReminder(r.id))}
                      >
                        <Check className="h-3 w-3" aria-hidden="true" />
                        Done
                      </Button>
                    )}
                    {isEligibleForSnooze && onSnoozeReminder && (
                      <Button
                        type="button"
                        variant="subtle"
                        size="sm"
                        disabled={isBusy}
                        onClick={() => void runReminderAction(r.id, () => onSnoozeReminder(r.id, 10))}
                      >
                        <Clock className="h-3 w-3" aria-hidden="true" />
                        Snooze 10 min
                      </Button>
                    )}
                    {isEligibleForSnooze && onUpdateReminder && (
                      <Button
                        type="button"
                        variant="subtle"
                        size="sm"
                        disabled={isBusy}
                        onClick={() => {
                          const d = new Date(r.scheduledAtMs);
                          const pad = (n: number) => String(n).padStart(2, "0");
                          setEditingRemId(r.id);
                          setRemTitle(r.title);
                          setRemDesc(r.description);
                          setRemTime(
                            `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}T${pad(d.getHours())}:${pad(d.getMinutes())}`,
                          );
                        }}
                      >
                        <Pencil className="h-3 w-3" aria-hidden="true" />
                        Edit
                      </Button>
                    )}
                    {onDeleteReminder && (
                      <Button
                        type="button"
                        variant="subtle"
                        size="icon"
                        disabled={isBusy}
                        onClick={() => void runReminderAction(r.id, () => onDeleteReminder(r.id))}
                        aria-label="Delete proactive reminder"
                      >
                        <X className="h-3.5 w-3.5" aria-hidden="true" />
                      </Button>
                    )}
                  </div>
                </div>
              );
            })}
          </CardContent>
        </Card>

        <Card className="inbox-panel inbox-panel-wide quinci-inbox-panel">
          <CardHeader className="inbox-panel-head flex-row items-center justify-between space-y-0 p-0">
            <div className="flex items-center gap-2">
              <CardTitle>Notification Feed {unreadCount > 0 ? `(${unreadCount} new)` : ""}</CardTitle>
            </div>
            <Button
              type="button"
              variant="subtle"
              size="sm"
              onClick={onClearNotifications}
              disabled={notifications.length === 0}
            >
              <Trash2 className="h-3 w-3" aria-hidden="true" />
              Clear all
            </Button>
          </CardHeader>
          <Divider />
          <CardContent className="inbox-list p-0">
            {notifications.length === 0 && (
              <div className="empty-state rounded-lg border border-dashed border-[var(--q-border)] bg-[var(--q-bg-surface-subtle)]">
                No alerts yet. Try “Test Mail” or “Test Meeting” above to preview the mobile-style banner above your pet.
              </div>
            )}
            {notifications.map((n) => {
              const meta = notificationMeta(n.kind);
              return (
                <div
                  key={n.id}
                  className={`inbox-notif-row ${n.read ? "is-read" : ""}`}
                  style={{ "--notif-accent": meta.color } as React.CSSProperties}
                >
                  <span className="notif-icon-pill" style={{ background: meta.color }}>
                    {meta.icon}
                  </span>
                  <div className="inbox-notif-body">
                    <div className="inbox-notif-top">
                      <span className="notif-kind-tag" style={{ color: meta.color }}>
                        {meta.label}
                      </span>
                      <strong>{n.title}</strong>
                      <small>{n.timeLabel ?? new Date(n.createdAt).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" })}</small>
                    </div>
                    <p>{n.body}</p>
                  </div>
                  {!n.dismissed && (
                    <Button type="button" variant="subtle" size="sm" onClick={() => onDismissNotification(n.id)}>
                      Dismiss
                    </Button>
                  )}
                </div>
              );
            })}
          </CardContent>
        </Card>
      </div>
    </div>
  );
}
