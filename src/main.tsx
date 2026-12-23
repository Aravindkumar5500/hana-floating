import { createRoot } from "react-dom/client";
import { StyledEngineProvider, ThemeProvider } from "@mui/material/styles";
import GlobalStyles from "@mui/material/GlobalStyles";
import { invoke } from "@tauri-apps/api/core";
import App from "./App";
import { quinciMuiTheme } from "./theme/quinciTheme";
import "./styles.css";

if ((import.meta.env.DEV || import.meta.env.VITE_E2E === "1") && "__TAURI_INTERNALS__" in window) {
  const bridge = window as Window & { __TAURI__?: { core?: { invoke: typeof invoke } } };
  bridge.__TAURI__ ??= {};
  bridge.__TAURI__.core ??= { invoke };
  void import("@wdio/tauri-plugin");
}

createRoot(document.getElementById("root")!).render(
  <StyledEngineProvider enableCssLayer>
    <GlobalStyles styles="@layer theme, base, mui, components, utilities;" />
    <ThemeProvider theme={quinciMuiTheme}>
      <App />
    </ThemeProvider>
  </StyledEngineProvider>,
);
