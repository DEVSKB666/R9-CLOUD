import React from "react";
import { isTauri } from "@tauri-apps/api/core";
import { installNativeFeel } from "./app/shell/nativeFeel";
document.documentElement.dataset.native = String(isTauri());
installNativeFeel();
import ReactDOM from "react-dom/client";
import App from "./app/App";
import { GlassProvider } from "./components/glassyui/glass-provider";
import { GlassPreferences } from "./app/GlassPreferences";
import "@fontsource-variable/bricolage-grotesque/wdth.css";
import "./styles/app.css";
import "./styles/night.css";
import { EffectsProvider } from "./motion/EffectsProvider";
import { Boot } from "./launch/Boot";
import { ErrorBoundary, installErrorLogging } from "./app/ErrorBoundary";

installErrorLogging();

ReactDOM.createRoot(document.getElementById("root")!).render(
  <React.StrictMode>
    <GlassProvider defaultTheme="dark">
      <EffectsProvider>
        <GlassPreferences />
        <ErrorBoundary>
          <Boot>
            <App />
          </Boot>
        </ErrorBoundary>
      </EffectsProvider>
    </GlassProvider>
  </React.StrictMode>,
);



