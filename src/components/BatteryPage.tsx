import { batteryChange, chargeHabits, getJson, rangeAt, realRange, type BatteryHistory } from "../lib/battery";
import { fetchVehicleData } from "../lib/storage";
import type { DriveRecord, EnergySessionRecord } from "../lib/timeline";
import { shanghaiToday } from "../lib/usage";
import { extractVehicleStatus } from "../lib/vehicle";
import { Bars, HourChart, LineChart, useLoaded } from "./SimpleCharts";

const RECENT = 90 * 86_400_000;
const number = (value: number, digits = 0) => value.toLocaleString("zh-CN", { maximumFractionDigits: digits });
const km = (value: number) => `${number(value)} km`;
const percent = (value: number | null) => value === null ? "—" : `${number(value)}%`;

async function load() {
  const [battery, drives, sessions, vehicle] = await Promise.all([
    getJson<BatteryHistory>("/api/battery", "battery"),
    getJson<DriveRecord[]>("/api/drives?limit=100000", "drives"),
    getJson<EnergySessionRecord[]>("/api/energy-sessions?limit=500&offset=0", "sessions"),
    fetchVehicleData(),
  ]);
  return { battery, drives, sessions, status: vehicle && extractVehicleStatus(vehicle) };
}

export function BatteryPage({ stamp }: { stamp: unknown }) {
  const { data, error } = useLoaded(load, stamp);
  if (error) return <p className="problem" role="alert">{error}</p>;
  if (!data) return <p className="muted" role="status">正在读取…</p>;
  const { battery, drives, sessions, status } = data;
  const range = realRange(drives.filter(drive => drive.startAt >= Date.now() - RECENT));
  const soc = status?.soc_status?.soc;
  const temperature = status?.hvac_status?.outside_temperature;
  const reported = status?.soc_status?.remaining_range;
  const full = range && rangeAt(range, temperature);
  const swaps = sessions.filter(row => row.kind === "swap").map(row => shanghaiToday(row.startAt));
  const days = battery.days.filter(row => row.fullRangeKm !== null);
  const change = batteryChange(battery.days, swaps);
  const habits = chargeHabits(sessions);
  const dwell = battery.dwellMinutes.reduce((sum, minutes) => sum + minutes, 0);
  const share = (from: number, to: number) => battery.dwellMinutes.slice(from, to).reduce((sum, minutes) => sum + minutes, 0) / dwell;

  return <div className="statistics">
    <section className="stat-chart">
      <h2>真实续航</h2>
      {range && full ? <>
        <dl className="stat-tiles plain">
          <div><dt>满电可行驶</dt><dd>{km(full)}</dd><dd className="stat-note">按近 90 天 {range.samples} 次行程{temperature != null ? `、当前 ${number(temperature)} °C` : ""}推算</dd></div>
          {soc != null && <div><dt>当前 {number(soc)}% 可行驶</dt><dd>{km(full * soc / 100)}</dd>
            {reported != null && reported > 0 && <dd className="stat-note">车辆显示 {km(reported)}，达成率 {number(full * soc / reported)}%</dd>}</div>}
        </dl>
        {range.temperatures.length > 1 && <><h3>不同气温下的满电续航</h3>
          <Bars rows={range.temperatures.map(row => ({
            label: `${row.from} ~ ${row.from + 5} °C`, value: `${km(row.full)} · ${row.samples} 次`,
            share: row.full / Math.max(...range.temperatures.map(other => other.full)),
          }))} /></>}
      </> : <p className="empty-state">至少需要 3 次超过 10 km 的行程才能推算。继续开车后会自动出现。</p>}
    </section>
    <div className="stat-charts">
      <section className="stat-chart">
        <h2>电池健康</h2>
        {change ? <p className="battery-change"><strong>{km(change.last)}</strong><span className="stat-note">
          最近一周的满电标准续航；{change.since} 时为 {km(change.first)}，{Math.abs(change.last / change.first - 1) < 0.005 ? "基本没有变化"
            : `${change.last > change.first ? "增加" : "减少"} ${number(Math.abs(change.last / change.first - 1) * 100, 1)}%`}</span></p>
          : <p className="stat-note">{swaps.length ? "换电后电池不同，只比较最近一次换电之后的数据；" : ""}满 14 天记录后显示变化。</p>}
        {days.length > 1 && <LineChart title="满电标准续航" format={km} marks={swaps} markLabel="换电"
          points={days.map(row => ({ label: row.day, value: row.fullRangeKm! }))} />}
      </section>
      <section className="stat-chart">
        <h2>电量停留</h2>
        {dwell >= 24 * 60 ? <>
          <Bars rows={battery.dwellMinutes.map((minutes, i) => ({
            label: `${i * 10}–${i * 10 + 10}%`, value: `${number(minutes / dwell * 100)}%`, share: minutes / Math.max(...battery.dwellMinutes),
          })).reverse()} />
          <p className="stat-note">{share(9, 10) > 0.3 ? `有 ${number(share(9, 10) * 100)}% 的时间电量在 90% 以上。平时充到 80–90% 对电池更友好。`
            : share(0, 2) > 0.2 ? `有 ${number(share(0, 2) * 100)}% 的时间电量低于 20%。尽量不要长期低电量停放。`
              : "大部分时间停留在合适的电量区间。"}</p>
        </> : <p className="empty-state">记录满一天后显示。</p>}
      </section>
      <section className="stat-chart">
        <h2>充电习惯</h2>
        {habits.count ? <>
          <dl className="stat-tiles plain">
            <div><dt>充电</dt><dd>{habits.count} 次</dd><dd className="stat-note">约 {number(habits.energyKwh, 1)} kWh · 快充 {habits.fast} · 慢充 {habits.slow}</dd></div>
            <div><dt>平均起止电量</dt><dd>{percent(habits.averageStart)} → {percent(habits.averageEnd)}</dd></div>
            <div><dt>平均电价</dt><dd>{habits.pricePerKwh === null ? "—" : `¥${habits.pricePerKwh.toFixed(2)}`}</dd><dd className="stat-note">每度，只算有费用的充电</dd></div>
          </dl>
          <h3>开始充电的时间</h3><HourChart hours={habits.hours} label="开始充电的时间" />
        </> : <p className="empty-state">还没有充电记录。换电记录在统计总览中。</p>}
      </section>
    </div>
  </div>;
}
