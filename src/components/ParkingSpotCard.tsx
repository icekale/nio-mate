import { useState, type FormEvent } from "react";
import { may } from "../../apps/web/access.js";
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
      if (!res.ok) throw new Error(((await res.json().catch(() => ({}))) as { error?: string }).error ?? "保存失败");
      setText("");
      setPhoto(null);
      setVersion(value => value + 1);
    } catch (err) {
      setError(err instanceof Error ? err.message : "保存失败");
    } finally { setBusy(false); }
  };
  const save = (event: FormEvent) => {
    event.preventDefault();
    void send({ method: "PUT", headers: { "Content-Type": "application/json" }, body: JSON.stringify({ spot: text, photo }) });
  };

  return <section className="stat-chart parking-spot">
    <h2>车位</h2>
    {!spot && !may("operate") && <p className="empty-state">还没有记下车位。</p>}
    {spot && <div className="spot-saved">
      {spot.photo && <img src={spot.photo} alt="车位照片" />}
      <p>{spot.spot && <strong>{spot.spot}</strong>}
        <span className="stat-note">{fmtTime(spot.savedAt)} 记录{spot.moved ? "。车已经开走，这是上次的车位" : ""}</span></p>
      <button type="button" className="btn ghost needs-operate" disabled={busy} onClick={() => void send({ method: "DELETE" })}>清除</button>
    </div>}
    <form className="needs-operate" onSubmit={save}>
      <input type="text" maxLength={80} value={text} placeholder="如 B2 层 118 号" aria-label="车位" onChange={event => setText(event.target.value)} />
      <label className="btn">{photo ? "已选照片" : "拍照或选图"}<input type="file" accept="image/*" capture="environment" onChange={event => {
        const file = event.target.files?.[0];
        event.target.value = "";
        if (file) shrink(file).then(setPhoto, () => setError("无法读取这张照片"));
      }} /></label>
      <button className="btn" disabled={busy || (!text.trim() && !photo)}>记下车位</button>
    </form>
    {error && <p className="problem" role="alert">{error}</p>}
  </section>;
}
