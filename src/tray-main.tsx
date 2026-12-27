import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { ErrorBoundary } from "./components/ErrorBoundary";
import { DesktopWidget } from "./DesktopWidget";
import { TrayPanel } from "./TrayPanel";
import "./tray.css";

document.documentElement.classList.add("tray-page");

createRoot(document.getElementById("root")!).render(
  <StrictMode>
    <ErrorBoundary>
      {location.search === "?widget" ? <DesktopWidget /> : <TrayPanel />}
    </ErrorBoundary>
  </StrictMode>,
);
