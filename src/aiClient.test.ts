import { describe, expect, it } from "vitest";
import { runLocalIntentEngine } from "./aiClient";
import type { LocalNote } from "./assistantData";

const sampleNotes: LocalNote[] = [
  { id: "1", title: "Sprint plan", body: "Ship Mini & Pets gallery", updatedAt: 1000 },
  { id: "2", title: "Groceries", body: "Matcha and oat milk", updatedAt: 2000 },
];

describe("local intent engine", () => {
  it("creates notes from natural phrasing", () => {
    const res = runLocalIntentEngine("save a note: Release — test Blender GLBs", sampleNotes);
    expect(res.actions).toEqual([{ type: "create_note", title: "Release", body: "test Blender GLBs" }]);
    expect(res.mood).toBe("wave");
  });

  it("lists and filters saved notes", () => {
    const all = runLocalIntentEngine("show my notes", sampleNotes);
    expect(all.reply).toContain("Sprint plan");
    const filtered = runLocalIntentEngine("find notes about matcha", sampleNotes);
    expect(filtered.reply).toContain("Groceries");
    expect(filtered.reply).not.toContain("Sprint plan");
  });

  it("builds checklists with multiple separators", () => {
    const res = runLocalIntentEngine("make a checklist: design, build and verify", sampleNotes);
    expect(res.reply).toContain("□ design");
    expect(res.reply).toContain("□ build");
    expect(res.reply).toContain("□ verify");
  });

  it("routes file search safely based on selected folder", () => {
    const withoutFolder = runLocalIntentEngine("find budget in my files", sampleNotes);
    expect(withoutFolder.actions).toEqual([{ type: "open_tab", tab: "files" }]);
    const withFolder = runLocalIntentEngine("find budget in my files", sampleNotes, "D:\\Notes");
    expect(withFolder.actions).toEqual([{ type: "search_files", query: "budget" }]);
  });

  it("opens pet gallery, provider, file manager, task manager, and CPU stats", () => {
    expect(runLocalIntentEngine("change my pet", sampleNotes).actions).toEqual([{ type: "open_tab", tab: "pets" }]);
    expect(runLocalIntentEngine("how do I connect ollama", sampleNotes).actions).toEqual([{ type: "open_tab", tab: "providers" }]);
    expect(runLocalIntentEngine("can you open file manger", sampleNotes).actions).toEqual([{ type: "open_file_manager" }]);
    expect(runLocalIntentEngine("open task manger check cpu level", sampleNotes).actions).toEqual([
      { type: "open_task_manager" },
      { type: "check_system_stats" },
    ]);
    expect(runLocalIntentEngine("close the task manger", sampleNotes).actions).toEqual([{ type: "close_task_manager" }]);
    expect(runLocalIntentEngine("open camera", sampleNotes).actions).toEqual([{ type: "open_app", app: "camera" }]);
    expect(runLocalIntentEngine("close the camera", sampleNotes).actions).toEqual([{ type: "close_app", app: "camera" }]);
    expect(runLocalIntentEngine("add meeting: Standup at 14:30", sampleNotes).actions).toEqual([
      { type: "add_meeting", title: "Standup", timeHHMM: "14:30" },
    ]);
    expect(runLocalIntentEngine("open spotify", sampleNotes).actions).toEqual([{ type: "open_app", app: "spotify" }]);
    expect(runLocalIntentEngine("close discord", sampleNotes).actions).toEqual([{ type: "close_app", app: "discord" }]);
    expect(runLocalIntentEngine("what apps are running", sampleNotes).actions).toEqual([{ type: "list_running_apps" }]);
  });
});
