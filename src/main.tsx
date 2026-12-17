import "./styles/globals.css";
import "@/styles/desktop.css";

import { invoke } from "@tauri-apps/api/core";
import { getCurrentWindow } from "@tauri-apps/api/window";
import ReactDOM from "react-dom/client";
import App from "./app/App";
import { initLaunchDir } from "./lib/launchDir";
import { USE_CUSTOM_WINDOW_CONTROLS } from "./lib/platform";
import { suppressNativeContextMenu } from "./lib/nativeContextMenu";
import { terminalDiagnosticsEnabled } from "@/modules/terminal/lib/terminalDiagnosticsEnabled";

// Keep WebView's native context menu from appearing over terminal text or
// non-interactive chrome. Radix/application menus prevent the event first.
document.addEventListener("contextmenu", suppressNativeContextMenu);

if (USE_CUSTOM_WINDOW_CONTROLS) {
  document.documentElement.dataset.chrome = "borderless";
}

// Render-instrumentation overlay, opt-in: `VITE_REACT_SCAN=true pnpm dev`.
// Dev-only dynamic import so it never reaches the production bundle.
if (import.meta.env.DEV && import.meta.env.VITE_REACT_SCAN === "true") {
  const { scan } = await import("react-scan");
  scan({ enabled: true });
}

// Reap PTY sessions orphaned by a prior webview load before any tab spawns.
await invoke("pty_close_all").catch(() => {});

// Seed before first paint so default tab mounts at target cwd (no flicker).
await initLaunchDir();

const root = ReactDOM.createRoot(document.getElementById("root") as HTMLElement);
const devMode = new URLSearchParams(window.location.search).get("dev") === "1";
if (devMode) {
  // Lazy so the Developer workbench never reaches the stable eager bundle.
  const { DeveloperWorkbench } = await import(
    "./modules/developer/DeveloperWorkbench"
  );
  root.render(<DeveloperWorkbench />);
} else {
  root.render(<App />);
}

// Window starts hidden (per tauri.conf.json) so users never see a transparent
// shadow-only frame before React paints. Use setTimeout — rAF is throttled
// while the window is hidden and would never fire.
const showWindow = () => {
  getCurrentWindow()
    .show()
    .catch((e) => console.error("window.show failed:", e));
};
setTimeout(showWindow, 50);
// Safety net: if the first show somehow fails to take effect, force again.
setTimeout(showWindow, 500);

if (terminalDiagnosticsEnabled()) {
  void import("@/modules/terminal/lib/terminalDiagnostics").then(
    (diagnostics) => diagnostics.installTerminalDiagnostics(),
  );
}
