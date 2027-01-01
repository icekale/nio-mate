import { t } from "../../apps/web/i18n.js";
import { useState, type FormEvent } from "react";
import { getJson } from "../lib/battery";
import { localFetch } from "../lib/local-api";
import type { ParkingSpot } from "../lib/places";
import { fmtTime } from "../lib/vehicle";
import { useLoaded } from "./SimpleCharts";

const MAX_SIDE = 1280;

/** 照片缩小后再保存，手机原图有好几 MB */
async function shrink(file: File): Promise<string> {
  const image = await createImageBitmap(file);
  const scale = Math.min(1, MAX_SIDE / Math.max(image.width, image.height));
  const canvas = document.createElement("canvas");
  canvas.width = Math.round(image.width * scale);
  canvas.height = Math.round(image.height * scale);
  canvas.getContext("2d")!.drawImage(image, 0, 0, canvas.width, canvas.height);
  return canvas.toDataURL("image/jpeg", 0.8);
}

export function ParkingSpotCard({ stamp }: { stamp: unknown }) {
  const [version, setVersion] = useState(0);
  const [editing, setEditing] = useState(false);
  const { data: spot } = useLoaded(() => getJson<ParkingSpot | null>("/api/parking-spot", "spot"), stamp, version);
  const [text, setText] = useState("");
  const [photo, setPhoto] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");

  const send = async (init: RequestInit) => {
    setBusy(true);
    setError("");
    try {
      const res = await localFetch("/api/parking-spot", init);
      if (!res.ok) throw new Error(((await res.json().catch(() => ({}))) as { error?: string }).error ?? t`保存失败`);
      setText("");
      setPhoto(null);
      setEditing(false);
      setVersion(value => value + 1);
    } catch (err) {
      setError(err instanceof Error ? err.message : t`保存失败`);
    } finally { setBusy(false); }
  };
  const save = (event: FormEvent) => {
    event.preventDefault();
    void send({ method: "PUT", headers: { "Content-Type": "application/json" }, body: JSON.stringify({ spot: text, photo }) });
  };

  return <section className="parking-spot" aria-label={t`车位`}>
    <div className="spot-saved">
      <h2>{t`车位`}</h2>
      <p>{spot?.spot && <strong>{spot.spot}</strong>}
        <span className="stat-note">{spot ? t`${fmtTime(spot.savedAt)} 记录${spot.moved ? t`。车已经开走，这是上次的车位` : ""}` : t`还没有记下`}</span></p>
      {spot && <button type="button" className="btn ghost needs-operate" disabled={busy} onClick={() => void send({ method: "DELETE" })}>{t`清除`}</button>}
      <button type="button" className="btn needs-operate" aria-expanded={editing} onClick={() => setEditing(!editing)}>{editing ? t`取消` : spot ? t`更新` : t`记下车位`}</button>
    </div>
    {spot?.photo && <img src={spot.photo} alt={t`车位照片`} />}
    {editing && <form className="needs-operate" onSubmit={save}>
      <input type="text" maxLength={80} value={text} placeholder={t`如 B2 层 118 号`} aria-label={t`车位`} onChange={event => setText(event.target.value)} />
      <label className="btn">{photo ? t`已选照片` : t`拍照或选图`}<input type="file" accept="image/*" capture="environment" onChange={event => {
        const file = event.target.files?.[0];
        event.target.value = "";
        if (file) shrink(file).then(setPhoto, () => setError(t`无法读取这张照片`));
      }} /></label>
      <button className="btn" disabled={busy || (!text.trim() && !photo)}>{t`保存`}</button>
    </form>}
    {error && <p className="problem" role="alert">{error}</p>}
  </section>;
}
