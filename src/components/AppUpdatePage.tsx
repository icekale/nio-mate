import { useCallback, useEffect, useState } from "react";
import { loadAppUpdate, releaseNotes, type AppUpdate } from "../lib/app-update";
import { fmtTime } from "../lib/vehicle";

const FRESH = 10 * 60_000;
const README = "https://github.com/icekale/nio-mate#更新到新版本";
const KEEP_DATA = "https://github.com/icekale/nio-mate#把记录存到容器外";

function MacSteps({ download, page }: { download: string | null; page: string }) {
  return <ol>
    <li><a className="btn primary" href={download ?? page} target="_blank" rel="noreferrer">下载安装包</a></li>
    <li>下载完成后按 ⌘Q 退出 NIO Mate。只关闭窗口时，它还在菜单栏运行。</li>
    <li>打开下载的 DMG，把 NIO Mate 拖到「应用程序」，选择「替换」，再从「应用程序」打开。</li>
    <li>如果系统拦截，到「系统设置 → 隐私与安全性」点「仍要打开」。没有这个按钮时，在终端运行：
      <code>xattr -dr com.apple.quarantine "/Applications/NIO Mate.app"</code></li>
  </ol>;
}

function DockerSteps() {
  return <ol>
    <li>下载新镜像：<code>docker pull ghcr.io/icekale/nio-mate:latest</code></li>
    <li>用原来的参数重新创建容器：
      <ul>
        <li>Unraid 的 Docker 页面：点 nio-mate 图标，选「强制更新」。</li>
        <li><code>docker run</code>：先运行 <code>docker rm -f nio-mate</code>，再运行当初的启动命令。</li>
        <li>Compose 或自己构建的镜像：见 <a href={README} target="_blank" rel="noreferrer">更新说明</a>。</li>
      </ul></li>
  </ol>;
}

export function AppUpdatePage() {
  const [update, setUpdate] = useState<AppUpdate | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const check = useCallback(async () => {
    setBusy(true);
    setError("");
    try { setUpdate(await loadAppUpdate(true)); }
    catch (err) { setError(err instanceof Error ? err.message : "检查更新失败，请稍后重试"); }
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
    {update?.dataMounted === false && <p className="problem" role="alert">
      记录只存在容器里，删除或更新容器就会丢失。先不要更新，按<a href={KEEP_DATA} target="_blank" rel="noreferrer">说明</a>把记录存到容器外，同时会换成新版本。
    </p>}
    {update && <section className="stat-chart app-version">
      <div role="status">
        <h2>{latest ? `有新版本 v${latest.version}` : busy ? "正在检查更新…" : update.checkedAt ? "已是最新版本" : "还没有检查过更新"}</h2>
        <p className="stat-note">当前版本 v{update.current}{latest?.publishedAt && ` · 新版本发布于 ${fmtTime(Date.parse(latest.publishedAt))}`}
          {update.checkedAt > 0 && ` · 上次检查 ${fmtTime(update.checkedAt)}`}</p>
      </div>
      <button type="button" className="btn" disabled={busy} onClick={() => void check()}>{busy ? "检查中…" : "检查更新"}</button>
    </section>}
    {update && latest && <>
      {update.dataMounted !== false && <section className="stat-chart app-steps">
        <h2>怎么更新</h2>
        {update.app === "mac" ? <MacSteps download={latest.download} page={latest.page} /> : <DockerSteps />}
        <p className="stat-note">{update.app === "mac" ? "登录、行程和设置不在应用里，替换后都会保留。" : "登录、行程和设置在 data 和 keys 两个目录（或卷）里，更新后都会保留，不要删除它们。"}</p>
      </section>}
      <section className="stat-chart app-notes">
        <h2>更新内容</h2>
        {notes.length > 0 && <ul>{notes.map((note, i) => <li key={i}>{note.title && <strong>{note.title}：</strong>}{note.text}</li>)}</ul>}
        <p className="stat-note"><a href={latest.page} target="_blank" rel="noreferrer">在 GitHub 查看完整说明</a></p>
      </section>
    </>}
  </div>;
}
