import React from "react";
import ReactDOM from "react-dom/client";
import App from "./App";
// fonts ship inside the app, our CSP said no to Google Fonts (valid)
import "@fontsource-variable/inter";
import "@fontsource/reddit-mono/400.css";
import "@fontsource/reddit-mono/500.css";
import "./styles.css";
import { restorePanels } from "./lib/panels";
import { enableResize } from "./lib/resize";

enableResize();
restorePanels();

ReactDOM.createRoot(document.getElementById("root") as HTMLElement).render(
  <React.StrictMode>
    <App />
  </React.StrictMode>,
);
