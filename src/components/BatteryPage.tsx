import { clock } from "../../apps/web/access.js";
import { speedBands, type TripEnergies } from "../../apps/web/modules/core.js";
import { batteryChange, chargeCycles, chargeHabits, dwellAdvice, getJson, rangeAt, rangeBand, realRange, seasonRanges, standingLoss, temperatureRanges, type BatteryHistory } from "../lib/battery";
import { mapCoordsFromGcj02 } from "../lib/gcj02";
import { reachablePlaces, type PlaceHistory } from "../lib/places";
import { fetchVehicleData } from "../lib/storage";
import { fetchEarlierDrives, fetchEnergySessions, isEstimated, type DriveRecord } from "../lib/timeline";
import { shanghaiToday } from "../lib/usage";
import { extractVehicleStatus, isValidGps } from "../lib/vehicle";
import { Bars, HourChart, LineChart, useLoaded } from "./SimpleCharts";

/** 用三辆车一年的行程比较过：14 天和 30 天推算下一次行程的误差差不多，60、90 天总体更大；30 天样本更多 */
const RECENT_DAYS = 30;
const SHOWN_PLACES = 8;
const number = (value: number, digits = 0) => value.toLocaleString("zh-CN", { maximumFractionDigits: digits });
const km = (value: number) => `${number(value)} km`;
const monthName = (month: string) => `${month.slice(0, 4)} 年 ${Number(month.slice(5, 7))} 月`;
const dayName = (day: string) => `${monthName(day)} ${Number(day.slice(8))} 日`;
const percent = (value: number | null) => value === null ? "—" : `${number(value)}%`;

async function load() {
  const [battery, drives, earlier, all, vehicle, settings, places, energy, choices] = await Promise.all([
    getJson<BatteryHistory>("/api/battery", "battery"),
    getJson<DriveRecord[]>("/api/drives?limit=100000", "drives"),
    fetchEarlierDrives(),
    fetchEnergySessions(),
    fetchVehicleData(),
    getJson<{ lfpBattery: boolean }>("/api/car-settings", "settings"),
    getJson<PlaceHistory>("/api/places", "history"),
    // 连接的服务器版本较旧时没有
    getJson<TripEnergies>("/api/trip-energy", "energy").catch(() => null),
    getJson<{ estimatedCharges?: string }>("/api/global-settings", "settings").catch(() => null),
  ]);
  // 车主可以选不算推算的充电，见统计总览
  const counted = choices?.estimatedCharges === "left_out" ? all.filter(row => !isEstimated(row)) : all;
  return { battery, drives: [...drives, ...earlier], sessions: counted, leftOut: all.length - counted.length, speeds: speedBands(energy?.trips ?? []), nop: energy?.nop ?? null, lfp: settings.lfpBattery, places, status: vehicle && extractVehicleStatus(vehicle) };
}

export function BatteryPage({ stamp }: { stamp: unknown }) {
  const { data, error } = useLoaded(load, stamp);
  if (error) return <p className="problem" role="alert">{error}</p>;
  if (!data) return <p className="muted" role="status">正在读取…</p>;
  const { battery, drives, sessions, leftOut, places, status, speeds, nop } = data;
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
  const days = battery.days.filter(row => row.fullRangeKm !== null);
  const change = batteryChange(battery.days, swaps);
  const capacity = battery.capacity ?? [];
  const [oldest, newest] = [capacity[0], capacity[capacity.length - 1]];
  const cycles = newest && chargeCycles(sessions, newest.kwh, battery.swappedAt);
  const standing = standingLoss(battery.standing ?? [], shanghaiToday());
  const habits = chargeHabits(sessions);
  const dwell = battery.dwellMinutes.reduce((sum, minutes) => sum + minutes, 0);

  return <div className="statistics">
    <section className="stat-chart">
      <h2>真实续航</h2>
      {range && full ? <>
        <dl className="stat-tiles plain">
          <div><dt>满电可行驶</dt><dd>{km(full)}</dd><dd className="stat-note">按近 {RECENT_DAYS} 天{band ? `车外 ${band.from} ~ ${band.from + 5} °C 的 ${band.samples}` : ` ${range.samples}`} 次行程推算</dd></div>
          {soc != null && <div><dt>当前 {number(soc)}% 可行驶</dt><dd>{km(full * soc / 100)}</dd>
            {reported != null && reported > 0 && <dd className="stat-note">车辆显示 {km(reported)}，达成率 {number(full * soc / reported)}%</dd>}</div>}
        </dl>
        {temperatures.length > 1 && <><h3>不同气温下的满电续航</h3>
          <Bars rows={temperatures.map(row => ({
            label: `${row.from} ~ ${row.from + 5} °C`, value: `${km(row.full)} · ${row.samples} 次`,
            share: row.full / Math.max(...temperatures.map(other => other.full)),
          }))} />
          <p className="stat-note">近一年 10 km 以上的行程，取中位数，不到 3 次的不列。{byWeather && <>本应用没有记录到的行程用当地天气的气温，和车上显示的可能差两三度，数据来自 <a href="https://open-meteo.com/" target="_blank" rel="noreferrer">Open-Meteo</a>。</>}</p></>}
        {seasons.length > 1 && <><h3>不同季节的满电续航</h3>
          <Bars rows={seasons.map(row => ({
            label: row.name, value: `${km(row.full)} · ${row.samples} 次`, share: row.full / Math.max(...seasons.map(other => other.full)),
          }))} />
          <p className="stat-note">近一年 10 km 以上的行程，取中位数；冬天指 12 月到 2 月。换过容量不同的电池时，几个季节不能直接比。</p></>}
      </> : <p className="empty-state">近 {RECENT_DAYS} 天至少需要 3 次超过 10 km 的行程才能推算。继续开车后会自动出现。</p>}
    </section>
    <div className="stat-charts">
      {reach.length > 0 && <section className="stat-chart">
        <h2>到常去地点</h2>
        <p className="stat-note">从现在的位置出发，按{full ? `近 ${RECENT_DAYS} 天行程推算的真实续航` : "车辆显示的实际续航"}（满电 {km(fullKm!)}）估算。</p>
        <ol className="route-list">{reach.map(({ place, km: distance, measured, oneWay, roundTrip }) => <li key={`${place.lat},${place.lng}`}>
          <span>{place.name ?? place.address ?? "未命名地点"}</span>
          <small>{measured ? "" : "约 "}{km(distance)}{measured ? "" : "（按直线估算）"} · {oneWay < 0 ? "电量不够到达" : `单程剩 ${Math.round(oneWay)}% · 往返${roundTrip < 0 ? "电量不够" : `剩 ${Math.round(roundTrip)}%`}`}</small></li>)}</ol>
      </section>}
      {capacity.length > 1 && <section className="stat-chart">
        <h2>电池健康</h2>
        <p className="battery-change"><strong>{number(newest.kwh, 1)} 度</strong><span className="stat-note">
          {monthName(newest.month)}满电能存的电；{monthName(oldest.month)}为 {number(oldest.kwh, 1)} 度，{Math.abs(newest.kwh / oldest.kwh - 1) < 0.005 ? "基本没有变化"
            : `${newest.kwh > oldest.kwh ? "增加" : "减少"} ${number(Math.abs(newest.kwh / oldest.kwh - 1) * 100, 1)}%`}</span></p>
        <LineChart title="满电能存的电" format={value => `${number(value, 1)} 度`}
          points={capacity.map(row => ({ label: `${row.month} · ${km(row.km)}`, value: row.kwh }))} />
        {cycles && <p className="battery-cycles">{battery.swappedAt ? "换上以后" : `${dayName(shanghaiToday(cycles.since))}以来`}充电 {cycles.count} 次、充入约 {number(cycles.kwh)} 度，相当于充满 <strong>{number(cycles.cycles, 1)} 次</strong>。
          {cycles.unknown > 0 && `其中 ${cycles.unknown} 次不知道度数，没有算进去。`}{leftOut > 0 && "不含推算的充电。"}{battery.swappedAt ? "这块电池在换上之前用了多少，没有记录。" : ""}</p>}
        <p className="stat-note">{battery.swappedAt ? `只看 ${dayName(shanghaiToday(battery.swappedAt))}换上的这块电池，以前的在「换电档案」。` : ""}按每次行程前后的电量和度数推算，里程是用这块电池开过的。车辆自己的估算会上下浮动一两度，看长期的走向。</p>
      </section>}
      <section className="stat-chart">
        <h2>{capacity.length > 1 ? "满电标准续航" : "电池健康"}</h2>
        {change ? <p className="battery-change"><strong>{km(change.last)}</strong><span className="stat-note">
          最近一周的满电标准续航；{change.since} 时为 {km(change.first)}，{Math.abs(change.last / change.first - 1) < 0.005 ? "基本没有变化"
            : `${change.last > change.first ? "增加" : "减少"} ${number(Math.abs(change.last / change.first - 1) * 100, 1)}%`}</span></p>
          : <p className="stat-note">{swaps.length ? "换电后电池不同，只比较最近一次换电之后的数据；" : ""}满 14 天记录后显示变化。</p>}
        {days.length > 1 && <LineChart title="满电标准续航" format={km} marks={swaps} markLabel="换电"
          points={days.map(row => ({ label: row.day, value: row.fullRangeKm! }))} />}
      </section>
      {standing && <section className="stat-chart">
        <h2>停车掉电</h2>
        <p className="battery-change"><strong>每天 {number(standing.average, 2)}%</strong><span className="stat-note">近 12 个月平均，停 10 天约掉 {number(standing.average * 10)}%</span></p>
        <Bars rows={standing.months.map(row => ({
          label: row.month, value: `${number(row.perDay, 2)}% · ${row.stays} 次`,
          share: row.perDay / Math.max(...standing.months.map(other => other.perDay), 0.01),
        })).reverse()} />
        <p className="stat-note">只算停 6 小时以上、中间没有充电和换电的停车。守卫模式、远程开空调等用掉的电也在里面。停车不到 10 次的月份不列。</p>
      </section>}
      {speeds.length > 1 && <section className="stat-chart">
        <h2>车速和电耗</h2>
        <p className="stat-note">近 90 天，每百公里几度。</p>
        <Bars rows={speeds.map(row => ({
          label: row.to === null ? `${row.from} 以上` : `${row.from}–${row.to}`, value: `${number(row.per100, 1)} 度 · ${km(row.km)}`,
          share: row.per100 / Math.max(...speeds.map(other => other.per100)),
        }))} />
        <p className="stat-note">单位 km/h，按约 1 公里一小段的平均速度分档，数据来自蔚来的行程记录。低速含等红灯和堵车时空调等的耗电。</p>
      </section>}
      {nop && <section className="stat-chart">
        <h2>NOP+ 和自己开的电耗</h2>
        <p className="battery-change"><strong>{nop.change === null ? "差别不明显" : `${nop.change < 0 ? "少" : "多"}用约 ${number(Math.abs(nop.change))}%`}</strong>
          <span className="stat-note">{nop.change === null ? "同一段路上，两种开法的电耗分不出高低" : `同一段路上，用 NOP+ 比自己开${nop.change < 0 ? "省电" : "费电"}`}</span></p>
        <p className="stat-note">比较了 {nop.trips} 次行程里的 {km(nop.km)} NOP+ 路段，只和同一条路、同方向、车速相差 5 km/h 以内的自己驾驶相比，误差约 ±{number(Math.max(1, nop.margin))} 个百分点。季节、天气和载重没有区分。</p>
      </section>}
      <section className="stat-chart">
        <h2>电量停留</h2>
        {dwell >= 24 * 60 ? <>
          <Bars rows={battery.dwellMinutes.map((minutes, i) => ({
            label: `${i * 10}–${i * 10 + 10}%`, value: `${number(minutes / dwell * 100)}%`, share: minutes / Math.max(...battery.dwellMinutes),
          })).reverse()} />
          <p className="stat-note">近 90 天。{dwellAdvice(battery.dwellMinutes, data.lfp)}</p>
        </> : <p className="empty-state">记录满一天后显示。</p>}
      </section>
      <section className="stat-chart">
        <h2>充电习惯</h2>
        {habits.count ? <>
          <dl className="stat-tiles plain">
            <div><dt>充电</dt><dd>{habits.count} 次</dd><dd className="stat-note">约 {number(habits.energyKwh, 1)} kWh · 快充 {habits.fast} · 慢充 {habits.slow}{habits.estimated > 0 && ` · 按行程推算 ${habits.estimated}`}</dd></div>
            <div><dt>平均起止电量</dt><dd>{percent(habits.averageStart)} → {percent(habits.averageEnd)}</dd></div>
            <div><dt>平均电价</dt><dd>{habits.pricePerKwh === null ? "—" : `¥${habits.pricePerKwh.toFixed(2)}`}</dd><dd className="stat-note">每度，只算有费用的充电</dd></div>
          </dl>
          {habits.count > habits.estimated && <><h3>开始充电的时间</h3><HourChart hours={habits.hours} label="开始充电的时间" /></>}
          {leftOut > 0 && <p className="stat-note">另有 {number(leftOut)} 次推算的充电没有算进来。</p>}
        </> : <p className="empty-state">{leftOut > 0 && `${number(leftOut)} 次推算的充电没有算进来。`}还没有充电记录。换电记录在统计总览中。</p>}
      </section>
    </div>
  </div>;
}
