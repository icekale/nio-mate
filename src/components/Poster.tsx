import { t } from "../../apps/web/i18n.js";
import { useEffect, useState, type ReactNode } from "react";

/** 海报上的车主 */
export const OWNERS = { nio: t`蔚来车主`, onvo: t`乐道车主`, firefly: t`萤火虫车主` };

/** 画好的海报；`draw` 为 null 时没有，换了 `draw` 才重画 */
export function usePoster(draw: (() => Promise<Blob>) | null): { image: { blob: Blob; url: string } | null; error: string } {
  const [image, setImage] = useState<{ blob: Blob; url: string } | null>(null);
  const [error, setError] = useState("");
  useEffect(() => {
    let current = true;
    setError("");
    if (!draw) { setImage(null); return; }
    // 先让按钮变成选中的样子再画，光轨要算零点几秒
    const timer = setTimeout(() => void draw().then(blob => {
      if (current) setImage({ blob, url: URL.createObjectURL(blob) });
    }, (err: unknown) => { if (current) setError(err instanceof Error ? err.message : t`无法生成海报`); }), 20);
    return () => { current = false; clearTimeout(timer); };
  }, [draw]);
  useEffect(() => () => { if (image) URL.revokeObjectURL(image.url); }, [image]);
  return { image, error };
}

export const choice = (label: string, active: boolean, choose: () => void) => <button key={label} type="button" aria-pressed={active}
  className={"timeline-preset" + (active ? " active" : "")} onClick={choose}>{label}</button>;
export const row = (label: string, choices: ReactNode[]) => <div className="timeline-filters-row" role="group" aria-label={label}>{choices}</div>;
