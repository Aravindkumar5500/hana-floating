// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import AssistantWorkspace from "./AssistantWorkspace";
import MiniChatPopover from "./MiniChatPopover";
import PetsGallery from "./PetsGallery";
import TodayAlertsView from "./TodayAlertsView";
import { DEFAULT_SETTINGS } from "./settings";
import type { McpServerView } from "./mcpClient";

const mcpMocks = vi.hoisted(() => ({
  listMcpServers: vi.fn<() => Promise<McpServerView[]>>(async () => []),
  addMcpServer: vi.fn(async (config: { id: string; name: string; command: string; args: string[] }) => ({
    ...config,
    state: "disconnected" as const,
    error: null,
    tools: [],
  })),
  connectMcpServer: vi.fn(async (serverId: string) => ({
    id: serverId,
    name: "Blender MCP",
    command: "uvx",
    args: ["mcp-for-blender", "--host", "127.0.0.1"],
    state: "connected" as const,
    error: null,
    tools: [
      {
        name: "get_scene_info",
        description: "Inspect Blender scene",
        inputSchema: {},
        enabled: true,
        risk: "medium" as const,
      },
    ],
  })),
}));

vi.mock("./mcpClient", async (importOriginal) => {
  const actual = await importOriginal<typeof import("./mcpClient")>();
  return {
    ...actual,
    listMcpServers: (...args: Parameters<typeof actual.listMcpServers>) => mcpMocks.listMcpServers(...args),
    addMcpServer: (...args: Parameters<typeof actual.addMcpServer>) => mcpMocks.addMcpServer(...args),
    connectMcpServer: (...args: Parameters<typeof actual.connectMcpServer>) => mcpMocks.connectMcpServer(...args),
  };
});

const agentMocks = vi.hoisted(() => ({
  sendAgentMessage: vi.fn(),
}));

vi.mock("./agentClient", async (importOriginal) => {
  const actual = await importOriginal<typeof import("./agentClient")>();
  return {
    ...actual,
    sendAgentMessage: (...args: Parameters<typeof actual.sendAgentMessage>) => agentMocks.sendAgentMessage(...args),
  };
});

describe("quinci overhaul & Blender MCP acceptance suite", () => {
  beforeEach(() => {
    localStorage.clear();
    delete (window as { __TAURI_INTERNALS__?: unknown }).__TAURI_INTERNALS__;
    mcpMocks.listMcpServers.mockReset().mockResolvedValue([]);
    mcpMocks.addMcpServer.mockClear();
    mcpMocks.connectMcpServer.mockClear();
    agentMocks.sendAgentMessage.mockReset();
  });

  afterEach(() => {
    cleanup();
    vi.restoreAllMocks();
  });

  it("sanitizes bare ':' and whitespace notes in AssistantWorkspace Notes tab and renders created notes cleanly", async () => {
    localStorage.setItem(
      "terminal-buddy.notes.v1",
      JSON.stringify([
        { id: "n-colon", title: ":", body: " : ", updatedAt: 1_700_000_000_000 },
        { id: "n-space", title: "   ", body: "\n\t ", updatedAt: 1_700_000_000_100 },
      ]),
    );

    render(<AssistantWorkspace />);
    fireEvent.click(screen.getByRole("button", { name: "Notes" }));

    const untitledTitles = await screen.findAllByText("Untitled note");
    expect(untitledTitles.length).toBeGreaterThanOrEqual(2);
    const emptySnippets = screen.getAllByText("Empty note — click to start writing");
    expect(emptySnippets.length).toBeGreaterThanOrEqual(2);
    expect(screen.queryByText(":")).toBeNull();

    // Creating a new note and saving bare ':' sanitizes instead of persisting ':'
    fireEvent.click(screen.getByRole("button", { name: /New note/ }));
    fireEvent.change(screen.getByLabelText("Title"), { target: { value: ":" } });
    fireEvent.change(screen.getByLabelText("Note"), { target: { value: " : " } });
    fireEvent.click(screen.getByRole("button", { name: "Save note" }));

    await waitFor(() => {
      const saved = JSON.parse(localStorage.getItem("terminal-buddy.notes.v1") ?? "[]") as Array<{
        title: string;
        body: string;
      }>;
      expect(saved[0]?.title).toBe("Untitled note");
      expect(saved[0]?.body).toBe("");
    });

    // Creating a real titled note renders cleanly
    fireEvent.click(screen.getByRole("button", { name: /New note/ }));
    fireEvent.change(screen.getByLabelText("Title"), { target: { value: "Quinci Design Review" } });
    fireEvent.change(screen.getByLabelText("Note"), { target: { value: "Verify clean typography and spacing" } });
    fireEvent.click(screen.getByRole("button", { name: "Save note" }));

    expect(await screen.findByText("Quinci Design Review")).toBeTruthy();
    expect(screen.getAllByText("Verify clean typography and spacing").length).toBeGreaterThanOrEqual(1);
  });

  it("TodayAlertsView applies line-through only on completed reminder title and does not clip list at 220px", () => {
    const now = Date.now();
    render(
      <TodayAlertsView
        notifications={[]}
        meetings={[]}
        tasks={[]}
        proactiveReminders={[
          {
            id: "rem-done",
            title: "Take a stretch break",
            description: "Scheduled from goal goal_d8bb4174ed6bfd2e",
            scheduledAtMs: now - 60_000,
            timezone: "UTC",
            status: "completed",
            notifiedAtMs: now - 60_000,
            snoozedUntilMs: null,
            createdAtMs: now - 120_000,
            updatedAtMs: now - 30_000,
            completedAtMs: now - 30_000,
          },
        ]}
        onCreateReminder={async () => {}}
        onCompleteReminder={async () => {}}
        onSnoozeReminder={async () => {}}
        onDeleteReminder={async () => {}}
        onAddMeeting={() => {}}
        onToggleMeeting={() => {}}
        onDeleteMeeting={() => {}}
        onAddTask={() => {}}
        onToggleTask={() => {}}
        onDeleteTask={() => {}}
        onDismissNotification={() => {}}
        onClearNotifications={() => {}}
        onSendTestAlert={() => {}}
      />,
    );

    const titleEl = screen.getByText("Take a stretch break");
    expect(titleEl.tagName).toBe("STRONG");
    expect(titleEl.className).toContain("line-through");

    const badgeEl = screen.getByText("COMPLETED");
    expect(badgeEl.className).not.toContain("line-through");
    expect(badgeEl.closest(".MuiChip-root")?.className ?? "").not.toContain("line-through");

    const deleteBtn = screen.getByRole("button", { name: "Delete proactive reminder" });
    expect(deleteBtn.className).not.toContain("line-through");

    const reminderRow = titleEl.closest(".inbox-item") as HTMLElement;
    expect(reminderRow).toBeTruthy();
    expect(reminderRow.style.textDecoration).toBe("none");

    const listContainer = reminderRow.closest(".inbox-list") as HTMLElement;
    expect(listContainer).toBeTruthy();
    expect(listContainer.style.maxHeight).not.toBe("220px");
    expect(listContainer.style.maxHeight).toBe("none");
    expect(listContainer.style.overflow).toBe("visible");
  });

  it("Connections & AI tab renders Blender MCP preset, calls addMcpServer, and preserves native risk select and checkboxes", async () => {
    mcpMocks.listMcpServers
      .mockResolvedValueOnce([])
      .mockResolvedValue([
        {
          id: "blender",
          name: "Blender MCP",
          command: "uvx",
          args: ["mcp-for-blender", "--host", "127.0.0.1"],
          state: "connected",
          error: null,
          tools: [
            {
              name: "get_scene_info",
              description: "Inspect Blender scene",
              inputSchema: {},
              enabled: true,
              risk: "medium",
            },
          ],
        },
      ]);

    render(<AssistantWorkspace />);
    fireEvent.click(screen.getByRole("button", { name: "Connections & AI" }));

    expect(await screen.findByText(/Blender MCP \(3D Studio\)/i)).toBeTruthy();
    const addBlenderBtn = screen.getByRole("button", { name: /Add Blender MCP/i });
    fireEvent.click(addBlenderBtn);

    await waitFor(() => {
      expect(mcpMocks.addMcpServer).toHaveBeenCalledWith(
        expect.objectContaining({
          id: "blender",
          name: "Blender MCP",
          command: expect.any(String),
          args: expect.any(Array),
        }),
      );
    });

    const riskSelect = (await screen.findByLabelText("Risk level for get_scene_info")) as HTMLSelectElement;
    expect(riskSelect.tagName).toBe("SELECT");
    expect(riskSelect.value).toBe("medium");

    const checkboxes = screen.getAllByRole("checkbox") as HTMLInputElement[];
    expect(checkboxes.length).toBeGreaterThanOrEqual(4);
    for (const cb of checkboxes) {
      expect(cb.tagName).toBe("INPUT");
      expect(cb.type).toBe("checkbox");
    }
  });

  it("PetsGallery supports 5-prop callers, uses #4F46E5 default accent, and renders Blender 3D Pipeline + optional onOpenConnections", () => {
    const { unmount } = render(
      <PetsGallery
        settings={DEFAULT_SETTINGS}
        shortcutLabel="Alt+Win+P"
        onSelectPet={() => {}}
        onAddCustomPet={() => {}}
        onHideMini={() => {}}
      />,
    );

    expect(screen.getByText("Blender 3D Pipeline")).toBeTruthy();
    expect(screen.queryByRole("button", { name: /Configure Blender MCP/i })).toBeNull();

    fireEvent.click(screen.getByRole("button", { name: /Create pet/i }));
    const colorInput = document.querySelector('input[type="color"]') as HTMLInputElement;
    expect(colorInput).toBeTruthy();
    expect(colorInput.value.toLowerCase()).toBe("#4f46e5");
    unmount();

    const onOpenConnections = vi.fn();
    render(
      <PetsGallery
        settings={DEFAULT_SETTINGS}
        shortcutLabel="Alt+Win+P"
        onSelectPet={() => {}}
        onAddCustomPet={() => {}}
        onHideMini={() => {}}
        blenderInstalled={true}
        blenderMcpState="connected"
        onOpenConnections={onOpenConnections}
      />,
    );

    expect(screen.getByText("Blender Detected")).toBeTruthy();
    expect(screen.getByText("MCP Connected")).toBeTruthy();
    const configBtn = screen.getByRole("button", { name: /Configure Blender MCP/i });
    fireEvent.click(configBtn);
    expect(onOpenConnections).toHaveBeenCalledTimes(1);
  });

  it("MiniChatPopover sanitizes bare ':' quick-note turns cleanly", async () => {
    agentMocks.sendAgentMessage.mockResolvedValueOnce({
      runId: "run-note-1",
      intent: { kind: "note", title: ":", body: " : " },
      reply: "Saved.",
      status: "completed",
      modeLabel: "Local Tools",
    });

    render(
      <MiniChatPopover
        settings={DEFAULT_SETTINGS}
        onClose={() => {}}
        onExpand={() => {}}
        onPetMood={() => {}}
        focusSignal={1}
      />,
    );

    const input = screen.getByLabelText("Message your companion");
    fireEvent.change(input, { target: { value: "note: :" } });
    fireEvent.click(screen.getByRole("button", { name: "Send message" }));

    expect(await screen.findByText("Saved note “Untitled note”.")).toBeTruthy();

    const savedNotes = JSON.parse(localStorage.getItem("terminal-buddy.notes.v1") ?? "[]") as Array<{
      title: string;
      body: string;
    }>;
    expect(savedNotes).toHaveLength(1);
    expect(savedNotes[0].title).toBe("Untitled note");
    expect(savedNotes[0].body).toBe("");
  });

  it("checkBlenderEnv() returns valid BlenderEnvInfo fallback outside Tauri", async () => {
    const { checkBlenderEnv } = await import("./mcpClient");
    const env = await checkBlenderEnv();

    expect(typeof env.blenderInstalled).toBe("boolean");
    expect(env.blenderInstalled).toBe(false);
    expect(env.blenderPath).toBeNull();
    expect(env.blenderVersion).toBeNull();
    expect(typeof env.mcpCommand).toBe("string");
    expect(env.mcpCommand.length).toBeGreaterThan(0);
    expect(Array.isArray(env.mcpArgs)).toBe(true);
    expect(typeof env.addonInstalled).toBe("boolean");
  });
});
