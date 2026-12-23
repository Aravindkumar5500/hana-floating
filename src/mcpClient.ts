import { invoke } from "@tauri-apps/api/core";

export type McpRiskLevel = "medium" | "high" | "critical";

export type McpServerConfig = {
  id: string;
  name: string;
  command: string;
  args: string[];
};

export type McpToolInfo = {
  name: string;
  description: string;
  inputSchema: Record<string, unknown>;
  enabled: boolean;
  risk: McpRiskLevel;
};

export type McpServerView = {
  id: string;
  name: string;
  command: string;
  args: string[];
  state: "connected" | "disconnected" | "error";
  error: string | null;
  tools: McpToolInfo[];
};

export type BlenderEnvInfo = {
  blenderInstalled: boolean;
  blenderPath: string | null;
  blenderVersion: string | null;
  mcpCommand: string;
  mcpArgs: string[];
  addonInstalled: boolean;
};

export const DEFAULT_BLENDER_ENV: BlenderEnvInfo = {
  blenderInstalled: false,
  blenderPath: null,
  blenderVersion: null,
  mcpCommand: "uvx",
  mcpArgs: ["mcp-for-blender", "--host", "127.0.0.1"],
  addonInstalled: false,
};

export type EnabledMcpToolRef = {
  serverId: string;
  serverName: string;
  toolName: string;
  description: string;
  risk: McpRiskLevel;
};

export function collectEnabledMcpTools(servers: McpServerView[]): EnabledMcpToolRef[] {
  const out: EnabledMcpToolRef[] = [];
  for (const srv of servers) {
    if (srv.state !== "connected") continue;
    for (const tool of srv.tools) {
      if (!tool.enabled) continue;
      out.push({
        serverId: srv.id,
        serverName: srv.name,
        toolName: tool.name,
        description: tool.description,
        risk: tool.risk,
      });
    }
  }
  return out;
}

export async function listMcpServers(): Promise<McpServerView[]> {
  if (!("__TAURI_INTERNALS__" in window)) return [];
  return invoke<McpServerView[]>("list_mcp_servers");
}

export async function addMcpServer(config: McpServerConfig): Promise<McpServerView> {
  return invoke<McpServerView>("add_mcp_server", { config });
}

export async function removeMcpServer(serverId: string): Promise<void> {
  await invoke("remove_mcp_server", { serverId });
}

export async function connectMcpServer(serverId: string): Promise<McpServerView> {
  return invoke<McpServerView>("connect_mcp_server", { serverId });
}

export async function disconnectMcpServer(serverId: string): Promise<McpServerView> {
  return invoke<McpServerView>("disconnect_mcp_server", { serverId });
}

export async function checkMcpServerHealth(serverId: string): Promise<McpServerView> {
  return invoke<McpServerView>("check_mcp_server_health", { serverId });
}

export async function toggleMcpTool(serverId: string, toolName: string, enabled: boolean): Promise<McpServerView> {
  return invoke<McpServerView>("toggle_mcp_tool", { serverId, toolName, enabled });
}

export async function setMcpToolRisk(serverId: string, toolName: string, risk: McpRiskLevel): Promise<McpServerView> {
  return invoke<McpServerView>("set_mcp_tool_risk", { serverId, toolName, risk });
}

export async function checkBlenderEnv(): Promise<BlenderEnvInfo> {
  if (!("__TAURI_INTERNALS__" in window)) return { ...DEFAULT_BLENDER_ENV };
  try {
    return await invoke<BlenderEnvInfo>("check_blender_env");
  } catch {
    return { ...DEFAULT_BLENDER_ENV };
  }
}
