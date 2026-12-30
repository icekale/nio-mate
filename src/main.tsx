import { StrictMode } from "react";
import { createRoot } from "react-dom/client";

import { ErrorBoundary } from "./components/ErrorBoundary";
import { part } from "./lib/part";
import "../apps/web/access.js";
import "../apps/web/skin.js";
import "../apps/web/tokens.css";
import "./styles.css";
import "../apps/web/skins.css";

if (window.nioAccount) document.documentElement.classList.add("desktop");

const App = part(async () => (await (window.nioAccount ? import("./Desktop") : import("./App"))).default);
const root = createRoot(document.getElementById("root")!);
void App.ready().then(() => root.render(
  <StrictMode>
    <ErrorBoundary><App /></ErrorBoundary>
  </StrictMode>,
), (error: Error) => root.render(<p className="problem" role="alert">{error.message}</p>));
