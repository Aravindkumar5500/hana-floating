/** @vitest-environment jsdom */
import { afterEach, describe, expect, it } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import AssistantWorkspace from "./AssistantWorkspace";

afterEach(() => {
  cleanup();
  localStorage.clear();
});

describe("assistant workspace", () => {
  it("creates and persists a local note", async () => {
    render(<AssistantWorkspace />);
    fireEvent.click(screen.getByRole("button", { name: "Notes" }));
    fireEvent.click(screen.getByRole("button", { name: /New note/ }));
    fireEvent.change(screen.getByLabelText("Title"), { target: { value: "Project idea" } });
    fireEvent.change(screen.getByLabelText("Note"), { target: { value: "Keep the work local." } });
    fireEvent.click(screen.getByRole("button", { name: "Save note" }));

    await waitFor(() => {
      const saved = JSON.parse(localStorage.getItem("terminal-buddy.notes.v1") ?? "[]");
      expect(saved[0]).toMatchObject({ title: "Project idea", body: "Keep the work local." });
    });
  });

  it("switches active pet in Mini & Pets gallery and persists it", async () => {
    render(<AssistantWorkspace />);
    fireEvent.click(screen.getAllByRole("button", { name: /Floating Hana/ })[0]);
    const pipCard = screen.getByRole("button", { name: /Pip/i });
    fireEvent.click(pipCard);
    expect(pipCard.getAttribute("aria-pressed")).toBe("true");
    await waitFor(() => {
      const prefs = JSON.parse(localStorage.getItem("terminal-buddy.preferences.v1") ?? "{}");
      expect(prefs.activePet).toBe("pip");
    });
  });

  it("switches AI provider in AI & Cost tab", async () => {
    render(<AssistantWorkspace />);
    fireEvent.click(screen.getByRole("button", { name: /Connections & AI/ }));
    fireEvent.click(screen.getByRole("button", { name: /Ollama Local/i }));
    expect(screen.getByText("Local Ollama setup")).toBeTruthy();
    await waitFor(() => {
      const prefs = JSON.parse(localStorage.getItem("terminal-buddy.preferences.v1") ?? "{}");
      expect(prefs.aiProvider).toBe("ollama");
    });
  });
});
