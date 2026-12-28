import { StrictMode, Suspense, lazy } from "react";
import { createRoot } from "react-dom/client";

import { ErrorBoundary } from "./components/ErrorBoundary";
import "../apps/web/tokens.css";
import "./styles.css";

const App = window.nioAccount ? lazy(() => import("./Desktop")) : lazy(() => import("./App"));
if (window.nioAccount) document.documentElement.classList.add("desktop");

createRoot(document.getElementById("root")!).render(
  <StrictMode>
    <ErrorBoundary>
      <Suspense fallback={null}><App /></Suspense>
    </ErrorBoundary>
  </StrictMode>,
);
