import { t } from "../../apps/web/i18n.js";
import { say } from "../lib/say";
import { useMemo, useState } from "react";
import { drawPoster, posterStyles, skinStyle } from "../../apps/web/modules/poster.js";
import { getJson } from "../lib/battery";
import { campingPoster, endurance, hourlyUse, kilowatts, kwhText, percent, periodOf, timeOf, titleOf, type CampingRecord } from "../lib/camping";
import { fetchBrand } from "../lib/local-api";
import { durationText, shortAddress } from "../lib/places";
import { saveFile } from "../lib/storage-files";
import { shanghaiToday } from "../lib/usage";
import { OWNERS, choice, row, usePoster } from "./Poster";
import { LoadNote, useLoaded } from "./SimpleCharts";

async function load() {
  const [records, brand] = await Promise.all([getJson<CampingRecord[]>("/api/camping", "records"), fetchBrand()]);
  return { records, brand };
}

function Now({ record, before }: { record: CampingRecord; before: CampingRecord[] }) {
  const rest = endurance(record, before);
  const [first, second] = rest?.left ?? [];
  return <section className="stat-chart">
    <h2>{record.campingMinutes || !record.dischargeMinutes ? t`正在露营` : t`正在对外放电`}</h2>
    <p className="stat-note">{[periodOf(record), record.place && shortAddress(record.place), t`截至 ${timeOf(record.lastAt)}`].filter(Boolean).join(" · ")}</p>
    <dl className="stat-tiles plain">
      <div><dt>{t`开了多久`}</dt><dd>{durationText(record.minutes)}</dd></div>
      {record.endSoc !== null && <div><dt>{t`现在电量`}</dt><dd>{percent(record.endSoc)}</dd>
        {record.usedSoc > 0 && <dd className="stat-note">{t`用掉 ${percent(record.usedSoc)}，约 ${kwhText(record.usedKwh)}`}</dd>}</div>}
      {first && <div><dt>{t`用到 ${first.floor}% 还能撑`}</dt><dd>{durationText(first.minutes)}</dd>
        {second && <dd className="stat-note">{t`用到 ${second.floor}% 约 ${durationText(second.minutes)}`}</dd>}</div>}
      {record.dischargeKwh !== null && <div><dt>{t`对外放电`}</dt><dd>{kwhText(record.dischargeKwh)}</dd></div>}
    </dl>
    <p className="stat-note">{!rest ? t`开满 2 小时、用掉 1% 以后，这里会写还能撑多久。` : <>{rest.own ? t`按这一次平均每小时 ${percent(rest.perHour)} 推算。` : t`按以前露营平均每小时 ${percent(rest.perHour)} 推算。`}{t`天气变冷、空调开大或多接了电器，会用得更快。`}</>}</p>
  </section>;
}

function Share({ record, owner }: { record: CampingRecord; owner: string }) {
  const [theme, setTheme] = useState(skinStyle);
  const [place, setPlace] = useState(false);
  const draw = useMemo(() => () => drawPoster(campingPoster(record, owner, place), theme), [record, owner, place, theme]);
  const { image, error } = usePoster(draw);
  return <div className="poster"><div className="poster-share">
    <div className="poster-options">
      {row(t`海报样式`, posterStyles.map(({ id, label }) => choice(label, theme === id, () => setTheme(id))))}
      {record.place && <label>{say`${<input type="checkbox" checked={place} onChange={event => setPlace(event.target.checked)} />} 显示地点`}</label>}
      <p className="stat-note">{t`图片不包含车牌、账号和坐标。`}</p>
      <button type="button" className="btn" disabled={!image} onClick={() => image && saveFile(`nio-mate-camping-${shanghaiToday(record.startAt)}.png`, image.blob)}>{t`保存图片`}</button>
      {error && <p className="problem" role="alert">{error}</p>}
    </div>{image && <img src={image.url} alt={t`海报预览`} />}
  </div></div>;
}

function details(record: CampingRecord): string[] {
  const { campingMinutes, dischargeMinutes, dischargeKwh, maxDischargeW, outside } = record;
  const [low, high] = outside?.map(Math.round) ?? [];
  return [
    campingMinutes > 0 ? t`露营模式开了 ${durationText(campingMinutes)}` : "",
    dischargeMinutes > 0 ? [t`对外放电 ${durationText(dischargeMinutes)}`, dischargeKwh === null ? t`车辆没有上报功率` : t`约 ${kwhText(dischargeKwh)}`,
      maxDischargeW ? t`最大 ${kilowatts(maxDischargeW)}` : ""].filter(Boolean).join(t`，`) : "",
    record.startSoc !== null && record.endSoc !== null
      ? `${t`电量 ${percent(record.startSoc)} → ${percent(record.endSoc)}`}${record.usedSoc > 0 ? t`，用掉 ${percent(record.usedSoc)}，约 ${kwhText(record.usedKwh)}` : ""}${record.charged ? t`；中途充过电，充电时用的没有算` : ""}` : "",
    outside ? t`车外 ${low === high ? `${low}` : `${low} ~ ${high}`} °C` : "",
  ].filter(Boolean);
}

export function CampingPage({ stamp }: { stamp: unknown }) {
  const { data, error } = useLoaded(load, stamp);
  const [shared, setShared] = useState<number | null>(null);
  if (!data) return <LoadNote error={error} />;
  const { records } = data;
  const now = records[0]?.endAt === null ? records[0] : null;
  const before = now ? records.slice(1) : records;
  const camps = before.filter(record => record.campingMinutes > 0);
  const sum = (rows: CampingRecord[], key: "campingMinutes" | "nights" | "usedKwh" | "dischargeKwh" | "dischargeMinutes") => rows.reduce((total, record) => total + (record[key] ?? 0), 0);
  const perHour = hourlyUse(camps);
  const given = sum(before, "dischargeKwh");
  return <div className="statistics camping">
    {error && <LoadNote error={error} kept />}
    {now && <Now record={now} before={before} />}
    {!records.length && <section className="stat-chart">
      <p className="empty-state">{t`还没有记录。在车里打开露营模式，或者用放电枪给电器供电以后，时间、地点和用了多少电会自动记在这里。`}</p>
      <p className="stat-note">{t`露营时还会按用电快慢算出剩下的电能撑多久。开始使用 NIO Mate 以前的补不回来。`}</p>
    </section>}
    {before.length > 0 && <section className="stat-chart">
      <h2>{t`一共`}</h2>
      <dl className="stat-tiles plain">
        {camps.length > 0 && <div><dt>{t`露营`}</dt><dd>{t`${camps.length} 次`}</dd><dd className="stat-note">{[sum(camps, "nights") > 0 && t`过夜 ${sum(camps, "nights")} 晚`, durationText(sum(camps, "campingMinutes"))].filter(Boolean).join(" · ")}</dd></div>}
        {camps.length > 0 && <div><dt>{t`露营用电`}</dt><dd>{kwhText(sum(camps, "usedKwh"))}</dd>{perHour !== null && <dd className="stat-note">{t`平均每小时 ${percent(perHour)}`}</dd>}</div>}
        {sum(before, "dischargeMinutes") > 0 && <div><dt>{t`对外放电`}</dt><dd>{given > 0 ? kwhText(given) : durationText(sum(before, "dischargeMinutes"))}</dd>
          {given > 0 && <dd className="stat-note">{durationText(sum(before, "dischargeMinutes"))}</dd>}</div>}
        {perHour !== null && <div><dt>{t`从 80% 用到 20% 能撑`}</dt><dd>{durationText(60 / perHour * 60)}</dd><dd className="stat-note">{t`按以前露营的平均推算`}</dd></div>}
      </dl>
      <ol className="journey-days">{before.map(record => <li key={record.startAt}>
        <h3>{titleOf(record)}<small>{` ${periodOf(record)}${record.place ? ` · ${shortAddress(record.place)}` : ""}`}</small></h3>
        <ul>{details(record).map(text => <li key={text}>{text}</li>)}</ul>
        <button type="button" className="btn" aria-expanded={shared === record.startAt} onClick={() => setShared(shared === record.startAt ? null : record.startAt)}>{shared === record.startAt ? t`收起` : t`分享图片`}</button>
        {shared === record.startAt && <Share record={record} owner={OWNERS[data.brand]} />}
      </li>)}</ol>
      <p className="stat-note">{t`停车时每隔几分钟读一次车况，时间会差几分钟。用电按电量变化算，包括空调和对外放的电；放电量按读到的功率累计，是估算。`}</p>
    </section>}
  </div>;
}
