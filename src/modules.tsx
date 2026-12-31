import { useEffect, useState } from "react";
import { createRoot } from "react-dom/client";
import { RestorePage } from "./components/AutoBackupPanel";
import { EarlierAccountsPage } from "./components/EarlierAccounts";
import { ErrorBoundary } from "./components/ErrorBoundary";
import { Workspace } from "./Workspace";
import "../apps/web/access.js";
import "../apps/web/skin.js";
import { modulePages, pageFromHash, type ModulePageId, type Section } from "../apps/web/nav.js";
import "./styles.css";
import "./workspace.css";

function currentSection(): Section {
  const page = pageFromHash(location.hash);
  return page === "home" || modulePages.includes(page as ModulePageId) ? "details" : page as Section;
}

function Modules() {
  const [section, setSection] = useState(currentSection);
  const [revision, setRevision] = useState(0);
  const [showLog, setShowLog] = useState(false);
  useEffect(() => {
    const onHash = () => {
      if (currentSection() !== "sync") setShowLog(false);
      setSection(currentSection());
      window.scrollTo(0, 0);
    };
    const onUpdate = (event: MessageEvent) => {
      if (event.source === parent && event.origin === location.origin && event.data === "sample") setRevision(value => value + 1);
    };
    window.addEventListener("hashchange", onHash);
    window.addEventListener("message", onUpdate);
    return () => {
      window.removeEventListener("hashchange", onHash);
      window.removeEventListener("message", onUpdate);
    };
  }, []);
  return <ErrorBoundary key={section}><Workspace section={section} revision={revision}
    syncPanel={showLog ? "log" : null}
    navigate={(page, panel) => {
      setShowLog(panel === "log");
      if (page === "account") parent.postMessage("account", location.origin);
      else parent.location.hash = page;
    }} /></ErrorBoundary>;
}

document.documentElement.classList.add("embedded");
const asked = new URLSearchParams(location.search);
createRoot(document.getElementById("root")!).render(asked.has("restore") ? <ErrorBoundary><RestorePage /></ErrorBoundary>
  : asked.has("earlier") ? <ErrorBoundary><EarlierAccountsPage /></ErrorBoundary> : <Modules />);
