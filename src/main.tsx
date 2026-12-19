import { createRoot } from "react-dom/client";
import App from "./App";
import "./styles.css";
import { invoke } from "@tauri-apps/api/core";

if ((import.meta.env.DEV || import.meta.env.VITE_E2E === "1") && "__TAURI_INTERNALS__" in window) {
  const bridge = window as Window & { __TAURI__?: { core?: { invoke: typeof invoke } } };
  bridge.__TAURI__ ??= {};
  bridge.__TAURI__.core ??= { invoke };
  void import("@wdio/tauri-plugin");
}

createRoot(document.getElementById("root")!).render(<App />);
