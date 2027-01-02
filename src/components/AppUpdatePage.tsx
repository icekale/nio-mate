import { t } from "../../apps/web/i18n.js";
import { newerApp } from "../../apps/web/modules/core.js";
import { say } from "../lib/say";
import { useCallback, useEffect, useState } from "react";
import { loadAppUpdate, releaseNotes, type AppUpdate } from "../lib/app-update";
import { fmtTime } from "../lib/vehicle";

const FRESH = 10 * 60_000;
const RELEASES = "https://github.com/icekale/nio-mate/releases/latest";
const README = t`https://github.com/icekale/nio-mate#更新到新版本`;
const KEEP_DATA = t`https://github.com/icekale/nio-mate#把记录存到容器外`;

function MacSteps({ download, page }: { download: string | null; page: string }) {
  return <ol>
    <li><a className="btn primary" href={download ?? page} target="_blank" rel="noreferrer">{t`下载安装包`}</a>{download && say` 下载不了时，到 ${<a href={page} target="_blank" rel="noreferrer">{t`GitHub 发布页`}</a>}下载。`}</li>
    <li>{t`下载完成后按 ⌘Q 退出 NIO Mate。只关闭窗口时，它还在菜单栏运行。`}</li>
    <li>{t`打开下载的 DMG，把 NIO Mate 拖到「应用程序」，选择「替换」，再从「应用程序」打开。`}</li>
    <li>{say`如果系统拦截，到「系统设置 → 隐私与安全性」点「仍要打开」。没有这个按钮时，在终端运行：${<code>xattr -dr com.apple.quarantine "/Applications/NIO Mate.app"</code>}`}</li>
  </ol>;
}

function DockerSteps() {
  return <ol>
    <li>{say`下载新镜像：${<code>docker pull ghcr.io/icekale/nio-mate:latest</code>}`}</li>
    <li>{say`用原来的参数重新创建容器：${<ul>
        <li>{t`Unraid 的 Docker 页面：点 nio-mate 图标，选「强制更新」。`}</li>
        <li>{say`${<code>docker run</code>}：先运行 ${<code>docker rm -f nio-mate</code>}，再运行当初的启动命令。`}</li>
        <li>{say`Compose 或自己构建的镜像：见 ${<a href={README} target="_blank" rel="noreferrer">{t`更新说明`}</a>}。`}</li>
      </ul>}`}</li>
  </ol>;
}

/** 安卓应用在外壳里提供的。旧版应用不会回答版本号，也不会自己更新 */
const phone = () => (parent as Window & { nioApp?: { version?: () => string; update?: () => void } }).nioApp;

function PhoneApp({ update }: { update: AppUpdate }) {
  const app = phone();
  if (!app) return null;
  const version = newerApp(update.current, update.latest?.version, app);
  const installed = app.version?.();
  return <section className="stat-chart app-version">
    <div>
      <h2>{version ? t`安卓应用有新版本 v${version}` : t`安卓应用已是最新版本`}</h2>
      <p className="stat-note">{installed && t`现在装的是 v${installed}。`}{version && t`登录和设置都会保留。`}</p>
    </div>
    {version && (app.update
      ? <button type="button" className="btn" onClick={() => app.update!()}>{t`下载并安装`}</button>
      : <a className="btn" href={update.android?.urls[0] ?? RELEASES} target="_blank" rel="noreferrer">{t`下载安装包`}</a>)}
  </section>;
}

export function AppUpdatePage() {
  const [update, setUpdate] = useState<AppUpdate | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const check = useCallback(async () => {
    setBusy(true);
    setError("");
    try { setUpdate(await loadAppUpdate(true)); }
    catch (err) { setError(err instanceof Error ? err.message : t`检查更新失败，请稍后重试`); }
    finally { setBusy(false); }
  }, []);
  useEffect(() => {
    loadAppUpdate().then(saved => {
      setUpdate(saved);
      if (Date.now() - saved.checkedAt > FRESH) void check();
    }, (err: Error) => setError(err.message));
  }, [check]);

  const latest = update?.latest;
  const notes = latest ? releaseNotes(latest.notes) : [];
  return <div className="app-update">
    {error && <p className="problem" role="alert">{error}</p>}
    {update?.dataMounted === false && <p className="problem" role="alert">{say`记录只存在容器里，删除或更新容器就会丢失。先不要更新，按${<a href={KEEP_DATA} target="_blank" rel="noreferrer">{t`说明‖链接`}</a>}把记录存到容器外，同时会换成新版本。`}</p>}
    {update && <section className="stat-chart app-version">
      <div role="status">
        <h2>{latest ? t`有新版本 v${latest.version}` : busy ? t`正在检查更新…` : update.checkedAt ? t`已是最新版本` : t`还没有检查过更新`}</h2>
        <p className="stat-note">{say`当前版本 v${update.current}${latest?.publishedAt && t` · 新版本发布于 ${fmtTime(Date.parse(latest.publishedAt))}`}${update.checkedAt > 0 && t` · 上次查到 ${fmtTime(update.checkedAt)}`}`}</p>
      </div>
      <button type="button" className="btn" disabled={busy} onClick={() => void check()}>{busy ? t`检查中…` : t`检查更新`}</button>
    </section>}
    {update && <PhoneApp update={update} />}
    {update && latest && <>
      {update.dataMounted !== false && <section className="stat-chart app-steps">
        <h2>{t`怎么更新`}</h2>
        {update.app === "mac" ? <MacSteps download={latest.download} page={latest.page} /> : <DockerSteps />}
        <p className="stat-note">{update.app === "mac" ? t`登录、行程和设置不在应用里，替换后都会保留。` : t`登录、行程和设置在 data 和 keys 两个目录（或卷）里，更新后都会保留，不要删除它们。`}</p>
      </section>}
      <section className="stat-chart app-notes">
        <h2>{t`更新内容`}</h2>
        {notes.length > 0 && <ul>{notes.map((note, i) => <li key={i}>{note.title && <strong>{t`${note.title}：`}</strong>}{note.text}</li>)}</ul>}
        <p className="stat-note"><a href={latest.page} target="_blank" rel="noreferrer">{t`在 GitHub 查看完整说明`}</a></p>
      </section>
    </>}
  </div>;
}
