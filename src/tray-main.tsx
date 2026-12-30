import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { ErrorBoundary } from "./components/ErrorBoundary";
import { DesktopWidget } from "./DesktopWidget";
import { RadioWidget } from "./RadioWidget";
import { TrayPanel } from "./TrayPanel";
import "../apps/web/skins.css";
import "./tray.css";

document.documentElement.classList.add("tray-page");

createRoot(document.getElementById("root")!).render(
  <StrictMode>
    <ErrorBoundary>
      {location.search === "?widget" ? <DesktopWidget /> : location.search === "?radio-widget" ? <RadioWidget /> : <TrayPanel />}
    </ErrorBoundary>
  </StrictMode>,
);
