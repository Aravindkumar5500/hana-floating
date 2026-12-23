// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import ApprovalCard from "./components/ApprovalCard";
import { isApprovalExpired, type ApprovalRequestEvent } from "./executionSafety";

const sampleApproval: ApprovalRequestEvent = {
  approvalId: "apr_123",
  executionId: "exec_123",
  toolName: "close_windows_app",
  target: "Notepad",
  safeArgs: { appKey: "Notepad" },
  risk: "critical",
  reason: "Tool 'close_windows_app' requires explicit user approval.",
  expiresAtMs: Date.now() + 60_000,
};

describe("ApprovalCard & executionSafety", () => {
  afterEach(() => {
    cleanup();
  });
  it("renders approval details and triggers approve, deny, and cancel", () => {
    const onApprove = vi.fn();
    const onDeny = vi.fn();
    const onCancel = vi.fn();

    render(
      <ApprovalCard
        approval={sampleApproval}
        status={{ executionId: "exec_123", toolName: "close_windows_app", state: "awaiting_approval" }}
        resolving={false}
        onApprove={onApprove}
        onDeny={onDeny}
        onCancel={onCancel}
      />,
    );

    expect(screen.getByText("close_windows_app")).toBeTruthy();
    expect(screen.getByText("critical")).toBeTruthy();
    expect(screen.getByText("Notepad")).toBeTruthy();
    expect(screen.getByText(/appKey: Notepad/)).toBeTruthy();

    fireEvent.click(screen.getByRole("button", { name: "Approve" }));
    expect(onApprove).toHaveBeenCalledWith("apr_123");

    fireEvent.click(screen.getByRole("button", { name: "Deny" }));
    expect(onDeny).toHaveBeenCalledWith("apr_123");

    fireEvent.click(screen.getByRole("button", { name: "Cancel" }));
    expect(onCancel).toHaveBeenCalledWith("exec_123");
  });

  it("disables Approve and shows expired notice when approval expires", () => {
    const expired: ApprovalRequestEvent = { ...sampleApproval, expiresAtMs: Date.now() - 1000 };
    expect(isApprovalExpired(expired)).toBe(true);

    render(
      <ApprovalCard
        approval={expired}
        status={null}
        resolving={false}
        onApprove={vi.fn()}
        onDeny={vi.fn()}
        onCancel={vi.fn()}
      />,
    );

    const approveBtn = screen.getByRole("button", { name: "Approve" }) as HTMLButtonElement;
    expect(approveBtn.disabled).toBe(true);
    expect(screen.getByText("Approval request expired.")).toBeTruthy();
  });

  it("renders running status with Cancel control when no approval is pending", () => {
    const onCancel = vi.fn();
    render(
      <ApprovalCard
        approval={null}
        status={{ executionId: "exec_999", toolName: "ollama_tool_chat", state: "running" }}
        resolving={false}
        onApprove={vi.fn()}
        onDeny={vi.fn()}
        onCancel={onCancel}
      />,
    );

    expect(screen.getByText("ollama_tool_chat: running")).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "Cancel" }));
    expect(onCancel).toHaveBeenCalledWith("exec_999");
  });
});
