import { locale, t } from "../../apps/web/i18n.js";
import { say } from "../lib/say";
import { useEffect, useMemo, useState } from "react";
import { badges, milestones, personalRecords } from "../lib/achievements";
import { getJson, type BatteryHistory } from "../lib/battery";
import { drawPoster, type PosterTheme } from "../../apps/web/modules/poster.js";
import { reviewedYear, yearRecap } from "../lib/recap";
import { chargeText, periodTotal, statisticsYears, unpricedCharges, type VehicleStatistics } from "../lib/statistics";
import { saveFile } from "../lib/storage-files";
import { fetchEarlierDrives, type DriveRecord } from "../lib/timeline";
import { shanghaiToday } from "../lib/usage";
import { AssistedMilestones } from "./AssistedDriving";
import { ColumnChart } from "./ColumnChart";
import { LoadNote, useLoaded } from "./SimpleCharts";

const number = (value: number) => value.toLocaleString(locale, { maximumFractionDigits: 0 });
const dayName = (day: string) => day.length === 7 ? t`${day.slice(0, 4)} 年 ${Number(day.slice(5))} 月`
  : t`${day.slice(0, 4)} 年 ${Number(day.slice(5, 7))} 月 ${Number(day.slice(8))} 日`;

async function load() {
  const [statistics, drives, earlier, battery] = await Promise.all([
    getJson<VehicleStatistics>("/api/statistics", "statistics"), getJson<DriveRecord[]>("/api/drives?limit=100000", "drives"), fetchEarlierDrives(),
    getJson<BatteryHistory>("/api/battery", "battery"),
  ]);
  return { statistics, drives: [...drives, ...earlier], bills: statistics.bills, days: battery.days, capacity: battery.capacity ?? [], standing: battery.standing ?? [] };
}
type Data = Awaited<ReturnType<typeof load>>;

const MONTHS = Array.from({ length: 12 }, (_, i) => t`${i + 1}月`);

function YearReview({ data }: { data: Data }) {
  const years = statisticsYears(data.statistics);
  const [year, setYear] = useState(() => reviewedYear(years, shanghaiToday()));
  const [theme, setTheme] = useState<PosterTheme>("light");
  const [costs, setCosts] = useState(false);
  const [image, setImage] = useState<{ blob: Blob; url: string } | null>(null);
  const [error, setError] = useState("");
  const recap = useMemo(() => year ? yearRecap(data, year) : null, [data, year]);
  const content = useMemo(() => {
    const total = periodTotal(data.statistics, year);
    const inYear = (day: string) => day.startsWith(year);
    const stations = new Set(data.bills.filter(bill => bill.kind === "swap" && bill.place && inYear(bill.day)).map(bill => bill.place)).size;
    const earned = badges(data).filter(badge => badge.day && inYear(badge.day));
    return {
      title: year ? t`${year} 年用车回顾` : t`我的用车记录`,
      subtitle: `${data.bills.length || data.drives.length ? t`蔚来车主` : ""} · ${dayName(new Date(Date.now() + 8 * 3600_000).toISOString().slice(0, 10))}`,
      figures: [
        ...(total.driveDistanceKm ? [{ label: t`行驶里程`, value: `${number(total.driveDistanceKm)} km` }] : []),
        ...(total.driveCount && !total.driveUnlistedKm ? [{ label: t`行程`, value: t`${number(total.driveCount)} 次` }] : []),
        ...(total.swapCount ? [{ label: t`换电`, value: t`${number(total.swapCount)} 次` }, { label: t`到过的换电站`, value: t`${stations} 个` }] : []),
        ...(total.chargeCount ? [{ label: t`充电`, value: chargeText(total) }] : []),
        ...(costs ? [{ label: t`补能花费`, value: `¥${number(total.swapCost + total.chargeCost)}${unpricedCharges(data.statistics, year) ? t` 起` : ""}` }] : []),
      ],
      bars: recap?.months.length ? { label: t`每月里程`, unit: "km", values: recap.months, names: MONTHS } : null,
      lines: [...(recap?.highlights.map(row => row.poster) ?? []), ...earned.slice(recap ? -2 : -5).map(badge => t`获得徽章「${badge.name}」：${badge.condition}`)],
    };
  }, [data, year, costs, recap]);
  useEffect(() => {
    let current = true;
    drawPoster(content, theme).then(blob => {
      if (current) setImage({ blob, url: URL.createObjectURL(blob) });
    }, (err: unknown) => { if (current) setError(err instanceof Error ? err.message : t`无法生成海报`); });
    return () => { current = false; };
  }, [content, theme]);
  useEffect(() => () => { if (image) URL.revokeObjectURL(image.url); }, [image]);

  const choice = (label: string, active: boolean, choose: () => void) => <button key={label} type="button" aria-pressed={active}
    className={"timeline-preset" + (active ? " active" : "")} onClick={choose}>{label}</button>;
  return <section className="stat-chart poster">
    <header className="places-head"><h2>{year ? t`${year} 年度回顾` : t`我的用车记录`}</h2>
      <div className="timeline-filters-row" role="group" aria-label={t`回顾时间`}>{[...years, ""].map(value => choice(value ? t`${value} 年` : t`全部`, year === value, () => setYear(value)))}</div></header>
    {recap && recap.months.length > 0 && <>
      <dl className="recap">{recap.highlights.map(row => <div key={row.label}><dt>{row.label}</dt><dd>{row.value}</dd>{row.note && <dd className="stat-note">{row.note}</dd>}</div>)}</dl>
      <ColumnChart title={t`每月里程`} labels={MONTHS} format={value => `${number(value)} km`} series={[{ name: t`里程`, tone: "drive", values: recap.months }]} />
    </>}
    <h3>{t`分享海报`}</h3>
    <div className="poster-share"><div className="poster-options">
      <div className="timeline-filters-row" role="group" aria-label={t`海报样式`}>{choice(t`纸感`, theme === "light", () => setTheme("light"))}{choice(t`深空灰`, theme === "dark", () => setTheme("dark"))}</div>
      <label>{say`${<input type="checkbox" checked={costs} onChange={event => setCosts(event.target.checked)} />} 显示花费`}</label>
      <p className="stat-note">{t`海报不包含地点、车牌和账号信息。`}</p>
      <button type="button" className="btn" disabled={!image} onClick={() => image && saveFile(`nio-mate-${year || "all"}.png`, image.blob)}>{t`保存图片`}</button>
      {error && <p className="problem" role="alert">{error}</p>}
    </div>{image && <img src={image.url} alt={t`海报预览`} />}</div>
  </section>;
}

export function AchievementsPage({ stamp }: { stamp: unknown }) {
  const { data, error } = useLoaded(load, stamp);
  const all = useMemo(() => data && badges(data), [data]);
  if (!data || !all) return <LoadNote error={error} />;
  const earned = all.filter(badge => badge.day);
  const records = personalRecords(data);
  const steps = milestones(data);
  if (!data.bills.length && !data.drives.length) return <div className="statistics">{error && <LoadNote error={error} kept />}<p className="empty-state">{t`有行程或补能记录后，纪录和徽章会显示在这里。`}</p></div>;
  return <div className="statistics">
    {error && <LoadNote error={error} kept />}
    <YearReview data={data} />
    <section className="stat-chart">
      <h2>{t`徽章 ${earned.length} / ${all.length}`}</h2>
      <ul className="badge-grid">{[...earned, ...all.filter(badge => !badge.day)].map(badge => <li key={badge.name} data-earned={badge.day ? true : undefined}>
        <svg viewBox="0 0 48 48" aria-hidden="true"><path d="M24 3l5.6 4.3 7-.5 1.7 6.8 6 3.7L41.6 24l2.7 6.7-6 3.7-1.7 6.8-7-.5L24 45l-5.6-4.3-7 .5-1.7-6.8-6-3.7L6.4 24l-2.7-6.7 6-3.7 1.7-6.8 7 .5z" /><path d="m16.5 24.5 5.2 5.2 10-11" /></svg>
        <strong>{badge.name}</strong><span>{badge.condition}</span><small>{badge.day ? dayName(badge.day) : badge.progress ?? t`未达成`}</small>
      </li>)}</ul>
    </section>
    <div className="stat-charts">
      {records.length > 0 && <section className="stat-chart cost-review"><h2>{t`个人纪录`}</h2>
        <dl>{records.map(row => <div key={row.label}><dt>{row.label}</dt><dd>{row.value}<small>{dayName(row.day)}{row.note ? ` · ${row.note}` : ""}</small></dd></div>)}</dl></section>}
      {steps.length > 0 && <section className="stat-chart cost-review"><h2>{t`里程碑`}</h2>
        <dl>{steps.map(row => <div key={row.label}><dt>{row.label}</dt><dd>{dayName(row.day)}</dd></div>)}</dl></section>}
      {data.statistics.assistedDriving && <AssistedMilestones use={data.statistics.assistedDriving} />}
    </div>
  </div>;
}
