import { useEffect, useState } from "react";
import { createRoot } from "react-dom/client";
import { ErrorBoundary } from "./components/ErrorBoundary";
import { sections, Workspace, type Section } from "./Workspace";
import "./styles.css";
import "./workspace.css";

function currentSection(): Section {
  const id = location.hash.slice(1);
  if (Object.hasOwn(sections, id) && id !== "account") return id as Section;
  return "details";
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
createRoot(document.getElementById("root")!).render(<Modules />);
