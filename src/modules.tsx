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
      parent.location.hash = page;
    }} /></ErrorBoundary>;
}

document.documentElement.classList.add("embedded");
const asked = new URLSearchParams(location.search);
// 放在首页「全部车况」里的一段：自己不滚动，外壳按它的高度撑开。弹出的框放在屏幕上看得见的那一截
if (asked.has("part")) {
  const page = document.documentElement, root = document.getElementById("root")!;
  page.classList.add("part");
  const place = () => {
    const top = window.frameElement?.getBoundingClientRect().top ?? 0, whole = page.clientHeight;
    const from = Math.max(0, -top), seen = Math.max(Math.min(whole, parent.innerHeight - top) - from, Math.min(360, whole));
    page.style.setProperty("--seen-top", `${Math.max(0, Math.min(from, whole - seen))}px`);
    page.style.setProperty("--seen-height", `${seen}px`);
  };
  new ResizeObserver(() => {
    // 还在读取时不报，外壳先留着一块空的
    if (root.querySelector(".workspace > :not([role=status])")) parent.postMessage({ height: Math.ceil(root.getBoundingClientRect().height) }, location.origin);
    place();
  }).observe(root);
  parent.addEventListener("scroll", place, { passive: true });
  window.addEventListener("resize", place);
  window.addEventListener("pagehide", () => parent.removeEventListener("scroll", place));
}
createRoot(document.getElementById("root")!).render(asked.has("restore") ? <ErrorBoundary><RestorePage /></ErrorBoundary>
  : asked.has("earlier") ? <ErrorBoundary><EarlierAccountsPage /></ErrorBoundary> : <Modules />);
