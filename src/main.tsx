import { StrictMode } from "react";
import { createRoot } from "react-dom/client";

import App from "./App";
import "./index.css";

createRoot(document.getElementById("root")!).render(
  <StrictMode>
    <App />
  </StrictMode>,
);

// Dev-only handle for driving the UI from a CDP script (no drag and drop
// there). Stripped from production builds.
if (import.meta.env.DEV) {
  import("./store").then(({ useStore }) => Object.assign(window, { __recast: useStore }));
}
