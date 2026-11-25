import React from "react";
import { isTauri } from "@tauri-apps/api/core";
document.documentElement.dataset.native = String(isTauri());
import ReactDOM from "react-dom/client";
import App from "./App";
import { GlassProvider } from "./components/glassyui/glass-provider";
import { GlassPreferences } from "./GlassPreferences";
import "@fontsource-variable/bricolage-grotesque/wdth.css";
import "./styles.css";
import "./styles/night.css";
import { EffectsProvider } from "./motion/EffectsProvider";
import { Boot } from "./components/launch/Boot";

ReactDOM.createRoot(document.getElementById("root")!).render(
  <React.StrictMode>
    <GlassProvider defaultTheme="dark">
      <EffectsProvider>
        <GlassPreferences />
        <Boot>
          <App />
        </Boot>
      </EffectsProvider>
    </GlassProvider>
  </React.StrictMode>,
);



