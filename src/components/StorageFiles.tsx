import { t } from "../../apps/web/i18n.js";
import { fetchStorageFiles, formatFileSize, type StorageFileEntry } from "../lib/storage-files";
import { fmtTime } from "../lib/vehicle";
import { LoadNote, useLoaded } from "./SimpleCharts";

const FileRow = ({ file }: { file: StorageFileEntry }) => <li className={file.exists ? undefined : "missing"}>
  <span>{file.label} <code>{file.id}</code></span>
  <small><code>{file.path}</code></small>
  <small>{file.exists ? [formatFileSize(file.sizeBytes), file.modifiedAt != null && fmtTime(file.modifiedAt)].filter(Boolean).join(" · ") : t`尚未创建`}</small>
</li>;

/** 配置和数据存在哪里 */
export function StorageFiles() {
  const { data, error } = useLoaded(fetchStorageFiles);
  return <section>
    <h3>{t`文件位置`}</h3>
    <LoadNote error={error} kept={Boolean(data)} />
    {data && <>
      <div className="setting-row"><span>{t`应用目录`}<small><code>{data.userDataDir}</code></small></span></div>
      <div className="setting-row"><span>{t`数据目录`}<small><code>{data.dataDir}</code></small></span></div>
      <details className="setting-more">
        <summary>{t`查看全部文件`}</summary>
        <ul className="storage-files">{["config", "data"].flatMap(kind => data.files.filter(file => file.kind === kind)).map(file => <FileRow key={file.path} file={file} />)}</ul>
      </details>
    </>}
  </section>;
}
