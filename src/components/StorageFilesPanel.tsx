import { t } from "../../apps/web/i18n.js";
import { say } from "../lib/say";
import { useEffect, useRef, useState } from "react";
import { ask } from "../lib/ask";
import { fmtTime } from "../lib/vehicle";
import {
  downloadBackup,
  downloadEverything,
  fetchStorageFiles,
  formatFileSize,
  restoreBackup,
  type StorageFileEntry,
  type StorageFilesResponse,
} from "../lib/storage-files";

function groupFiles(files: StorageFileEntry[]): { config: StorageFileEntry[]; data: StorageFileEntry[] } {
  return {
    config: files.filter((f) => f.kind === "config"),
    data: files.filter((f) => f.kind === "data"),
  };
}

function FileRow({ file }: { file: StorageFileEntry }) {
  return (
    <div className={`storage-file-row${file.exists ? "" : " missing"}`}>
      <div className="storage-file-main">
        <span className="storage-file-label">{file.label}</span>
        <code className="storage-file-name">{file.id}</code>
      </div>
      <code className="storage-file-path" title={file.path}>
        {file.path}
      </code>
      <div className="storage-file-meta">
        {file.exists ? (
          <>
            <span>{formatFileSize(file.sizeBytes)}</span>
            {file.modifiedAt != null && <span> · {fmtTime(file.modifiedAt)}</span>}
          </>
        ) : (
          <span className="muted">{t`尚未创建`}</span>
        )}
      </div>
    </div>
  );
}

export function useStorageFiles(enabled = true) {
  const [snapshot, setSnapshot] = useState<StorageFilesResponse | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [loading, setLoading] = useState(true);

  const load = async () => {
    setLoading(true);
    setError(null);
    try {
      setSnapshot(await fetchStorageFiles());
    } catch (err) {
      setError(err instanceof Error ? err.message : t`无法加载文件列表`);
    } finally {
      setLoading(false);
    }
  };

  useEffect(() => {
    if (enabled) void load();
  }, [enabled]);

  const existsCount = snapshot?.files.filter((f) => f.exists).length ?? 0;
  const totalCount = snapshot?.files.length ?? 0;

  return { snapshot, error, loading, existsCount, totalCount, reload: load };
}

interface StorageFilesPanelProps {
  embedded?: boolean;
  snapshot: StorageFilesResponse | null;
  error: string | null;
  loading: boolean;
  onReload: () => void;
}

export function StorageFilesPanel({
  embedded = false,
  snapshot,
  error,
  loading,
  onReload,
}: StorageFilesPanelProps) {
  const groups = snapshot ? groupFiles(snapshot.files) : null;
  const [backupBusy, setBackupBusy] = useState(false);
  const [backupMsg, setBackupMsg] = useState<string | null>(null);
  const [exportMsg, setExportMsg] = useState<string | null>(null);
  const fileInput = useRef<HTMLInputElement>(null);

  const handleEverything = async () => {
    setBackupBusy(true);
    setExportMsg(t`正在整理，行程多时要几秒…`);
    try {
      setExportMsg(t`已导出，${formatFileSize(await downloadEverything())}`);
    } catch (err) {
      setExportMsg(err instanceof Error ? err.message : t`导出失败`);
    } finally {
      setBackupBusy(false);
    }
  };

  const handleExport = async () => {
    setBackupBusy(true);
    setBackupMsg(null);
    try {
      const count = await downloadBackup();
      setBackupMsg(t`已导出数据库和 ${count} 个数据文件`);
    } catch (err) {
      setBackupMsg(err instanceof Error ? err.message : t`导出失败`);
    } finally {
      setBackupBusy(false);
    }
  };

  const handleRestore = async (file: File | undefined) => {
    if (!file) return;
    // 取消以后还能再选同一个文件
    if (fileInput.current) fileInput.current.value = "";
    if (!await ask(t`恢复备份会用备份里的内容覆盖同一条记录，备份之后新增的行程和充电会保留。不影响登录和配置 Token。`, t`恢复`)) return;
    setBackupBusy(true);
    setBackupMsg(null);
    try {
      const { imported, companion } = await restoreBackup(file);
      setBackupMsg(companion ? t`已恢复。这辆车不在账号里，在「我的账号」的「老伙伴」里查看` : t`已恢复数据库和 ${imported.length} 个数据文件，刷新页面后生效`);
      onReload();
    } catch (err) {
      setBackupMsg(err instanceof Error ? err.message : t`恢复失败`);
    } finally {
      setBackupBusy(false);
    }
  };

  const body = (
    <>
      <div className="storage-backup">
        <div>
          <strong>{t`导出全部数据`}</strong>
          <p className="muted">{t`每辆车的行程、轨迹、补能、花费、停车、维保、订单和车况采样，放在一个 ZIP 里：表格用 Excel 或 Numbers 就能打开，轨迹是 GPX，附有每一列的说明。老伙伴也在里面。不能用来恢复，恢复请用下面的备份。`}</p>
          <p className="muted">{t`里面有准确的位置和时间，发给别人之前请留意。`}</p>
        </div>
        <div className="storage-backup-actions">
          <button type="button" className="btn secondary" disabled={backupBusy} onClick={() => void handleEverything()}>{t`导出 ZIP`}</button>
        </div>
        {exportMsg && <p role="status" className="save-hint storage-backup-msg">{exportMsg}</p>}
      </div>
      <div className="storage-backup">
        <div>
          <strong>{t`备份与恢复`}</strong>
          <p className="muted">{t`导出当前车辆的车况、订单、行程、充电、围栏与电价、旅途和车位记录，或从备份文件恢复。已经卖掉的车也在这里恢复，会放到「老伙伴」。不包含登录、Token、配置密钥和车辆照片。`}</p>
        </div>
        <div className="storage-backup-actions">
          <button type="button" className="btn secondary" disabled={backupBusy} onClick={() => void handleExport()}>
            {backupBusy ? t`处理中…` : t`导出备份`}
          </button>
          <button type="button" className="btn ghost" disabled={backupBusy} onClick={() => fileInput.current?.click()}>{t`恢复备份`}</button>
          <input ref={fileInput} type="file" accept="application/json,.json" hidden
            onChange={event => void handleRestore(event.target.files?.[0])} />
        </div>
        {backupMsg && <p role="status" className="save-hint storage-backup-msg">{backupMsg}</p>}
      </div>
      {loading && <p className="muted api-hint">{t`正在读取文件列表…`}</p>}
      {error && (
        <p className="muted api-hint">
          {error}
          {" · "}
          <button type="button" className="btn-link" onClick={() => void onReload()}>{t`重试`}</button>
        </p>
      )}

      {groups && (
        <div className="storage-files-body">
          <p className="muted storage-files-dirs">{say`应用目录：${<code>{snapshot!.userDataDir}</code>}${" · "}数据目录：${<code>{snapshot!.dataDir}</code>}`}</p>

          <div className="storage-files-group">
            <h4 className="storage-files-group-title">{t`配置文件`}</h4>
            {groups.config.map((file) => (
              <FileRow key={file.path} file={file} />
            ))}
          </div>

          <div className="storage-files-group">
            <h4 className="storage-files-group-title">{t`数据与记录`}</h4>
            {groups.data.map((file) => (
              <FileRow key={file.path} file={file} />
            ))}
          </div>
        </div>
      )}
    </>
  );

  if (embedded) {
    return <div className="sync-hub-panel-body storage-files-panel-embedded">{body}</div>;
  }

  return (
    <details className="card-manager-details">
      <summary className="card-manager-summary">
        <span>{t`本地文件`}</span>
        <span className="drawer-summary-meta">
          {snapshot
            ? t`${snapshot.files.filter((f) => f.exists).length}/${snapshot.files.length} 个已存在`
            : t`点击展开`}
        </span>
      </summary>
      <div className="sync-hub-panel-body storage-files-panel-embedded">{body}</div>
    </details>
  );
}
