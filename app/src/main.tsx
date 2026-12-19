import React from "react";
import ReactDOM from "react-dom/client";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { Settings } from "./windows/Settings";
import { History } from "./windows/History";
import { Overlay } from "./windows/Overlay";
import "./styles.css";

// One bundle for every window; the window label picks what to show.
const label = getCurrentWindow().label;
document.body.dataset.window = label;
document.documentElement.dataset.window = label;

function Root() {
  switch (label) {
    case "settings":
      return <Settings />;
    case "history":
      return <History />;
    case "overlay":
      return <Overlay />;
    default:
      return <p>Unknown window: {label}</p>;
  }
}

ReactDOM.createRoot(document.getElementById("root") as HTMLElement).render(
  <React.StrictMode>
    <Root />
  </React.StrictMode>,
);
