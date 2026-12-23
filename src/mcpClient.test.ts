import { beforeEach, describe, expect, it, vi } from "vitest";

const invokeMock = vi.fn();

vi.mock("@tauri-apps/api/core", () => ({
  invoke: (...args: unknown[]) => invokeMock(...args),
}));

import {
  addMcpServer,
  collectEnabledMcpTools,
  connectMcpServer,
  disconnectMcpServer,
  listMcpServers,
  setMcpToolRisk,
  toggleMcpTool,
  type McpServerView,
} from "./mcpClient";
import { DEFAULT_SETTINGS } from "./settings";

describe("mcpClient & Muse MCP integration", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    (globalThis as unknown as { window: Record<string, unknown> }).window = {
      __TAURI_INTERNALS__: {},
    };
  });

  it("collects only enabled tools from connected MCP servers", () => {
    const servers: McpServerView[] = [
      {
        id: "notes",
        name: "Notes",
        command: "node",
        args: ["notes.js"],
        state: "connected",
        error: null,
        tools: [
          { name: "search", description: "Search", inputSchema: {}, enabled: true, risk: "high" },
          { name: "delete", description: "Delete", inputSchema: {}, enabled: false, risk: "critical" },
        ],
      },
      {
        id: "offline",
        name: "Offline",
        command: "node",
        args: ["off.js"],
        state: "disconnected",
        error: null,
        tools: [
          { name: "ping", description: "Ping", inputSchema: {}, enabled: true, risk: "medium" },
        ],
      },
    ];

    const enabled = collectEnabledMcpTools(servers);
    expect(enabled).toHaveLength(1);
    expect(enabled[0]).toMatchObject({ serverId: "notes", toolName: "search", risk: "high" });
  });

  it("invokes MCP lifecycle commands with expected payloads", async () => {
    invokeMock.mockResolvedValue([]);
    await listMcpServers();
    expect(invokeMock).toHaveBeenCalledWith("list_mcp_servers");

    await addMcpServer({ id: "notes", name: "Notes", command: "node", args: ["a.js"] });
    expect(invokeMock).toHaveBeenCalledWith("add_mcp_server", {
      config: { id: "notes", name: "Notes", command: "node", args: ["a.js"] },
    });

    await connectMcpServer("notes");
    expect(invokeMock).toHaveBeenCalledWith("connect_mcp_server", { serverId: "notes" });

    await toggleMcpTool("notes", "search", false);
    expect(invokeMock).toHaveBeenCalledWith("toggle_mcp_tool", {
      serverId: "notes",
      toolName: "search",
      enabled: false,
    });

    await setMcpToolRisk("notes", "search", "critical");
    expect(invokeMock).toHaveBeenCalledWith("set_mcp_tool_risk", {
      serverId: "notes",
      toolName: "search",
      risk: "critical",
    });

    await disconnectMcpServer("notes");
    expect(invokeMock).toHaveBeenCalledWith("disconnect_mcp_server", { serverId: "notes" });
  });

  it("collects enabled MCP tools for connected servers only", () => {
    const enabled = collectEnabledMcpTools([
      {
        id: "notes",
        name: "Notes",
        command: "node",
        args: [],
        state: "connected",
        error: null,
        tools: [
          { name: "search", description: "Search", inputSchema: {}, enabled: true, risk: "high" },
          { name: "delete", description: "Delete", inputSchema: {}, enabled: false, risk: "critical" },
        ],
      },
    ]);
    expect(enabled).toHaveLength(1);
    expect(enabled[0].toolName).toBe("search");
  });
});
