import { locale, t } from "../../apps/web/i18n.js";
import { useState } from "react";
import { say } from "../lib/say";
import { clock } from "../../apps/web/access.js";
import { median, speedBands, type TripEnergies } from "../../apps/web/modules/core.js";
import { batteryChange, chargeCycles, chargeHabits, currentBatteryDays, dwellAdvice, getJson, rangeAt, rangeBand, realRange, seasonRanges, standingLoss, temperatureRanges, type BatteryHistory } from "../lib/battery";
import { mapCoordsFromGcj02 } from "../lib/gcj02";
import { dayStart, evenTicks } from "../lib/history-lines";
import { reachablePlaces, type PlaceHistory } from "../lib/places";
import { fetchVehicleData } from "../lib/storage";
import { batteryStays, earlierBatteries, type SwapArchive } from "../lib/swap-archive";
import { fetchEarlierDrives, fetchEnergySessions, type DriveRecord } from "../lib/timeline";
import { shanghaiToday } from "../lib/usage";
import { extractVehicleStatus, isValidGps } from "../lib/vehicle";
import { HistoryChart } from "./HistoryChart";
import { Bars, HourChart, LoadNote, useLoaded } from "./SimpleCharts";

/** 用三辆车一年的行程比较过：14 天和 30 天推算下一次行程的误差差不多，60、90 天总体更大；30 天样本更多 */
const RECENT_DAYS = 30;
const SHOWN_PLACES = 8;
/** 以前的电池少于这么多块时，说不出现在这块算高还是算低 */
const MIN_BATTERIES = 3;
/** 换上时的电量只精确到 1%，推算的度数差这么多不算差别 */
const SAME_BATTERY = 0.02;
const number = (value: number, digits = 0) => value.toLocaleString(locale, { maximumFractionDigits: digits });
const km = (value: number) => `${number(value)} km`;
const monthName = (month: string) => t`${month.slice(0, 4)} 年 ${Number(month.slice(5, 7))} 月`;
const dayName = (day: string) => t`${day.slice(0, 4)} 年 ${Number(day.slice(5, 7))} 月 ${Number(day.slice(8))} 日`;
const kwhText = (value: number) => t`${number(value, 1)} 度`;
/** 后来的比原来的多了还是少了百分之几 */
const changeText = (now: number, before: number) => Math.abs(now / before - 1) < 0.005 ? t`基本没有变化`
  : `${now > before ? t`增加` : t`减少`} ${number(Math.abs(now / before - 1) * 100, 1)}%`;

async function load() {
  const [battery, drives, earlier, sessions, vehicle, settings, places, energy, archive] = await Promise.all([
    getJson<BatteryHistory>("/api/battery", "battery"),
    getJson<DriveRecord[]>("/api/drives?limit=100000", "drives"),
    fetchEarlierDrives(),
    fetchEnergySessions(),
    fetchVehicleData(),
    getJson<{ lfpBattery: boolean }>("/api/car-settings", "settings"),
    getJson<PlaceHistory>("/api/places", "history"),
    // 连接的服务器版本较旧时没有
    getJson<TripEnergies>("/api/trip-energy", "energy").catch(() => null),
    getJson<SwapArchive>("/api/swap-archive", "archive").catch(() => null),
  ]);
  return { battery, drives: [...drives, ...earlier], sessions, speeds: speedBands(energy?.trips ?? []), nop: energy?.nop ?? null, lfp: settings.lfpBattery, places, status: vehicle && extractVehicleStatus(vehicle), stays: archive ? batteryStays(archive) : [] };
}

/** 满电能存的电随时间的变化；`silence` 为 0 时每块电池各一个点，不连成一条衰减曲线 */
function CapacityChart({ title, rows, silence }: { title: string; rows: Array<{ at: number; label: string; kwh: number }>; silence: number }) {
  const [from, to] = [rows[0].at, rows[rows.length - 1].at];
  return <HistoryChart title={title} series={[{ key: "kwh", name: title, color: "var(--stat-charge)" }]} points={rows} silence={silence}
    from={from} to={to} ticks={evenTicks(rows.map(row => row.kwh))} unit={t` 度`} detail={point => kwhText(point.kwh!)} />;
}

export function BatteryPage({ stamp }: { stamp: unknown }) {
  const { data, error } = useLoaded(load, stamp);
  const [bySeason, setBySeason] = useState(false);
  if (!data) return <LoadNote error={error} />;
  const { battery, drives, sessions, places, status, speeds, nop, stays } = data;
  const now = clock();
  const range = realRange(drives.filter(drive => drive.startAt >= now - RECENT_DAYS * 86_400_000));
  const seasons = seasonRanges(drives, now);
  const temperatures = temperatureRanges(drives, now);
  const byWeather = drives.some(drive => drive.fromNio && drive.outsideTempAvg != null);
  const soc = status?.soc_status?.soc;
  const temperature = status?.hvac_status?.outside_temperature;
  const reported = status?.soc_status?.remaining_range;
  const full = range && rangeAt(range, temperature);
  const band = range && rangeBand(range, temperature);
  // 行程还不够推算时，用车辆自己显示的实际续航
  const shown = status?.soc_status?.remaining_actual_range;
  const fullKm = full || (soc && shown ? shown / soc * 100 : null);
  const position = status?.position_status;
  const reach = soc != null && fullKm && position && isValidGps(position.latitude, position.longitude)
    ? reachablePlaces(places, mapCoordsFromGcj02(position.latitude, position.longitude), soc, fullKm).slice(0, SHOWN_PLACES) : [];
  const swaps = sessions.filter(row => row.kind === "swap").map(row => shanghaiToday(row.startAt));
  const days = currentBatteryDays(battery.days, swaps);
  const change = batteryChange(days);
  const capacity = battery.capacity ?? [];
  const [oldest, newest] = [capacity[0], capacity[capacity.length - 1]];
  const kwh = newest?.kwh ?? stays[0]?.capacityKwh ?? null;
  const earlier = kwh === null ? [] : earlierBatteries(stays, kwh);
  const compared = earlier.length >= MIN_BATTERIES;
  const usual = compared ? median(earlier.map(row => row.kwh)) : 0;
  const cycles = newest && chargeCycles(sessions, newest.kwh, battery.swappedAt);
  const standing = standingLoss(battery.standing ?? [], shanghaiToday());
  const habits = chargeHabits(sessions);
  const dwell = battery.dwellMinutes.reduce((sum, minutes) => sum + minutes, 0);
  // 两种分法只有一种够数时，不用选
  const seasonal = seasons.length > 1 && (bySeason || temperatures.length < 2);
  const bands = seasonal ? seasons.map(row => ({ ...row, label: row.name }))
    : temperatures.map(row => ({ ...row, label: `${row.from} ~ ${row.from + 5} °C`, now: temperature != null && temperature >= row.from && temperature < row.from + 5 }));

  return <div className="statistics battery-page">
    {error && <LoadNote error={error} kept />}
    <dl className="stat-tiles">
      <div><dt>{t`满电可行驶`}</dt><dd>{range && full ? km(full) : "—"}</dd><dd className="stat-note">{range && full
        ? band ? t`按近 ${RECENT_DAYS} 天车外 ${band.from} ~ ${band.from + 5} °C 的 ${band.samples} 次行程推算` : t`按近 ${RECENT_DAYS} 天 ${range.samples} 次行程推算`
        : t`近 ${RECENT_DAYS} 天至少需要 3 次超过 10 km 的行程才能推算。继续开车后会自动出现。`}</dd></div>
      {full && soc != null && <div><dt>{t`当前 ${number(soc)}% 可行驶`}</dt><dd>{km(full * soc / 100)}</dd>
        {reported != null && reported > 0 && <dd className="stat-note">{t`车辆显示 ${km(reported)}，达成率 ${number(full * soc / reported)}%`}</dd>}</div>}
      {kwh !== null && <div><dt>{t`电池满电能存`}</dt><dd>{kwhText(kwh)}</dd>
        <dd className="stat-note">{battery.swappedAt ? t`${dayName(shanghaiToday(battery.swappedAt))}换上的这块` : t`按每次行程前后的电量推算`}</dd></div>}
      {standing && <div><dt>{t`停车每天掉电`}</dt><dd>{number(standing.average, 2)}%</dd><dd className="stat-note">{t`近 12 个月平均，停 10 天约掉 ${number(standing.average * 10)}%`}</dd></div>}
    </dl>
    <div className="stat-charts">
      {bands.length > 1 && <section className="stat-chart">
        <header className="places-head">
          <h2>{t`不同天气的满电续航`}</h2>
          {seasons.length > 1 && temperatures.length > 1 && <div className="timeline-filters-row" role="group" aria-label={t`分组方式`}>
            {[false, true].map(season => <button key={String(season)} type="button" aria-pressed={bySeason === season}
              className={"timeline-preset" + (bySeason === season ? " active" : "")} onClick={() => setBySeason(season)}>{season ? t`按季节` : t`按气温`}</button>)}
          </div>}
        </header>
        <Bars rows={bands.map(row => ({ label: row.label, value: t`${km(row.full)} · ${row.samples} 次`, share: row.full / Math.max(...bands.map(other => other.full)), now: row.now }))} />
        <p className="stat-note">{bands.some(row => row.now) && (seasonal ? t`深色的是现在的季节。` : t`深色的是现在的气温。`)}{seasonal
          ? t`近一年 10 km 以上的行程，取中位数；冬天指 12 月到 2 月。换过容量不同的电池时，几个季节不能直接比。`
          : say`近一年 10 km 以上的行程，取中位数，不到 3 次的不列。${byWeather && <>{say`本应用没有记录到的行程用当地天气的气温，和车上显示的可能差两三度，数据来自 ${<a href="https://open-meteo.com/" target="_blank" rel="noreferrer">Open-Meteo</a>}。`}</>}`}</p>
      </section>}
      {reach.length > 0 && <section className="stat-chart">
        <h2>{t`到常去地点`}</h2>
        <table className="reach">
          <thead><tr>{[t`地点`, t`距离`, t`单程剩`, t`往返剩`].map(name => <th key={name} scope="col">{name}</th>)}</tr></thead>
          <tbody>{reach.map(({ place, km: distance, measured, oneWay, roundTrip }) => <tr key={`${place.lat},${place.lng}`}>
            <th scope="row">{place.name ?? place.address ?? t`未命名地点`}</th><td>{measured ? km(distance) : t`约 ${km(distance)}`}</td>
            {[oneWay, roundTrip].map((left, i) => <td key={i} className={left < 0 ? "short" : undefined}>{left < 0 ? t`不够` : `${Math.round(left)}%`}</td>)}</tr>)}</tbody>
        </table>
        <p className="stat-note">{t`从现在的位置出发，按${full ? t`近 ${RECENT_DAYS} 天行程推算的真实续航` : t`车辆显示的实际续航`}（满电 ${km(fullKm!)}）估算。`}{reach.some(row => !row.measured) && t`写“约”的按直线距离估算。`}</p>
      </section>}
      <section className="stat-chart">
        <h2>{t`电池健康`}</h2>
        {capacity.length > 1 && <p className="battery-change"><strong>{kwhText(newest.kwh)}</strong><span className="stat-note">{t`${monthName(newest.month)}满电能存的电；${monthName(oldest.month)}为 ${number(oldest.kwh, 1)} 度，${changeText(newest.kwh, oldest.kwh)}`}</span></p>}
        {compared && <p className="battery-change"><strong>{Math.abs(kwh! / usual - 1) < SAME_BATTERY ? t`和以前的电池差不多` : t`比以前的电池${kwh! > usual ? t`多` : t`少`} ${number(Math.abs(kwh! / usual - 1) * 100, 1)}%`}</strong>
          <span className="stat-note">{t`之前换上的 ${earlier.length} 块同容量电池，满电能存 ${number(Math.min(...earlier.map(row => row.kwh)), 1)}–${number(Math.max(...earlier.map(row => row.kwh)), 1)} 度，现在这块 ${number(kwh!, 1)} 度`}</span></p>}
        {change && <p className="battery-change"><strong>{km(change.last)}</strong><span className="stat-note">{t`最近一周的满电标准续航；${change.since} 时为 ${km(change.first)}，${changeText(change.last, change.first)}`}</span></p>}
        {!change && !compared && capacity.length < 2 && <p className="stat-note">{t`${swaps.length ? t`换电后电池不同，只比较最近一次换电之后的数据；` : ""}满 14 天记录后显示变化。`}</p>}
        {capacity.length > 1 ? <CapacityChart title={t`满电能存的电`} silence={Infinity} rows={capacity.map(row => ({ at: dayStart(`${row.month}-01`), label: `${monthName(row.month)} · ${km(row.km)}`, kwh: row.kwh }))} />
          : compared ? <CapacityChart title={t`每块电池满电能存的电`} silence={0} rows={[...earlier, { from: stays[0].from, kwh: kwh! }].map(row => ({ at: row.from, label: t`${dayName(shanghaiToday(row.from))}换上`, kwh: row.kwh }))} />
          : days.length > 1 && <HistoryChart title={t`满电标准续航`} series={[{ key: "fullRangeKm", name: t`满电标准续航`, color: "var(--stat-charge)" }]} silence={Infinity}
            points={days.map(row => ({ at: dayStart(row.day), label: dayName(row.day), fullRangeKm: row.fullRangeKm }))} from={dayStart(days[0].day)} to={dayStart(days[days.length - 1].day)}
            ticks={evenTicks(days.map(row => row.fullRangeKm!))} unit=" km" detail={point => km(point.fullRangeKm!)} />}
        {cycles && <p className="battery-cycles">{say`${battery.swappedAt ? t`换上以后` : t`${dayName(shanghaiToday(cycles.since))}以来`}${cycles.estimated ? "" : t`充电 ${cycles.count} 次、`}充入约 ${number(cycles.kwh)} 度，相当于充满 ${<strong>{t`${number(cycles.cycles, 1)} 次`}</strong>}。${cycles.unknown > 0 && t`其中 ${cycles.unknown} 次不知道度数，没有算进去。`}${battery.swappedAt ? t`这块电池在换上之前用了多少，没有记录。` : ""}`}</p>}
        {kwh !== null && <p className="stat-note">{t`按每次行程前后的电量和度数推算，每次会上下浮动一两度，看长期的走向。`}{battery.swappedAt && t`每块电池用了多久、开了多少公里，在「换电档案」。`}</p>}
      </section>
      {standing && <section className="stat-chart">
        <h2>{t`停车掉电`}</h2>
        <Bars rows={standing.months.map(row => ({
          label: row.month, value: t`${number(row.perDay, 2)}% · ${row.stays} 次`,
          share: row.perDay / Math.max(...standing.months.map(other => other.perDay), 0.01),
        })).reverse()} />
        <p className="stat-note">{t`每个月停着时平均一天掉多少。只算停 6 小时以上、中间没有充电和换电的停车。守卫模式、远程开空调等用掉的电也在里面。停车不到 10 次的月份不列。`}</p>
      </section>}
      {(speeds.length > 1 || nop) && <section className="stat-chart">
        <h2>{t`车速和电耗`}</h2>
        {speeds.length > 1 && <>
          <p className="stat-note">{t`近 90 天，每百公里几度。`}</p>
          <Bars rows={speeds.map(row => ({
            label: row.to === null ? t`${row.from} 以上` : `${row.from}–${row.to}`, value: t`${number(row.per100, 1)} 度 · ${km(row.km)}`,
            share: row.per100 / Math.max(...speeds.map(other => other.per100)),
          }))} />
          <p className="stat-note">{t`单位 km/h，按约 1 公里一小段的平均速度分档，数据来自蔚来的行程记录。低速含等红灯和堵车时空调等的耗电。`}</p>
        </>}
        {nop && <>
          <h3>{t`NOP+ 和自己开的电耗`}</h3>
          <p className="battery-change"><strong>{nop.change === null ? t`差别不明显` : t`${nop.change < 0 ? t`少` : t`多`}用约 ${number(Math.abs(nop.change))}%`}</strong>
            <span className="stat-note">{nop.change === null ? t`同一段路上，两种开法的电耗分不出高低` : nop.change < 0 ? t`同一段路上，用 NOP+ 比自己开省电` : t`同一段路上，用 NOP+ 比自己开费电`}</span></p>
          <p className="stat-note">{t`比较了 ${nop.trips} 次行程里的 ${km(nop.km)} NOP+ 路段，只和同一条路、同方向、车速相差 5 km/h 以内的自己驾驶相比，误差约 ±${number(Math.max(1, nop.margin))} 个百分点。季节、天气和载重没有区分。`}</p>
        </>}
      </section>}
      <section className="stat-chart">
        <h2>{t`电量停留`}</h2>
        {dwell >= 24 * 60 ? <>
          <Bars rows={battery.dwellMinutes.map((minutes, i) => ({
            label: `${i * 10}–${i * 10 + 10}%`, value: `${number(minutes / dwell * 100)}%`, share: minutes / Math.max(...battery.dwellMinutes),
          })).reverse()} />
          <p className="stat-note">{t`近 90 天。${dwellAdvice(battery.dwellMinutes, data.lfp)}`}</p>
        </> : <p className="empty-state">{t`记录满一天后显示。`}</p>}
        {habits.averageStart !== null && habits.averageEnd !== null && <p className="battery-cycles">{t`充电时平均从 ${number(habits.averageStart)}% 充到 ${number(habits.averageEnd)}%。`}</p>}
        {habits.hours.some(Boolean) && <><h3>{t`开始充电的时间`}</h3><HourChart hours={habits.hours} label={t`开始充电的时间`} /></>}
      </section>
    </div>
  </div>;
}
