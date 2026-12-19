describe("Terminal Buddy on Windows", () => {
  before(async () => {
    await browser.waitUntil(async () => {
      for (const handle of await browser.getWindowHandles()) {
        await browser.switchToWindow(handle);
        if ((await browser.getTitle()) === "Terminal Buddy" && await $("button[aria-label='Open pet menu']").isExisting()) return true;
      }
      return false;
    }, { timeout: 30000, interval: 500, timeoutMsg: "The companion window did not finish loading" });
  });

  it("shows the 3D pet, capsule dock, and greets on click", async () => {
    await expect($("canvas")).toBeExisting();
    await expect($("img.pet-fallback")).toBeExisting();
    await expect($("button[aria-label='Open quick chat']")).toBeExisting();
    await expect($("button[aria-label='Quick voice command']")).toBeExisting();
    await $("button[aria-label^='Say hello']").click();
    await expect($("[role='status']")).toBeDisplayed();
  });

  it("opens inline quick chat popover and responds offline", async () => {
    await $("button[aria-label='Open quick chat']").click();
    await expect($("section[aria-label='Quick chat popover']")).toBeDisplayed();
    const input = $("textarea[aria-label='Message your companion']");
    await input.setValue("make a checklist: design, build");
    await $("button[aria-label='Send message']").click();
    await expect($(".mini-chat-log")).toHaveText(expect.stringContaining("□ design"));
    await $("button[aria-label='Close quick chat']").click();
  });

  it("opens accessible preferences and saves size and motion", async () => {
    const menuButton = $("button[aria-label='Open pet menu']");
    await menuButton.click();
    await expect($("section[aria-label='Pet preferences']")).toBeDisplayed();
    const size = $("input[aria-label='Pet size']");
    await size.setValue("120");
    await expect(size).toHaveValue("120");
    const motion = $("select[aria-label='Motion preference']");
    await browser.execute(() => {
      const control = document.querySelector("select[aria-label='Motion preference']");
      const setter = Object.getOwnPropertyDescriptor(HTMLSelectElement.prototype, "value").set;
      setter.call(control, "reduced");
      control.dispatchEvent(new Event("change", { bubbles: true }));
    });
    await expect(motion).toHaveValue("reduced");
    await browser.refresh();
    await $("button[aria-label='Open pet menu']").click();
    await expect($("input[aria-label='Pet size']")).toHaveValue("120");
    await expect($("select[aria-label='Motion preference']")).toHaveValue("reduced");
    await $("button[aria-label='Open pet menu']").click();
  });

  it("supports keyboard menu controls and opens Mini & Pets workspace", async () => {
    await browser.keys(["m"]);
    await expect($("section[aria-label='Pet preferences']")).toBeDisplayed();
    await browser.keys(["Escape"]);
    await expect($("section[aria-label='Pet preferences']")).not.toBeDisplayed();

    const opened = await browser.executeAsync((done) => {
      window.__TAURI__.core.invoke("open_mini_and_pets")
        .then(() => window.__TAURI__.core.invoke("assistant_is_visible"))
        .then((visible) => done(visible))
        .catch((error) => done({ error: String(error) }));
    });
    await expect(opened).toBe(true);
  });
});
