import { useEffect, useState } from "react";
import { modulePages, navGroups, pageFromHash, pageLabels, partFromHash, type ModulePageId, type Section } from "../apps/web/nav.js";
import { isPart } from "./lib/settings-page";
import { refreshActions, refreshTarget, Workspace } from "./Workspace";
import "./workspace.css";

/** 这几页不是 React 写的，在 apps/web/modules 里 */
const elsewhere = (page: string) => page === "companion" || modulePages.includes(page as ModulePageId);

// 和网页版里的样子一样
document.documentElement.classList.add("embedded");

/** 只在开发时看得到（`npm run dev`，没有 Mac 外壳）：选一页，下面就是网页版和 Mac 应用里的同一页 */
export default function App() {
  const [hash, setHash] = useState(location.hash);
  const [revision, setRevision] = useState(0);
  useEffect(() => {
    const read = () => setHash(location.hash);
    window.addEventListener("hashchange", read);
    return () => window.removeEventListener("hashchange", read);
  }, []);
  const named = pageFromHash(hash), page = elsewhere(named) ? "home" : named, part = partFromHash(hash);
  const section = page === "home" ? "details" : page as Section, target = refreshTarget(section);
  const go = (next: string, inside?: string | null) => { location.hash = inside ? `${next}/${inside}` : next; };
  return <main className="app">
    <header className="section-actions">
      <h1>NIO Mate</h1>
      <select value={page} onChange={event => go(event.target.value)}>
        {navGroups.map(({ id, label, pages }) => <optgroup key={id} label={label}>
          {pages.filter(each => !elsewhere(each)).map(each => <option key={each} value={each}>{pageLabels[each]}</option>)}
        </optgroup>)}
      </select>
      {target && <button type="button" className="btn" onClick={() => void refreshActions[target].run().catch(console.error).then(() => setRevision(revision + 1))}>{refreshActions[target].label}</button>}
    </header>
    <Workspace key={section} section={section} revision={revision} navigate={go} settingsPart={isPart(part) ? part : null} onSettingsPart={next => go("sync", next)} />
  </main>;
}
