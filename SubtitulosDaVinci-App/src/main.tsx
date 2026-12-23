import React from "react";
import ReactDOM from "react-dom/client";
import App from "./App";
import "@fontsource-variable/geist";
import "@fontsource-variable/geist-mono";
import "./App.css";
import { GlobalProvider } from "@/contexts/GlobalProvider";
import { Toaster } from "@/components/kit";
import { listenForClosing } from "@/lib/closing";

const root = ReactDOM.createRoot(document.getElementById("root") as HTMLElement);

function renderApp() {
  listenForClosing().catch((error) => console.error("Quitting will not wait for the last edits:", error));
  root.render(
    <React.StrictMode>
      <GlobalProvider>
        <App />
        <Toaster />
      </GlobalProvider>
    </React.StrictMode>
  );
}

if (import.meta.env.DEV) {
  import("./dev/region-overlay").then(({ installRegionOverlay }) => installRegionOverlay());
}

if (import.meta.env.DEV && window.location.hash === "#kit") {
  import("./dev/kit-preview").then(({ KitPreview }) => root.render(<KitPreview />));
} else if (import.meta.env.DEV && new URLSearchParams(window.location.search).has("mock")) {
  import("./dev/mock-backend").then(({ installMockBackend }) => {
    installMockBackend();
    renderApp();
  });
} else {
  renderApp();
}
