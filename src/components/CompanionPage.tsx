import { locale, t } from "../../apps/web/i18n.js";
import { say } from "../lib/say";
import { useState, type FormEvent } from "react";
import { ownLevel, reaches } from "../../apps/web/access.js";
import { ask } from "../lib/ask";
import { getJson } from "../lib/battery";
import { fetchCompanion, saveCompanion } from "../lib/companions";
import { chargeText, periodTotal, type VehicleStatistics } from "../lib/statistics";
import { downloadBackup } from "../lib/storage-files";
import { shanghaiToday } from "../lib/usage";
import { CarPicture } from "./CarPicture";
import { LoadNote, useLoaded } from "./SimpleCharts";

const DAY = 86_400_000;
const number = (value: number) => value.toLocaleString(locale, { maximumFractionDigits: 0 });
const dayName = (at: number) => { const day = shanghaiToday(at); return t`${day.slice(0, 4)} 年 ${Number(day.slice(5, 7))} 月 ${Number(day.slice(8))} 日`; };

async function load() {
  const [car, statistics] = await Promise.all([fetchCompanion(), getJson<VehicleStatistics>("/api/statistics", "statistics")]);
  return { car, total: periodTotal(statistics, "") };
}

/** 一位老伙伴：叫什么，陪了多久，留下了哪些记录 */
export function CompanionPage({ stamp }: { stamp: unknown }) {
  const [saved, setSaved] = useState(0);
  const { data, error } = useLoaded(load, stamp, saved);
  const [name, setName] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState("");
  const [exported, setExported] = useState(false);
  if (!data) return <LoadNote error={error} />;
  const { car, total } = data;
  if (!car) return <p className="empty-state">{t`这辆车不在老伙伴里了。`}</p>;

  const save = async (change: Parameters<typeof saveCompanion>[1]) => {
    setBusy(true);
    setProblem("");
    try {
      await saveCompanion(car.key, change);
      setName(null);
      setSaved(count => count + 1);
    } catch (err) {
      setProblem(err instanceof Error ? err.message : t`保存失败`);
    } finally { setBusy(false); }
  };
  const backup = async () => {
    setBusy(true);
    setProblem("");
    setExported(false);
    try {
      await downloadBackup();
      setExported(true);
    } catch (err) {
      setProblem(err instanceof Error ? err.message : t`导出失败`);
    } finally { setBusy(false); }
  };
  const mayChange = reaches(ownLevel(), "operate");
  const naming = mayChange && (name !== null || !car.name);
  const days = Math.max(1, Math.round((car.lastAt - car.firstAt) / DAY));
  const figures = [
    [t`一起走过`, total.driveDistanceKm > 0 && `${number(total.driveDistanceKm)} km`], [t`行程`, total.driveCount > 0 && t`${number(total.driveCount)} 次`],
    [t`换电`, total.swapCount > 0 && t`${number(total.swapCount)} 次`], [t`充电`, chargeText(total)],
  ].filter((row): row is [string, string] => !!row[1]);

  return <div className="statistics">{error && <LoadNote error={error} kept />}<section className="stat-chart companion">
    <CarPicture car={{ name: car.name ?? undefined, model: car.model ?? undefined, image: car.image ?? undefined }} />
    <div>
      <h2>{car.name ?? t`一位老伙伴`}</h2>
      <p className="stat-note">{t`${dayName(car.firstAt)} 到 ${dayName(car.lastAt)}，留下了 ${number(days)} 天的记录。`}</p>
      {naming && <form onSubmit={(event: FormEvent) => { event.preventDefault(); void save({ name: name ?? "" }); }}>
        <label>{say`名字 ${<input type="text" maxLength={20} autoFocus={name !== null} value={name ?? ""} placeholder={t`如 我的 ES8`} autoComplete="off" onChange={event => setName(event.target.value)} />}`}</label>
        <button className="btn primary" disabled={busy || (!car.name && !name?.trim())}>{busy ? t`保存中…` : t`保存`}</button>
        {car.name && <button type="button" className="btn ghost" disabled={busy} onClick={() => setName(null)}>{t`取消`}</button>}
      </form>}
      {naming && <p className="stat-note">{t`${car.name ? t`留空会恢复蔚来的名字。` : t`它离开账号时还没有安装 NIO Mate，不知道是哪款车。`}名字里写上车型，就会配上那款车的图。`}</p>}
      {figures.length > 0 && <dl className="stat-tiles plain">{figures.map(([label, value]) => <div key={label}><dt>{label}</dt><dd>{value}</dd></div>)}</dl>}
      {total.driveCount === 0 && <p className="stat-note">{t`没有它的行程：车离开账号以后，蔚来不再提供它的行程，只有离开之前导入的才会留下。`}</p>}
      <p className="stat-note">{t`这辆车已经不在账号里，不再读取车况，也不会提醒。以前的记录都保存在本机，从导航进入各个页面查看。`}</p>
      {problem && <p className="problem" role="alert">{problem}</p>}
      {exported && <p className="stat-note" role="status">{t`已导出。在「设置 → 同步与设置 → 本地文件」里恢复。`}</p>}
      {mayChange && <div className="journey-actions">
        {!naming && <button type="button" className="btn" disabled={busy} onClick={() => setName(car.name ?? "")}>{t`改名字`}</button>}
        {ownLevel() === "admin" && <button type="button" className="btn" disabled={busy} onClick={() => void backup()}>{t`导出备份`}</button>}
        {!naming && <button type="button" className="btn ghost" disabled={busy} onClick={async () => {
          if (await ask(t`不在「我的账号」里列出这位老伙伴？记录都会保留，统计的「全部车辆」仍然算它，不想算可以在统计总览里改。可以在「设置 → 同步与设置 → 车辆 API」里重新显示。`, t`隐藏`)) void save({ hidden: true });
        }}>{t`隐藏`}</button>}</div>}
    </div>
  </section></div>;
}
