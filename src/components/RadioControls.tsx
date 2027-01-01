import { t } from "../../apps/web/i18n.js";
import { useState } from "react";
import { coverAt, type RadioNow } from "../lib/radio";

export const GLYPHS = {
  play: "M8 5.2v13.6L19 12z",
  pause: "M7 5h3.6v14H7zM13.4 5H17v14h-3.6z",
  next: "M5 5.4v13.2L14.6 12zM16 5h3v14h-3z",
  list: "M4 6h2v2H4zM8.5 6H20v2H8.5zM4 11h2v2H4zM8.5 11H20v2H8.5zM4 16h2v2H4zM8.5 16H20v2H8.5z",
};
export const Glyph = ({ d }: { d: string }) => <svg viewBox="0 0 24 24" aria-hidden="true"><path d={d} /></svg>;

export function PlayButton({ now, className, onClick }: { now: RadioNow | null; className: string; onClick: () => void }) {
  const state = now?.state ?? "paused";
  const going = state === "playing" || state === "loading";
  const label = going ? t`暂停` : t`播放`;
  return <button type="button" className={className} title={label} aria-label={label} aria-busy={state === "loading"} onClick={onClick}><Glyph d={going ? GLYPHS.pause : GLYPHS.play} /></button>;
}

export function radioTitle(now: RadioNow | null) {
  if (now?.state === "failed") return t`暂时放不了，点播放重试`;
  return now?.current?.title || t`正在读取节目单…`;
}

export function RadioCover({ src, width }: { src?: string; width: number }) {
  const [failed, setFailed] = useState<string>();
  if (!src || src === failed) return <span className="radio-cover">{width > 100 ? "NIO Radio" : ""}</span>;
  return <img className="radio-cover" src={coverAt(src, width)} alt="" draggable={false} onError={() => setFailed(src)} />;
}
