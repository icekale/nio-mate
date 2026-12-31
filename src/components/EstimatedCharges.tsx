import { useState } from "react";
import { countEstimatedCharges } from "../lib/statistics";

/** 推算的充电算不算进统计 */
export function EstimatedCharges({ counted, onSaved }: { counted: boolean; onSaved: () => Promise<void> }) {
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const change = async () => {
    setBusy(true);
    setError("");
    try {
      await countEstimatedCharges(!counted);
      await onSaved();
    } catch (err) {
      setError(err instanceof Error ? err.message : "保存失败");
    } finally { setBusy(false); }
  };
  return <>
    <button type="button" className="btn-link needs-admin" disabled={busy} onClick={() => void change()}>{busy ? "保存中…" : counted ? "不算进统计" : "算进统计"}</button>
    {error && <span className="problem" role="alert"> {error}</span>}
  </>;
}
