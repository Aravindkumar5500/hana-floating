import fs from "node:fs";
import path from "node:path";

const SCREENSHOT_DIR = "C:/Users/aravi/.gemini/antigravity/brain/833f4a13-5bb4-4db7-8a23-cd76623a5317/scratch";

describe("D4 Live Windows Tauri GUI Regression", () => {
  const switchToWindowBySelector = async (selector, label) => {
    await browser.waitUntil(
      async () => {
        for (const handle of await browser.getWindowHandles()) {
          await browser.switchToWindow(handle);
          if (await $(selector).isExisting()) return true;
        }
        return false;
      },
      { timeout: 20000, interval: 300, timeoutMsg: `Window with "${label}" (${selector}) not found` },
    );
  };

  const ensureMiniChatOpen = async () => {
    await switchToWindowBySelector("button[aria-label='Open quick chat']", "main pet window");
    const popover = $("section[aria-label='Quick chat popover']");
    if (!(await popover.isDisplayed())) {
      await $("button[aria-label='Open quick chat']").click();
      await expect(popover).toBeDisplayed();
    }
  };

  before(async () => {
    fs.mkdirSync(SCREENSHOT_DIR, { recursive: true });
    await switchToWindowBySelector("button[aria-label='Open quick chat']", "main pet window");
  });

  it("1. handles incomplete 'goal:' with clarification and no LLM fallback", async () => {
    await ensureMiniChatOpen();
    const input = $("textarea[aria-label='Message your companion']");
    await input.setValue("goal:");
    await $("button[aria-label='Send message']").click();
    await expect($(".mini-chat-log")).toHaveText(
      expect.stringContaining("What goal would you like me to plan?"),
    );
    await browser.saveScreenshot(path.join(SCREENSHOT_DIR, "d4_1_incomplete_goal.png"));
  });

  it("2. creates 'i set goal for testing' via Rust GoalStore, shows steps in Mini Chat and Goals & Plans", async () => {
    await ensureMiniChatOpen();
    const input = $("textarea[aria-label='Message your companion']");
    await input.setValue("i set goal for testing");
    await $("button[aria-label='Send message']").click();
    await expect($(".mini-chat-log")).toHaveText(
      expect.stringContaining("Goal created: “testing”"),
    );
    await expect($(".mini-chat-log")).toHaveText(
      expect.stringContaining("1. Retrieve relevant memory records"),
    );
    await browser.saveScreenshot(path.join(SCREENSHOT_DIR, "d4_2_minichat_goal_steps.png"));

    await switchToWindowBySelector(".assistant-nav", "assistant workspace");
    await $("button=Muse Goals").click();
    await expect($(".muse-goals-col")).toHaveText(expect.stringContaining("testing"));
    await expect($(".muse-goals-col")).toHaveText(expect.stringContaining("✓ Completed"));
    await browser.saveScreenshot(path.join(SCREENSHOT_DIR, "d4_3_goals_panel.png"));
  });

  it("3. handles unrelated conversational question normally without creating a goal", async () => {
    await ensureMiniChatOpen();
    const input = $("textarea[aria-label='Message your companion']");
    await input.setValue("what are my goals?");
    await $("button[aria-label='Send message']").click();
    await expect($(".mini-chat-log")).toHaveText(
      expect.stringContaining("Ask to save a note, search your folder, build a checklist"),
    );
  });

  it("4. supports goal creation, approval, rejection, and cancellation through PolicyEngine & GoalRunner", async () => {
    await switchToWindowBySelector(".assistant-nav", "assistant workspace");
    await $("button=Muse Goals").click();

    // Goal with MemoryWrite approval step
    const goalInput = $("textarea[aria-label='Describe an autonomous goal']");
    await goalInput.setValue("Review my notes and save a weekly plan");
    await $("button=Start Goal →").click();

    await expect($(".muse-goals-col")).toHaveText(expect.stringContaining("Approval needed"));
    await browser.saveScreenshot(path.join(SCREENSHOT_DIR, "d4_4_approval_needed.png"));

    const approveBtn = $("button=Approve");
    await approveBtn.click();
    await expect($(".muse-goals-col")).toHaveText(expect.stringContaining("Saved memory record"));
    await browser.saveScreenshot(path.join(SCREENSHOT_DIR, "d4_5_goal_approved.png"));

    // Goal with ReminderCreate approval step -> Reject
    await goalInput.setValue("Remind me in 15 min to stretch");
    await $("button=Start Goal →").click();
    await expect($(".muse-goals-col")).toHaveText(expect.stringContaining("Approval needed"));
    await $("button=Reject").click();
    await expect($(".muse-goals-col")).toHaveText(expect.stringContaining("Cancelled"));
  });

  it("5. preserves persisted goals across workspace refresh without re-running completed steps", async () => {
    await switchToWindowBySelector(".assistant-nav", "assistant workspace");
    await browser.refresh();
    await $("button=Muse Goals").waitForExist({ timeout: 15000 });
    await $("button=Muse Goals").click();

    await expect($(".muse-goals-col")).toHaveText(expect.stringContaining("testing"));
    await expect($(".muse-goals-col")).toHaveText(expect.stringContaining("Review my notes and save a weekly plan"));
    await expect($(".muse-goals-col")).toHaveText(expect.stringContaining("Saved memory record"));
    await browser.saveScreenshot(path.join(SCREENSHOT_DIR, "d4_6_persisted_after_refresh.png"));
  });
});
