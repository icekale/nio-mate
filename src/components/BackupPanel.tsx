import { t } from "../../apps/web/i18n.js";
import { useRef, useState } from "react";
import { ask } from "../lib/ask";
import { downloadBackup, downloadEverything, formatFileSize, restoreBackup } from "../lib/storage-files";
import { AutoBackupPanel } from "./AutoBackupPanel";

/** 自动备份里有全部账号的登录，家庭成员里的管理员不能用 */
export function BackupPanel({ family }: { family: boolean }) {
  return <div className="settings-cols">
    {!family && <AutoBackupPanel />}
    <div><CarBackup /><ExportAll /></div>
  </div>;
}

/** 做完写结果，没做成写原因 */
function useTask() {
  const [busy, setBusy] = useState(false);
  const [result, setResult] = useState<{ text: string; bad?: boolean } | null>(null);
  const run = async (task: () => Promise<string>, failed: string, doing = "") => {
    setBusy(true);
    setResult(doing ? { text: doing } : null);
    try { setResult({ text: await task() }); }
    catch (err) { setResult({ text: err instanceof Error ? err.message : failed, bad: true }); }
    finally { setBusy(false); }
  };
  return { busy, run, note: result && <p role={result.bad ? "alert" : "status"} className={result.bad ? "nas-error" : "save-hint"}>{result.text}</p> };
}

function CarBackup() {
  const { busy, run, note } = useTask();
  const input = useRef<HTMLInputElement>(null);
  const restore = async (file?: File) => {
    // 取消以后还能再选同一个文件
    if (input.current) input.current.value = "";
    if (!file || !await ask(t`恢复备份会用备份里的内容覆盖同一条记录，备份之后新增的行程和充电会保留。不影响登录和配置 Token。`, t`恢复`)) return;
    void run(async () => {
      const { imported, companion } = await restoreBackup(file);
      return companion ? t`已恢复。这辆车不在账号里，在「我的账号」的「老伙伴」里查看` : t`已恢复数据库和 ${imported.length} 个数据文件，刷新页面后生效`;
    }, t`恢复失败`);
  };
  return <section>
    <h3>{t`只备份正在看的这辆车`}</h3>
    <p className="muted api-hint">{t`车况、订单、行程、充电、围栏与电价、旅途和车位记录，存成一个文件，不包含登录、Token 和配置密钥。已经卖掉的车也从这里恢复，会放到「老伙伴」。`}</p>
    <div className="row">
      <button type="button" className="btn" disabled={busy} onClick={() => void run(async () => t`已导出数据库和 ${await downloadBackup()} 个数据文件`, t`导出失败`)}>{busy ? t`处理中…` : t`导出这辆车`}</button>
      <button type="button" className="btn" disabled={busy} onClick={() => input.current?.click()}>{t`从文件恢复`}</button>
      <input ref={input} type="file" accept="application/json,.json" hidden onChange={event => void restore(event.target.files?.[0])} />
    </div>
    {note}
  </section>;
}

function ExportAll() {
  const { busy, run, note } = useTask();
  return <section>
    <h3>{t`导出成表格`}</h3>
    <p className="muted api-hint">{t`每辆车的行程、轨迹、补能、花费、停车、维保、订单和车况采样，放在一个 ZIP 里：表格用 Excel 或 Numbers 就能打开，轨迹是 GPX，附有每一列的说明。老伙伴也在里面。不能用来恢复。`}</p>
    <p className="muted api-hint">{t`里面有准确的位置和时间，发给别人之前请留意。`}</p>
    <div className="row">
      <button type="button" className="btn" disabled={busy}
        onClick={() => void run(async () => t`已导出，${formatFileSize(await downloadEverything())}`, t`导出失败`, t`正在整理，行程多时要几秒…`)}>{t`导出 ZIP`}</button>
    </div>
    {note}
  </section>;
}
