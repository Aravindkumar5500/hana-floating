import { describe, expect, it } from "vitest";
import { checkDueMeetings, parseMeetingText, todayISO, type ScheduleMeeting } from "./notifications";

describe("notifications and daily schedule", () => {
  it("parses meeting titles and 12h/24h times", () => {
    expect(parseMeetingText("add meeting: Design sync at 2:30 pm")).toEqual({
      title: "Design sync",
      timeHHMM: "14:30",
    });
    expect(parseMeetingText("schedule meeting Standup 09:15")).toEqual({
      title: "Standup",
      timeHHMM: "09:15",
    });
  });

  it("emits soon and start alerts for today's meetings without duplicates", () => {
    const meeting: ScheduleMeeting = {
      id: "m1",
      title: "Client call",
      timeHHMM: "10:10",
      dateISO: todayISO(),
      notifiedSoon: false,
      notifiedStart: false,
      done: false,
    };
    const soonCheck = checkDueMeetings([meeting], new Date(`${todayISO()}T10:02:00`));
    expect(soonCheck.alerts).toHaveLength(1);
    expect(soonCheck.alerts[0].title).toContain("8 min");
    expect(soonCheck.updated[0].notifiedSoon).toBe(true);

    const repeatCheck = checkDueMeetings(soonCheck.updated, new Date(`${todayISO()}T10:03:00`));
    expect(repeatCheck.alerts).toHaveLength(0);

    const startCheck = checkDueMeetings(soonCheck.updated, new Date(`${todayISO()}T10:10:00`));
    expect(startCheck.alerts).toHaveLength(1);
    expect(startCheck.alerts[0].title).toContain("Meeting now");
    expect(startCheck.updated[0].notifiedStart).toBe(true);
  });
});
