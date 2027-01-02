import { locale, t } from "../../apps/web/i18n.js";
import { useMemo, useState, useSyncExternalStore, type ReactNode } from "react";
import { drawPoster, posterStyles, skinStyle } from "../../apps/web/modules/poster.js";
import { posterBadges, type Badge } from "../lib/achievements";
import type { AchievementsView, PosterKind } from "../lib/achievements-view";
import { getJson } from "../lib/battery";
import { carType } from "../lib/car-type";
import { drawCarType, drawTrails, skinTrail, trailStyles } from "../lib/posters";
import { MONTHS, recapTotals, yearRecap } from "../lib/recap";
import { chargeText, unpricedCharges } from "../lib/statistics";
import { saveFile } from "../lib/storage-files";
import type { TrackMap } from "../lib/tracks";
import { visibleTrails, type TrailView } from "../lib/trails";
import { shanghaiToday } from "../lib/usage";
import type { AchievementsData } from "./AchievementsPage";
import { OWNERS, choice, row, usePoster } from "./Poster";
import { LoadNote, useLoaded } from "./SimpleCharts";

const number = (value: number) => value.toLocaleString(locale, { maximumFractionDigits: 0 });
const dayName = (day: string) => t`${day.slice(0, 4)} 年 ${Number(day.slice(5, 7))} 月 ${Number(day.slice(8))} 日`;
const AREAS: Record<TrailView, string> = { city: t`常开的城市`, all: t`全部` };

/** 和样式表里手机的宽度一致 */
const phone = matchMedia("(max-width: 780px)");
const usePhone = () => useSyncExternalStore(changed => { phone.addEventListener("change", changed); return () => phone.removeEventListener("change", changed); }, () => phone.matches);

const option = (label: string, choices: ReactNode[]) => <div className="poster-option"><h3 aria-hidden="true">{label}</h3>{row(label, choices)}</div>;

/** `year` 为空时是全部 */
export function PosterMaker({ data, all, stamp, years, year, view, onChange, costs, onCosts }: {
  data: AchievementsData; all: Badge[]; stamp: unknown; years: string[]; year: string;
  view: AchievementsView; onChange: (next: Partial<AchievementsView>) => void; costs: boolean; onCosts: (shown: boolean) => void;
}) {
  const { kind, area } = view;
  const theme = view.theme ?? skinStyle();
  const trailStyle = view.trailStyle ?? skinTrail();
  const small = usePhone();
  const [large, setLarge] = useState(false);
  const recap = useMemo(() => year ? yearRecap(data, year) : null, [data, year]);
  const { total, distance, trips, stations } = useMemo(() => recapTotals(data, year), [data, year]);
  const owner = OWNERS[data.brand];
  const content = useMemo(() => ({
    title: year ? t`${year} 年用车回顾` : t`我的用车记录`,
    subtitle: `${owner} · ${dayName(shanghaiToday())}`,
    figures: [
      ...(distance ? [{ label: t`行驶里程`, value: distance }] : []),
      ...(trips ? [{ label: t`行程`, value: t`${trips} 次` }] : []),
      ...(total.swapCount ? [{ label: t`换电`, value: t`${number(total.swapCount)} 次` }, { label: t`到过的换电站`, value: t`${stations} 个` }] : []),
      ...(total.chargeCount ? [{ label: t`充电`, value: chargeText(total) }] : []),
      ...(costs ? [{ label: t`补能花费`, value: `¥${number(total.swapCost + total.chargeCost)}${unpricedCharges(data.statistics, year) ? t` 起` : ""}` }] : []),
    ],
    bars: recap?.months.length ? { label: t`每月里程`, unit: "km", values: recap.months, names: MONTHS } : null,
    lines: [...(recap?.highlights.map(line => line.poster) ?? []), ...posterBadges(all, year, recap ? 2 : 5).map(badge => t`获得徽章「${badge.name}」：${badge.condition}`)],
  }), [data, all, year, costs, recap, total, distance, trips, stations, owner]);

  // 几年的轨迹有几 MB，选了光轨才读，读过的留着
  const [wanted, setWanted] = useState(kind === "trails");
  const map = useLoaded(async () => wanted ? getJson<TrackMap>("/api/tracks", "map") : null, stamp, wanted);
  const trails = useMemo(() => map.data && visibleTrails(map.data.tracks.filter(track => shanghaiToday(track.startAt).startsWith(year))), [map.data, year]);
  const character = useMemo(() => carType(data.drives, data.statistics, year), [data, year]);
  const name = data.brand === "firefly" ? t`小车 MBTI` : t`爱车 MBTI`;
  const kinds: Array<[PosterKind, string]> = [["recap", t`用车回顾`], ["trails", t`光轨`], ["type", name]];

  const draw = useMemo(() => {
    if (kind === "recap") return () => drawPoster(content, theme);
    if (kind === "type") return character.type && (() => drawCarType({ title: year ? t`${year} 年 · ${name}` : name, subtitle: owner, type: character.type }, theme));
    return trails?.trails.length ? () => drawTrails({ title: year ? t`${year} 年的光轨` : t`我的光轨`, subtitle: owner, trails: trails.trails, view: area,
      figures: [distance, trips && t`${trips} 次行程`].filter(Boolean).join(" · ") }, trailStyle) : null;
  }, [kind, content, theme, character, year, name, owner, trails, area, trailStyle, distance, trips]);
  const { image, error } = usePoster(draw);

  const picture = draw && image && <img src={image.url} alt={kind === "type" && character.type ? `${character.type.code} ${character.type.name}` : t`海报预览`} />;
  const missing = kind === "type" ? character.missing : kind === "trails" && trails && !trails.trails.length ? t`这段时间没有可以画的轨迹。` : null;
  // 有每月里程的海报很长，手机上先缩小，才看得到下面的选项
  const folded = small && kind === "recap" && !!content.bars;
  return <section className="stat-chart poster-maker">
    {picture && folded ? <button type="button" className={"poster-preview" + (large ? " large" : "")} aria-expanded={large} aria-label={large ? t`缩小海报` : t`放大海报`} onClick={() => setLarge(!large)}>{picture}</button>
      : <div className="poster-preview">{picture || (missing ? <p>{missing}</p> : kind === "trails" && !trails && <LoadNote error={map.error} />)}</div>}
    <div className="poster-settings">
      {option(t`时间`, [...years, ""].map(value => choice(value ? t`${value} 年` : t`全部`, year === value, () => onChange(value ? { year: value, all: false } : { all: true }))))}
      {option(t`内容`, kinds.map(([id, label]) => choice(label, kind === id, () => { if (id === "trails") setWanted(true); onChange({ kind: id }); })))}
      {kind === "trails" ? <>
        {option(t`颜色`, trailStyles.map(({ id, label }) => choice(label, trailStyle === id, () => onChange({ trailStyle: id }))))}
        {option(t`范围`, (Object.keys(AREAS) as TrailView[]).map(key => choice(AREAS[key], area === key, () => onChange({ area: key }))))}
      </> : option(t`样式`, posterStyles.map(({ id, label }) => choice(label, theme === id, () => onChange({ theme: id }))))}
      {kind === "recap" && <label className="setting-row"><span>{t`写上补能花费`}</span><input type="checkbox" role="switch" checked={costs} onChange={event => onCosts(event.target.checked)} /></label>}
      <button type="button" className="btn primary" disabled={!picture} onClick={() => image && saveFile(`nio-mate-${kind === "recap" ? "" : kind === "type" ? "mbti-" : "trails-"}${year || "all"}.png`, image.blob)}>{t`保存图片`}</button>
      {error && <p className="problem" role="alert">{error}</p>}
      {kind === "trails" ? <>
        <p className="stat-note">{t`图上没有地图和地名，起点、终点和常去的地方附近几百米不画。熟悉当地道路的人仍可能从形状认出是哪里。`}</p>
        {trails && trails.skipped > 0 && <p className="stat-note">{t`另有 ${trails.skipped} 次行程的轨迹不完整，没有画。`}</p>}
      </> : <p className="stat-note">{kind === "type" ? t`按行程记录算的，只图一乐。分界线是我们定的，没有和其他车主比较过。` : t`海报不包含地点、车牌和账号信息。`}</p>}
    </div>
  </section>;
}
