import { useState } from "react";
import {
  notificationMeta,
  todayISO,
  type DailyTask,
  type NotificationKind,
  type PetNotification,
  type ScheduleMeeting,
} from "./notifications";

type Props = {
  notifications: PetNotification[];
  meetings: ScheduleMeeting[];
  tasks: DailyTask[];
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

export default function TodayAlertsView({
  notifications,
  meetings,
  tasks,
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
  const [meetingTitle, setMeetingTitle] = useState("");
  const [meetingTime, setMeetingTime] = useState(() => {
    const d = new Date(Date.now() + 10 * 60_000);
    return `${String(d.getHours()).padStart(2, "0")}:${String(d.getMinutes()).padStart(2, "0")}`;
  });
  const [taskTitle, setTaskTitle] = useState("");
  const [taskPriority, setTaskPriority] = useState<"high" | "normal">("high");

  const todayMeetings = meetings
    .filter((m) => m.dateISO === todayISO())
    .sort((a, b) => a.timeHHMM.localeCompare(b.timeHHMM));
  const unreadCount = notifications.filter((n) => !n.read && !n.dismissed).length;

  return (
    <div className="inbox-layout">
      <div className="inbox-connector-note">
        <div>
          <strong>Live Pet Heads-Up Alerts</strong>
          <span>
            Meetings, priority tasks, and incoming messages pop up right above your pet like a mobile notification.
            Live Gmail / Outlook / Google Calendar sync requires connecting an account (never faked locally).
          </span>
        </div>
        <div className="inbox-test-btns">
          <button type="button" className="subtle-button" onClick={() => onSendTestAlert("mail")}>
            ✉ Test Mail
          </button>
          <button type="button" className="subtle-button" onClick={() => onSendTestAlert("meeting")}>
            ◷ Test Meeting
          </button>
          <button type="button" className="subtle-button" onClick={() => onSendTestAlert("message")}>
            ✦ Test Message
          </button>
        </div>
      </div>

      <div className="inbox-grid">
        <section className="inbox-panel">
          <div className="inbox-panel-head">
            <h3>Today’s Meetings</h3>
            <small>{todayMeetings.filter((m) => !m.done).length} upcoming</small>
          </div>
          <form
            className="inbox-add-row"
            onSubmit={(e) => {
              e.preventDefault();
              if (!meetingTitle.trim()) return;
              onAddMeeting(meetingTitle.trim(), meetingTime);
              setMeetingTitle("");
            }}
          >
            <input
              value={meetingTitle}
              onChange={(e) => setMeetingTitle(e.target.value)}
              placeholder="Meeting title (e.g. Standup)"
              aria-label="Meeting title"
            />
            <input
              type="time"
              value={meetingTime}
              onChange={(e) => setMeetingTime(e.target.value)}
              aria-label="Meeting time"
            />
            <button type="submit" className="primary-button">Add</button>
          </form>
          <div className="inbox-list">
            {todayMeetings.length === 0 && (
              <div className="empty-state">No meetings scheduled for today. Add one to get a banner alert 10 min before and at start time.</div>
            )}
            {todayMeetings.map((m) => (
              <div key={m.id} className={`inbox-item ${m.done ? "is-done" : ""}`}>
                <span className="inbox-time-badge">{m.timeHHMM}</span>
                <strong>{m.title}</strong>
                <div className="inbox-item-actions">
                  <button type="button" className="subtle-button" onClick={() => onToggleMeeting(m.id)}>
                    {m.done ? "Undo" : "Done"}
                  </button>
                  <button type="button" className="subtle-button" onClick={() => onDeleteMeeting(m.id)} aria-label="Delete meeting">
                    ×
                  </button>
                </div>
              </div>
            ))}
          </div>
        </section>

        <section className="inbox-panel">
          <div className="inbox-panel-head">
            <h3>Today’s Plan &amp; Priority Tasks</h3>
            <small>{tasks.filter((t) => !t.done).length} open</small>
          </div>
          <form
            className="inbox-add-row"
            onSubmit={(e) => {
              e.preventDefault();
              if (!taskTitle.trim()) return;
              onAddTask(taskTitle.trim(), taskPriority);
              setTaskTitle("");
            }}
          >
            <input
              value={taskTitle}
              onChange={(e) => setTaskTitle(e.target.value)}
              placeholder="Important task for today…"
              aria-label="Task title"
            />
            <select
              value={taskPriority}
              onChange={(e) => setTaskPriority(e.target.value as "high" | "normal")}
              aria-label="Task priority"
            >
              <option value="high">High</option>
              <option value="normal">Normal</option>
            </select>
            <button type="submit" className="primary-button">Add</button>
          </form>
          <div className="inbox-list">
            {tasks.length === 0 && (
              <div className="empty-state">Add your key priorities for today. Ask “today plan” in chat to see them anytime.</div>
            )}
            {tasks.map((t) => (
              <div key={t.id} className={`inbox-item ${t.done ? "is-done" : ""}`}>
                <span className={`inbox-prio ${t.priority}`}>{t.priority === "high" ? "HIGH" : "PLAN"}</span>
                <strong>{t.title}</strong>
                <div className="inbox-item-actions">
                  <button type="button" className="subtle-button" onClick={() => onToggleTask(t.id)}>
                    {t.done ? "Undo" : "Done"}
                  </button>
                  <button type="button" className="subtle-button" onClick={() => onDeleteTask(t.id)} aria-label="Delete task">
                    ×
                  </button>
                </div>
              </div>
            ))}
          </div>
        </section>

        <section className="inbox-panel inbox-panel-wide">
          <div className="inbox-panel-head">
            <h3>Notification Feed {unreadCount > 0 ? `(${unreadCount} new)` : ""}</h3>
            <button type="button" className="subtle-button" onClick={onClearNotifications} disabled={notifications.length === 0}>
              Clear all
            </button>
          </div>
          <div className="inbox-list">
            {notifications.length === 0 && (
              <div className="empty-state">No alerts yet. Try “Test Mail” or “Test Meeting” above to preview the mobile-style banner above your pet.</div>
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
                      <span className="notif-kind-tag" style={{ color: meta.color }}>{meta.label}</span>
                      <strong>{n.title}</strong>
                      <small>{n.timeLabel ?? new Date(n.createdAt).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" })}</small>
                    </div>
                    <p>{n.body}</p>
                  </div>
                  {!n.dismissed && (
                    <button type="button" className="subtle-button" onClick={() => onDismissNotification(n.id)}>
                      Dismiss
                    </button>
                  )}
                </div>
              );
            })}
          </div>
        </section>
      </div>
    </div>
  );
}
