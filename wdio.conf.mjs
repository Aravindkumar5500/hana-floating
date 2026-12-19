export const config = {
  runner: "local",
  specs: ["./e2e/**/*.e2e.js"],
  maxInstances: 1,
  capabilities: [{ browserName: "tauri" }],
  services: [["@wdio/tauri-service", { appBinaryPath: "./src-tauri/target/debug/terminal-buddy.exe", driverProvider: "embedded" }]],
  framework: "mocha",
  reporters: ["spec"],
  mochaOpts: { timeout: 60000 },
  waitforTimeout: 10000,
  logLevel: "warn",
};
