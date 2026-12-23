/** @vitest-environment jsdom */
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";

const invokeMock = vi.fn();
const listeners = new Map<string, (event: { payload: unknown }) => void>();

vi.mock("@tauri-apps/api/core", () => ({
  invoke: (...args: unknown[]) => invokeMock(...args),
}));

vi.mock("@tauri-apps/api/event", () => ({
  listen: vi.fn((name: string, cb: (event: { payload: unknown }) => void) => {
    listeners.set(name, cb);
    return Promise.resolve(() => {
      listeners.delete(name);
    });
  }),
}));

import {
  approveGoalStep,
  cancelAgentRun,
  createAndPlanGoal,
  listGoals,
  pauseGoal,
  resumeGoal,
  sendAgentMessage,
  startGoal,
  type GoalRecord,
} from "./agentClient";
import MiniChatPopover from "./MiniChatPopover";
import MuseGoalsView from "./MuseGoalsView";
import { DEFAULT_SETTINGS } from "./settings";

const sampleGoal = (overrides: Partial<GoalRecord> = {}): GoalRecord => ({
  id: "goal_1",
  objective: "Review notes and close Notepad",
  currentStepIndex: 0,
  status: "waiting_for_approval",
  activeRunId: null,
  lastError: null,
  createdAtMs: 1000,
  updatedAtMs: 2000,
  completedAtMs: null,
  steps: [
    {
      id: "step_1",
      index: 0,
      title: "Retrieve relevant memory records",
      kind: "informational",
      toolName: "search_memory",
      toolArgs: {},
      expectedOutcome: "Context",
      requiresApproval: false,
      status: "completed",
      output: "Found 2 records",
      error: null,
      retryCount: 0,
      maxRetries: 2,
      startedAtMs: 1001,
      completedAtMs: 1002,
    },
    {
      id: "step_2",
      index: 1,
      title: "Close Notepad",
      kind: "tool_action",
      toolName: "close_windows_app",
      toolArgs: { appKey: "Notepad" },
      expectedOutcome: "Closed",
      requiresApproval: true,
      status: "waiting_for_approval",
      output: null,
      error: null,
      retryCount: 0,
      maxRetries: 1,
      startedAtMs: null,
      completedAtMs: null,
    },
  ],
  ...overrides,
});

describe("D4 Frontend Thin-Client Integration", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    listeners.clear();
    localStorage.clear();
  });

  afterEach(() => {
    cleanup();
  });

  it("forwards chat, cancel, and goal lifecycle commands to Rust AgentRuntime & GoalRunner", async () => {
    (globalThis as unknown as { window: Record<string, unknown> }).window.__TAURI_INTERNALS__ = {};
    invokeMock.mockResolvedValue({
      runId: "run_1",
      intent: { kind: "conversation_fallback", prompt: "Hi" },
      reply: "Hello!",
      status: "completed",
      modeLabel: "Connected AI",
    });

    const out = await sendAgentMessage({
      runId: "run_1",
      prompt: "Hi",
      settings: { ...DEFAULT_SETTINGS, aiProvider: "gemini" },
    });
    expect(out.reply).toBe("Hello!");
    expect(invokeMock).toHaveBeenCalledWith("agent_send_message", {
      payload: expect.objectContaining({
        runId: "run_1",
        prompt: "Hi",
        provider: "gemini",
      }),
    });

    await cancelAgentRun("run_1");
    expect(invokeMock).toHaveBeenCalledWith("agent_cancel_run", { runId: "run_1" });

    await createAndPlanGoal({ objective: "Organize notes", settings: DEFAULT_SETTINGS });
    expect(invokeMock).toHaveBeenCalledWith("goal_create_and_plan", {
      payload: expect.objectContaining({ objective: "Organize notes" }),
    });

    await startGoal("goal_1");
    expect(invokeMock).toHaveBeenCalledWith("goal_start", { goalId: "goal_1" });

    await approveGoalStep("goal_1", "step_2");
    expect(invokeMock).toHaveBeenCalledWith("goal_approve_step", {
      goalId: "goal_1",
      stepId: "step_2",
      approvalId: null,
    });

    await pauseGoal("goal_1");
    expect(invokeMock).toHaveBeenCalledWith("goal_pause", { goalId: "goal_1" });

    await resumeGoal("goal_1");
    expect(invokeMock).toHaveBeenCalledWith("goal_resume", { goalId: "goal_1" });

    await listGoals();
    expect(invokeMock).toHaveBeenCalledWith("goal_list", { status: null });
  });

  it("streams deltas for active run only, ignores stale runs, cancels active request, and hides provider identity", async () => {
    (globalThis as unknown as { window: Record<string, unknown> }).window.__TAURI_INTERNALS__ = {};
    let resolveChat!: (val: unknown) => void;
    invokeMock.mockImplementation((cmd: string) => {
      if (cmd === "agent_send_message") {
        return new Promise((resolve) => {
          resolveChat = resolve;
        });
      }
      if (cmd === "agent_cancel_run") return Promise.resolve({ runId: "run_x", status: "cancelled" });
      return Promise.resolve(null);
    });

    render(
      <MiniChatPopover
        settings={{ ...DEFAULT_SETTINGS, aiProvider: "gemini" }}
        onClose={vi.fn()}
        onExpand={vi.fn()}
        onPetMood={vi.fn()}
        focusSignal={1}
      />,
    );

    // Header must show generic mode label, never "Gemini Free".
    expect(screen.getByText("Connected AI")).toBeTruthy();
    expect(screen.queryByText(/gemini/i)).toBeNull();

    const input = screen.getByLabelText("Message your companion");
    fireEvent.change(input, { target: { value: "Explain Rust" } });
    fireEvent.click(screen.getByLabelText("Send message"));

    const sentCall = invokeMock.mock.calls.find((c) => c[0] === "agent_send_message");
    const activeRunId = (sentCall?.[1] as { payload: { runId: string } }).payload.runId;

    await waitFor(() => {
      expect(listeners.has("agent://stream")).toBe(true);
    });

    // Stale run delta must be ignored; active run delta must appear.
    act(() => {
      const cb = listeners.get("agent://stream")!;
      cb({ payload: { runId: "stale_run_99", kind: "delta", content: "STALE_TEXT" } });
      cb({ payload: { runId: activeRunId, kind: "delta", content: "Rust is " } });
      cb({ payload: { runId: activeRunId, kind: "delta", content: "safe." } });
    });

    expect(screen.queryByText(/STALE_TEXT/)).toBeNull();
    expect(screen.getByText("Rust is safe.")).toBeTruthy();

    // Cancel button triggers agent_cancel_run with activeRunId.
    fireEvent.click(screen.getByLabelText("Cancel request"));
    expect(invokeMock).toHaveBeenCalledWith("agent_cancel_run", { runId: activeRunId });

    resolveChat({
      runId: activeRunId,
      intent: { kind: "conversation_fallback", prompt: "Explain Rust" },
      reply: "Rust is safe.",
      status: "completed",
      modeLabel: "Connected AI",
    });
    await waitFor(() => {
      expect(screen.getByLabelText("Send message")).toBeTruthy();
    });
  });

  it("disables Approve button while in-flight and supports Pause, Resume, Cancel, and Retry in MuseGoalsView", async () => {
    let resolveApprove!: () => void;
    const onApproveStep = vi.fn(
      () =>
        new Promise<void>((resolve) => {
          resolveApprove = resolve;
        }),
    );
    const onPauseGoal = vi.fn(async () => {});
    const onResumeGoal = vi.fn(async () => {});
    const onCancelGoal = vi.fn(async () => {});
    const onRetryStep = vi.fn(async () => {});

    const { rerender } = render(
      <MuseGoalsView
        goals={[sampleGoal()]}
        reminders={[]}
        busy={false}
        onStartGoal={vi.fn(async () => {})}
        onApproveStep={onApproveStep}
        onRejectStep={vi.fn(async () => {})}
        onPauseGoal={onPauseGoal}
        onResumeGoal={onResumeGoal}
        onCancelGoal={onCancelGoal}
        onRetryStep={onRetryStep}
        onDeleteGoal={vi.fn(async () => {})}
        onToggleReminder={vi.fn()}
        onDeleteReminder={vi.fn()}
      />,
    );

    const approveBtn = screen.getByRole("button", { name: "Approve" }) as HTMLButtonElement;
    fireEvent.click(approveBtn);
    fireEvent.click(approveBtn);
    expect(onApproveStep).toHaveBeenCalledTimes(1);
    expect(onApproveStep).toHaveBeenCalledWith("goal_1", "step_2");
    expect(approveBtn.disabled).toBe(true);

    resolveApprove();
    await waitFor(() => {
      expect(approveBtn.disabled).toBe(false);
    });

    fireEvent.click(screen.getByRole("button", { name: "Cancel" }));
    await waitFor(() => {
      expect(onCancelGoal).toHaveBeenCalledWith("goal_1");
      expect((screen.getByRole("button", { name: "Cancel" }) as HTMLButtonElement).disabled).toBe(false);
    });

    rerender(
      <MuseGoalsView
        goals={[
          sampleGoal({
            status: "paused",
            steps: [
              { ...sampleGoal().steps[0], status: "completed" },
              { ...sampleGoal().steps[1], status: "failed", error: "Failed once", retryCount: 0, maxRetries: 1 },
            ],
          }),
        ]}
        reminders={[]}
        busy={false}
        onStartGoal={vi.fn(async () => {})}
        onApproveStep={onApproveStep}
        onRejectStep={vi.fn(async () => {})}
        onPauseGoal={onPauseGoal}
        onResumeGoal={onResumeGoal}
        onCancelGoal={onCancelGoal}
        onRetryStep={onRetryStep}
        onDeleteGoal={vi.fn(async () => {})}
        onToggleReminder={vi.fn()}
        onDeleteReminder={vi.fn()}
      />,
    );

    fireEvent.click(screen.getByRole("button", { name: "Resume" }));
    expect(onResumeGoal).toHaveBeenCalledWith("goal_1");

    fireEvent.click(screen.getByRole("button", { name: "Retry" }));
    expect(onRetryStep).toHaveBeenCalledWith("goal_1", "step_2");
  });

  it("handles incomplete goal prompts with clarification and creates & displays steps for natural-language goals in MiniChatPopover", async () => {
    (globalThis as unknown as { window: Record<string, unknown> }).window.__TAURI_INTERNALS__ = {};
    invokeMock.mockImplementation((cmd: string, args?: Record<string, unknown>) => {
      if (cmd === "agent_send_message") {
        const prompt = (args?.payload as { prompt: string }).prompt;
        if (prompt === "goal:") {
          return Promise.resolve({
            runId: "run_incomplete",
            intent: { kind: "goal", goal: "" },
            reply: "What goal would you like me to plan? Try “goal: review my notes and save a sprint plan”.",
            status: "completed",
            modeLabel: "Connected AI",
          });
        }
        return Promise.resolve({
          runId: "run_goal_nl",
          intent: { kind: "goal", goal: "teating" },
          reply: "Planning goal: “teating”.",
          status: "completed",
          modeLabel: "Connected AI",
        });
      }
      if (cmd === "goal_create_and_plan") {
        return Promise.resolve(sampleGoal({ id: "goal_nl", objective: "teating", status: "ready" }));
      }
      if (cmd === "goal_start") {
        return Promise.resolve(sampleGoal({ id: "goal_nl", objective: "teating", status: "waiting_for_approval" }));
      }
      return Promise.resolve(null);
    });

    render(
      <MiniChatPopover
        settings={{ ...DEFAULT_SETTINGS, aiProvider: "gemini" }}
        onClose={vi.fn()}
        onExpand={vi.fn()}
        onPetMood={vi.fn()}
        focusSignal={1}
      />,
    );

    await screen.findByText(/floating desktop buddy/);
    const input = screen.getByLabelText("Message your companion");

    // 1. Incomplete "goal:" asks for clarification and does NOT call goal_create_and_plan.
    fireEvent.change(input, { target: { value: "goal:" } });
    fireEvent.click(screen.getByLabelText("Send message"));
    await screen.findByText(/What goal would you like me to plan/);
    expect(invokeMock).not.toHaveBeenCalledWith("goal_create_and_plan", expect.anything());

    // 2. Natural-language goal routes to goal_create_and_plan + goal_start and displays steps.
    fireEvent.change(input, { target: { value: "i set goal for teating" } });
    fireEvent.click(screen.getByLabelText("Send message"));

    await waitFor(() => {
      expect(invokeMock).toHaveBeenCalledWith("goal_create_and_plan", {
        payload: expect.objectContaining({ objective: "teating" }),
      });
      expect(invokeMock).toHaveBeenCalledWith("goal_start", { goalId: "goal_nl" });
    });
    expect(await screen.findByText(/Goal created: “teating”/)).toBeTruthy();
    expect(screen.getByText(/1\. Retrieve relevant memory records/)).toBeTruthy();
    expect(screen.getByText(/2\. Close Notepad/)).toBeTruthy();
  });
});
