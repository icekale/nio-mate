import { t } from "../apps/web/i18n.js";
import { say } from "./lib/say";
import { useEffect, useRef, useState } from "react";
import { Glyph, GLYPHS, PlayButton, RadioCover, radioTitle } from "./components/RadioControls";
import { clockText, positionOf, type RadioCommand, type RadioNow } from "./lib/radio";
import { useWidget } from "./lib/use-widget";

const bridge = window.nioTray!;
const run = (command: RadioCommand) => bridge.radio(command);

function Progress({ now }: { now: RadioNow | null }) {
  const [, tick] = useState(0);
  /** 正在拖动的位置；松手后等播放器回报新位置 */
  const [dragged, setDragged] = useState<number | null>(null);
  const range = useRef<HTMLInputElement>(null);
  const playing = now?.state === "playing";

  useEffect(() => {
    if (!playing) return;
    const timer = window.setInterval(() => tick(count => count + 1), 1000);
    return () => window.clearInterval(timer);
  }, [playing]);
  useEffect(() => setDragged(null), [now]);
  // React 的 onChange 在拖动途中就会触发，松手要听原生的 change
  useEffect(() => {
    const el = range.current!;
    const commit = () => run({ do: "seek", to: Number(el.value) });
    el.addEventListener("change", commit);
    return () => el.removeEventListener("change", commit);
  }, []);

  const total = now?.total ?? 0;
  const at = dragged ?? (now ? positionOf(now) : 0);
  return <>
    <input ref={range} className="radio-range" type="range" min={0} max={Math.max(1, Math.round(total))} step={1} value={Math.round(at)} disabled={!now?.loaded}
      style={{ "--done": `${total ? (at / total) * 100 : 0}%` } as React.CSSProperties}
      aria-label={t`播放进度`} aria-valuetext={t`${clockText(at)}，共 ${clockText(total)}`}
      onChange={event => setDragged(Number(event.target.value))} onPointerDown={event => event.stopPropagation()} />
    <div className="radio-time"><span>{clockText(at)}</span><span>-{clockText(total - at)}</span></div>
  </>;
}

function Skip({ by, label }: { by: number; label: string }) {
  return <button type="button" title={label} aria-label={label} onClick={() => run({ do: "skip", by })}>
    <svg viewBox="0 0 24 24" className="radio-skip" aria-hidden="true">
      <path d={by < 0 ? "M11 5h1a7.5 7.5 0 1 1-7.3 5.8M13.8 2.2 11 5l2.8 2.8" : "M13 5h-1a7.5 7.5 0 1 0 7.3 5.8M10.2 2.2 13 5l-2.8 2.8"} />
      <text x="12" y="15.4">{Math.abs(by)}</text>
    </svg>
  </button>;
}

/** 独立于车辆小组件：自己的开关和位置。声音由菜单栏面板的页面播放 */
export function RadioWidget() {
  const [now, setNow] = useState(window.nioRadioNow ?? null);
  const [folded, setFolded] = useState(window.nioWidgetShows === "player");
  const widget = useWidget(bridge);
  const playing = useRef<HTMLLIElement>(null);
  useEffect(() => {
    window.nioRadioTell = setNow;
    window.nioWidgetShow = id => setFolded(id === "player");
    setNow(window.nioRadioNow ?? null);
  }, []);
  const current = now?.current;
  useEffect(() => { playing.current?.scrollIntoView({ block: "nearest" }); }, [current?.id, folded]);

  const other = folded ? "list" : "player";
  const list = now?.list ?? [];
  return <div {...widget} className="widget radio-widget"
    onContextMenu={event => { event.preventDefault(); bridge.widgetMenu([{ id: other, label: t`显示节目单`, checked: !folded }]); }}>
    <section className="radio-player">
      <button type="button" className="radio-art" title={t`打开完整版`} aria-label={t`打开完整版`} onClick={() => bridge.radioOpen()}><RadioCover src={current?.cover} width={300} /></button>
      <div className="radio-info">
        <em>{current?.album || "NIO Radio"}</em>
        <b title={current?.title}>{radioTitle(now)}</b>
        <Progress now={now} />
        <div className="radio-buttons">
          <Skip by={-15} label={t`后退 15 秒`} />
          <PlayButton now={now} className="radio-go" onClick={() => run({ do: "toggle" })} />
          <Skip by={30} label={t`前进 30 秒`} />
          <button type="button" title={t`下一条`} aria-label={t`下一条`} onClick={() => run({ do: "next" })}><Glyph d={GLYPHS.next} /></button>
          <button type="button" className="radio-fold" title={folded ? t`显示节目单` : t`收起节目单`} aria-label={t`节目单`} aria-expanded={!folded} onClick={() => bridge.widgetShow(other)}><Glyph d={GLYPHS.list} /></button>
        </div>
      </div>
    </section>
    {!folded && list.length > 0 && <section className="radio-list">
      <h2>{say`节目单${<span>{t`${list.length} 条`}</span>}`}</h2>
      <ol>{list.map(item => {
        const on = item.id === current?.id;
        return <li key={item.id} ref={on ? playing : undefined}>
          <button type="button" aria-current={on || undefined} title={item.title} onClick={() => run({ do: "play", id: item.id })}>
            <RadioCover src={item.cover} width={90} />
            <span><b>{item.title}</b><small>{item.album || "NIO Radio"}</small></span>
            {on && now?.state === "playing" ? <i className="radio-bars" role="img" aria-label={t`正在播放`}><u /><u /><u /></i> : <time>{clockText(item.seconds)}</time>}
          </button>
        </li>;
      })}</ol>
    </section>}
  </div>;
}
