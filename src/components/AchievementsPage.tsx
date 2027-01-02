import { locale, t } from "../../apps/web/i18n.js";
import { lookingBack } from "../../apps/web/access.js";
import { useMemo, useState } from "react";
import { badges, earnedBadges, milestones, nearestBadges, personalRecords, slashDay, type Badge } from "../lib/achievements";
import { keepAchievementsView, readAchievementsView, type AchievementsTab, type AchievementsView } from "../lib/achievements-view";
import { getJson, type BatteryHistory } from "../lib/battery";
import { fetchBrand } from "../lib/local-api";
import { MONTHS, recapTotals, reviewedYear, yearRecap, type HighlightKey } from "../lib/recap";
import { chargeText, statisticsYears, type VehicleStatistics } from "../lib/statistics";
import { fetchEarlierDrives, type DriveRecord } from "../lib/timeline";
import { shanghaiToday } from "../lib/usage";
import { AssistedMilestones } from "./AssistedDriving";
import { ColumnChart } from "./ColumnChart";
import { choice, row } from "./Poster";
import { PosterMaker } from "./PosterMaker";
import { LoadNote, useLoaded } from "./SimpleCharts";

const number = (value: number) => value.toLocaleString(locale, { maximumFractionDigits: 0 });
async function load() {
  const [statistics, drives, earlier, battery, brand] = await Promise.all([
    getJson<VehicleStatistics>("/api/statistics", "statistics"), getJson<DriveRecord[]>("/api/drives?limit=100000", "drives"), fetchEarlierDrives(),
    getJson<BatteryHistory>("/api/battery", "battery"), fetchBrand(),
  ]);
  return { brand, statistics, drives: [...drives, ...earlier], bills: statistics.bills, days: battery.days, capacity: battery.capacity ?? [], standing: battery.standing ?? [] };
}
export type AchievementsData = Awaited<ReturnType<typeof load>>;

const TABS: Array<[AchievementsTab, string]> = [["year", t`年度回顾`], ["badges", t`成就`], ["poster", t`海报`]];
/** 手机上先列这么多，其余的点开才看，和样式表里的数一致 */
const PHONE_BADGES = 6;
const PHONE_MILESTONES = 5;
const NEAREST = 3;

function BadgeList({ list, year }: { list: Badge[]; /** 只看一年时不写年份 */ year?: boolean }) {
  return <ul className="badge-list">{list.map(badge => {
    const [, month, date] = badge.day?.split("-").map(Number) ?? [];
    return <li key={badge.name} data-earned={badge.day ? true : undefined}>
      <svg viewBox="0 0 48 48" aria-hidden="true"><path d="M24 3l5.6 4.3 7-.5 1.7 6.8 6 3.7L41.6 24l2.7 6.7-6 3.7-1.7 6.8-7-.5L24 45l-5.6-4.3-7 .5-1.7-6.8-6-3.7L6.4 24l-2.7-6.7 6-3.7 1.7-6.8 7 .5z" /><path d="m16.5 24.5 5.2 5.2 10-11" /></svg>
      <strong>{badge.name}</strong><small>{badge.day ? year ? t`${month}/${date}‖月日` : slashDay(badge.day) : badge.progress}</small><span>{badge.condition}</span>
    </li>;
  })}</ul>;
}

/** 总里程旁边的几项，按这个顺序列 */
const FACTS: Array<HighlightKey | "swap" | "charge"> = ["days", "farthest", "cities", "month", "swap", "charge", "energy", "battery", "loss"];

function YearReview({ data, years, year, earned, onYear, onPoster, onBadges }: {
  data: AchievementsData; years: string[]; year: string; earned: Badge[]; onYear: (year: string) => void; onPoster: () => void; onBadges: () => void;
}) {
  const recap = useMemo(() => yearRecap(data, year), [data, year]);
  const { total, distance, trips, stations } = useMemo(() => recapTotals(data, year), [data, year]);
  if (!year) return <p className="empty-state">{t`还没有可以回顾的年份。`}</p>;
  const facts = FACTS.flatMap((key): Array<{ label: string; value: string; note?: string }> => {
    if (key === "swap") return total.swapCount ? [{ label: t`换电`, value: t`${number(total.swapCount)} 次`, note: stations ? t`在 ${stations} 个换电站` : "" }] : [];
    if (key === "charge") return total.chargeCount ? [{ label: t`充电`, value: chargeText(total) }] : [];
    return recap.highlights.filter(row => row.key === key);
  });
  const own = earned.filter(badge => badge.day!.startsWith(year));
  return <>
    <section className="stat-chart year-review">
      <header className="places-head"><h2>{t`${year} 年度回顾`}</h2>{row(t`看哪一年`, years.map(value => choice(t`${value} 年`, year === value, () => onYear(value))))}</header>
      <div className="year-top">
        <div className="year-total"><h3>{t`行驶里程`}</h3>{distance ? <strong>{distance}</strong> : <p>{t`这一年没有行程记录。`}</p>}
          {distance && <p className="stat-note">{[recap.compared, trips && t`${trips} 次行程`].filter(Boolean).join(t`，`)}</p>}
          <button type="button" className="btn" onClick={onPoster}>{t`做成海报`}</button></div>
        {recap.months.length > 0 && <ColumnChart title={t`每月里程（km）`} labels={MONTHS} format={value => `${number(value)} km`} series={[{ name: t`里程`, tone: "drive", values: recap.months }]} />}
      </div>
      {facts.length > 0 && <dl className="recap">{facts.map(fact => <div key={fact.label}><dt>{fact.label}</dt><dd>{fact.value}</dd>{fact.note && <dd className="stat-note">{fact.note}</dd>}</div>)}</dl>}
    </section>
    {own.length > 0 && <section className="stat-chart">
      <header className="places-head"><h2>{t`这一年得到的徽章`}<small>{t`${own.length} 个`}</small></h2><button type="button" className="tl-link" onClick={onBadges}>{t`看全部成就`}</button></header>
      <BadgeList list={own} year />
    </section>}
  </>;
}

function Achievements({ data, all, earned }: { data: AchievementsData; all: Badge[]; earned: Badge[] }) {
  const [allEarned, setAllEarned] = useState(false);
  const [allSteps, setAllSteps] = useState(false);
  const [allOpen, setAllOpen] = useState(false);
  const records = personalRecords(data);
  const steps = milestones(data);
  const near = nearestBadges(all, NEAREST);
  const rest = all.filter(badge => !badge.day && !near.includes(badge));
  return <>
    <section className={"stat-chart badges" + (allEarned ? " all" : "")}>
      <h2>{t`徽章`}<small>{t`得到 ${earned.length} 个，共 ${all.length} 个`}</small></h2>
      {earned.length > 0 && <BadgeList list={earned} />}
      {earned.length > PHONE_BADGES && <button type="button" className="tl-link phone-more" aria-expanded={allEarned} onClick={() => setAllEarned(!allEarned)}>{allEarned ? t`只看最近的` : t`看全部 ${earned.length} 个`}</button>}
      {near.length + rest.length > 0 && <div className="badges-open">
        <h3>{near.length ? t`还没得到的，最接近的 ${near.length} 个` : t`还没得到的`}</h3>
        {near.length > 0 && <ul className="goal-list">{near.map(badge => <li key={badge.name}><strong>{badge.name}<small>{badge.condition}</small></strong><span>{badge.progress}</span>
          <i><b style={{ width: `${badge.share! * 100}%` }} /></i></li>)}</ul>}
        {rest.length > 0 && <button type="button" className="tl-link" aria-expanded={allOpen} onClick={() => setAllOpen(!allOpen)}>{allOpen ? t`收起` : near.length ? t`看其余 ${rest.length} 个` : t`看全部 ${rest.length} 个`}</button>}
        {allOpen && <BadgeList list={rest} />}
      </div>}
    </section>
    <div className="stat-charts records">
      {records.length > 0 && <section className="stat-chart"><h2>{t`个人纪录`}</h2>
        <ul className="record-rows">{records.map(record => <li key={record.label}><span>{record.label}</span><small>{slashDay(record.day)}{record.note && ` · ${record.note}`}</small><strong>{record.value}</strong></li>)}</ul></section>}
      {steps.length > 0 && <section className={"stat-chart milestones" + (allSteps ? " all" : "")}><h2>{t`里程碑`}</h2>
        <ul className="record-rows">{steps.map(step => <li key={step.label}><span>{step.label}</span><small /><small>{slashDay(step.day)}</small></li>)}</ul>
        {steps.length > PHONE_MILESTONES && <button type="button" className="tl-link phone-more" aria-expanded={allSteps} onClick={() => setAllSteps(!allSteps)}>{allSteps ? t`只看最近的` : t`看更早的 ${steps.length - PHONE_MILESTONES} 个`}</button>}</section>}
    </div>
    {data.statistics.assistedDriving && <AssistedMilestones use={data.statistics.assistedDriving} />}
  </>;
}

export function AchievementsPage({ stamp }: { stamp: unknown }) {
  const { data, error } = useLoaded(load, stamp);
  const all = useMemo(() => data && badges(data), [data]);
  const alone = lookingBack();
  const [view, setView] = useState(() => readAchievementsView(alone));
  // 花费不记住，每次打开都要自己选
  const [costs, setCosts] = useState(false);
  if (!data || !all) return <LoadNote error={error} />;
  if (!data.bills.length && !data.drives.length) return <div className="statistics">{error && <LoadNote error={error} kept />}<p className="empty-state">{t`有行程或补能记录后，纪录和徽章会显示在这里。`}</p></div>;
  const change = (next: Partial<AchievementsView>) => {
    const changed = { ...view, ...next };
    setView(changed);
    keepAchievementsView(changed, alone);
  };
  const years = statisticsYears(data.statistics);
  // 换了一辆车，可能没有上次选的那一年
  const year = view.year && years.includes(view.year) ? view.year : reviewedYear(years, shanghaiToday());
  const earned = earnedBadges(all);
  return <div className="statistics achievements">
    {error && <LoadNote error={error} kept />}
    <div className="page-tabs" role="group" aria-label={t`成就与海报`}>{TABS.map(([tab, label]) =>
      <button key={tab} type="button" aria-pressed={view.tab === tab} onClick={() => change({ tab })}>{label}</button>)}</div>
    {view.tab === "year" ? <YearReview data={data} years={years} year={year} earned={earned} onYear={value => change({ year: value, all: false })}
      onPoster={() => change({ tab: "poster", kind: "recap", year, all: false })} onBadges={() => change({ tab: "badges" })} />
      : view.tab === "badges" ? <Achievements data={data} all={all} earned={earned} />
        : <PosterMaker data={data} all={all} stamp={stamp} years={years} year={view.all ? "" : year} view={view} onChange={change} costs={costs} onCosts={setCosts} />}
  </div>;
}
