import { locale, t } from "../../apps/web/i18n.js";
import type { Brand, PageId } from "../../apps/web/nav.js";
import { chargeEnd } from "../../apps/web/modules/core.js";
import { localDayKey } from "./date-utils";
import { formatDurationSec, workStateLabel, type PowerFile } from "./power";
import type { StockWatchState } from "./stock-watch";
import type { RecentJourney } from "./trip";
import { placeLabel, tripTimeMs } from "./trip";
import { carWarnings, openings } from "./vehicle-issues";
import { batteryPackLabel, chargeStateLabel, fmtTime, fullChargeRangeKm, heatLevelLabel, vehicleStateLabel, type VehicleResponse } from "./vehicle";
import { autoRows, chargeLimit, degrees, formatChargingPowerKw, mirrorLabel, softwareState, tyreReadings } from "./vehicle-display";

type Block = Record<string, unknown> | undefined;

/** 顶部图下面的一项；`warn` 是需要留意 */
export interface Fact { label: string; value: string; warn?: boolean }
export interface Row { label: string; value: string; warn?: boolean; href?: string }
/** `page` 是右上角打开的页面 */
export interface Group { id: string; title: string; rows: Row[]; page?: PageId }

const DASH = "—";
const read = (block: Block, key: string): number | null => {
  const value = block?.[key];
  return typeof value === "number" && Number.isFinite(value) ? value : null;
};
const statusOf = (data: VehicleResponse | null) => (data?.data?.status ?? {}) as unknown as Record<string, Block>;

/** 车现在在做什么：“已驻车 · 未充电” */
export function stateLine(data: VehicleResponse | null): string {
  const status = statusOf(data);
  const state = read(status.exterior_status, "vehicle_state");
  const charge = read(status.soc_status, "charge_state");
  const fota = read(status.fota_status, "fota_status");
  // 行驶和换电时不用再写“未充电”；充电时两边都是“充电中”
  const charging = charge === null || state === 1 || state === 4 ? "" : chargeStateLabel(charge);
  return [...new Set([state === null ? "" : vehicleStateLabel(state, charge, fota), charging])].filter(Boolean).join(" · ");
}

/** 停着的车才提醒没锁、没关；开车时开窗、没锁都很平常 */
const isParked = (data: VehicleResponse | null) => [2, 3].includes(read(statusOf(data).exterior_status, "vehicle_state") ?? 0);

const names = (list: string[]) => list.length > 3 ? t`${list.slice(0, 3).join(t`、`)}等 ${list.length} 处` : list.join(t`、`);

function openingFact(data: VehicleResponse | null): Fact {
  const { doors, windows } = openings(data);
  const open = [...doors ?? [], ...windows ?? []];
  const parked = isParked(data);
  if (open.length) return { label: t`门窗`, value: names(open) + (parked ? t`没关` : t`开着‖门`), warn: parked };
  if (!doors && !windows) return { label: t`门窗`, value: DASH };
  return { label: t`门窗`, value: doors && windows ? t`全部关闭` : doors ? t`车门都关着` : t`车窗都关着` };
}

function tyreFact(data: VehicleResponse | null): Fact {
  const tyres = tyreReadings(statusOf(data).tyre_status);
  const known = tyres.filter(tyre => tyre.press !== null);
  if (!known.length) return { label: t`胎压`, value: DASH };
  const odd = tyres.flatMap(({ label, press, temp, low, high, hot }) => [
    ...(low || high ? [`${label} ${press!.toFixed(1)} bar ${low ? t`偏低` : t`偏高`}`] : []),
    ...(hot ? [t`${label}胎温 ${degrees(temp, "°C")} 偏高`] : []),
  ]);
  if (odd.length) return { label: t`胎压`, value: odd.join(t`、`), warn: true };
  const values = known.map(tyre => tyre.press!.toFixed(1)).sort();
  const span = values[0] === values.at(-1) ? values[0] : `${values[0]}–${values.at(-1)}`;
  return { label: t`胎压`, value: `${span} bar${known.length === tyres.length ? t`，四轮正常` : ""}` };
}

/** 图下面的一排：锁、门窗、胎压、温度、报警。车没有上报的写“—”，不当作正常 */
export function carFacts(data: VehicleResponse | null): Fact[] {
  const status = statusOf(data);
  const lock = read(status.door_status, "vehicle_lock_status");
  const [inside, outside] = [read(status.hvac_status, "temperature"), read(status.hvac_status, "outside_temperature")];
  const alarms = carWarnings(data);
  return [
    { label: t`车锁`, value: lock === null ? DASH : lock === 1 ? t`已上锁` : t`没锁`, warn: lock !== null && lock !== 1 && isParked(data) },
    openingFact(data),
    tyreFact(data),
    { label: t`车内 / 车外`, value: inside === null && outside === null ? DASH : `${degrees(inside)} / ${degrees(outside)}` },
    { label: t`报警`, value: alarms === null ? DASH : alarms.length ? names(alarms) : t`没有`, warn: !!alarms?.length },
  ];
}

const joined = (parts: Array<string | null | false>) => parts.filter(Boolean).join(" · ");

function battery(data: VehicleResponse, power: PowerFile | null | undefined, brand: Brand, model?: string): Row[] {
  const status = statusOf(data);
  const soc = status.soc_status;
  const [level, range] = [read(soc, "soc"), read(soc, "remaining_range")];
  const full = level === null || range === null ? null : fullChargeRangeKm(range, level);
  const charging = read(soc, "charge_state") === 1;
  const limit = chargeLimit(soc);
  const [front, rear] = [read(status.lv_batt_status, "lv_batt_soc_fr"), read(status.lv_batt_status, "lv_batt_soc_re")];
  const mileage = read(status.exterior_status, "mileage");
  const spot = power?.spot;
  const month = power?.months?.[localDayKey().slice(0, 7)];
  return [
    ...(charging ? [
      { label: t`充电功率`, value: formatChargingPowerKw(read(soc, "charging_power")) },
      { label: t`预计充满`, value: chargeEnd(true, read(soc, "estimate_charge_time") ?? undefined, read(soc, "sample_time") ?? undefined) || DASH },
    ] : []),
    { label: t`满电续航`, value: full === null ? DASH : joined([`${full} km`, batteryPackLabel(full, brand, model).trim().slice(1, -1)]) },
    { label: t`充电上限`, value: limit === null ? DASH : `${limit}%` },
    ...(front === null && rear === null ? [] : [{ label: t`低压电瓶`, value: front === null || rear === null ? `${front ?? rear}%` : t`前 ${front}% · 后 ${rear}%` }]),
    ...(mileage === null ? [] : [{ label: t`总里程`, value: `${mileage.toLocaleString(locale)} km` }]),
    ...(spot ? [{
      label: t`家充桩`,
      value: joined([power?.realtime?.effective_state_desc ?? (spot.is_online ? t`在线` : t`离线`), workStateLabel(spot.work_state),
        month ? t`本月 ${month.total_real_charge_kwh.toFixed(1)} kWh` : null]),
    }] : []),
  ];
}

function body(data: VehicleResponse): Row[] {
  const status = statusOf(data);
  const { doors, windows } = openings(data);
  const lids = new Set([t`尾门`, t`前舱盖`]);
  const split = (lid: boolean) => doors?.filter(name => lids.has(name) === lid) ?? [];
  const known = (keys: string[], block: Block) => keys.filter(key => read(block, key) !== null).length;
  const parked = isParked(data);
  const row = (label: string, open: string[], reported: number, closed: string): Row[] =>
    !reported ? [] : [{ label, value: open.length ? open.join(t`、`) + (parked ? t`没关` : t`开着‖门`) : closed, warn: open.length > 0 && parked }];
  const position = (key: string) => { const value = read(status.window_status, key); return value !== null && value > 0 && value <= 100 ? ` ${Math.round(value)}%` : ""; };
  const windowKeys: Record<string, string> = { [t`左前窗`]: "win_front_left_posn", [t`右前窗`]: "win_front_right_posn", [t`左后窗`]: "win_rear_left_posn", [t`右后窗`]: "win_rear_right_posn", [t`天窗`]: "sun_roof_posn" };
  const sides = ["front_left", "front_right", "rear_left", "rear_right"].map(side => `door_ajar_${side}_status`);
  const glass = known(["win_front_left_posn", "win_front_right_posn", "win_rear_left_posn", "win_rear_right_posn"], status.window_status);
  const roof = read(status.window_status, "sun_roof_posn");
  const port = read(status.door_status, "second_charge_port_ajar_status");
  const mirrors = ["mirr_frnt_le_sts", "mirr_frnt_ri_sts"].map(key => read(status.window_status, key));
  const [left, right] = mirrors.map(value => value === null ? null : mirrorLabel(value));
  return [
    ...row(t`车门`, split(false), known(sides, status.door_status), t`都关着`),
    ...(!glass && roof === null ? [] : [windows?.length
      ? { label: t`车窗`, value: windows.map(name => name + position(windowKeys[name])).join(t`、`), warn: parked }
      : { label: t`车窗`, value: glass && roof !== null ? t`车窗和天窗都关着` : t`都关着` }]),
    ...row(t`前舱盖和尾门`, split(true), known(["engine_hood_ajar_status", "tailgate_ajar_status"], status.door_status), t`都关着`),
    // 插着枪时充电口本来就开着，所以只说明
    ...(port === null || port === 1 ? [] : [{ label: t`充电口`, value: t`开着‖充电口` }]),
    ...(left === null && right === null ? [] : [{ label: t`后视镜`, value: left === right || right === null ? left! : left === null ? right : t`左 ${left} · 右 ${right}` }]),
  ];
}

const MODES: Array<[key: string, label: string, on: number]> = [["pet_mode", t`宠物模式`, 1], ["camping_mode", t`露营模式`, 1], ["defender_mode", t`守卫模式`, 2],
  ["power_hold_mode", t`离车不下电`, 1], ["cpd_mode", t`儿童遗留检测`, 1], ["remote_video", t`远程查看`, 1]];

/** 正在加热或通风的座椅：“方向盘 低 · 前排加热 中” */
function warmth(heating: Block): string | null {
  if (!heating || !Object.keys(heating).some(key => /^(seat|steer)_/.test(key))) return null;
  const level = (...keys: string[]) => Math.max(0, ...keys.map(key => read(heating, key) ?? 0));
  const parts: Array<[string, number]> = [
    [t`方向盘`, level("steer_wheel_heat_sts")],
    [t`前排加热`, level("seat_heat_frnt_le_sts", "seat_heat_frnt_ri_sts")],
    [t`后排加热`, level("seat_heat_re_le_sts", "seat_heat_re_mid_sts", "seat_heat_re_ri_sts")],
    [t`三排加热`, level("seat_heat_thrd_le_sts", "seat_heat_thrd_ri_sts")],
    [t`通风`, level("seat_vent_frnt_le_sts", "seat_vent_frnt_ri_sts", "seat_vent_re_le_sts", "seat_vent_re_ri_sts")],
  ];
  return joined(parts.filter(([, value]) => value > 0).map(([label, value]) => `${label} ${heatLevelLabel(value)}`)) || t`加热、通风都关着`;
}

function cabin(data: VehicleResponse): Row[] {
  const status = statusOf(data);
  const climate = (status.hvac_status as { air_conditioner_on?: unknown } | undefined)?.air_conditioner_on;
  const seats = warmth(status.heating_status);
  const heating = [["hv_batt_pre_sts", t`正在预热`], ["btry_warm_up_sts", t`正在保温`]].find(([key]) => (read(status.heating_status, key) ?? 0) > 0);
  const fridge = Object.fromEntries(autoRows(status.frdg_status ?? null).map(row => [row.label, row.value]));
  const modes = status.offcar_mode_status;
  const on = MODES.filter(([key, , from]) => (read(modes, key) ?? 0) >= from).map(([, label]) => label);
  const guard = read(modes, "defender_mode_warn_count") ?? 0;
  return [
    { label: t`空调`, value: typeof climate === "boolean" ? climate ? t`开着` : t`关着` : DASH },
    ...(seats === null ? [] : [{ label: t`座椅和方向盘`, value: seats }]),
    ...(heating ? [{ label: t`动力电池`, value: heating[1] }] : []),
    ...(!fridge[t`冰箱开关`] ? [] : [{
      label: t`冰箱`,
      value: fridge[t`冰箱开关`] !== t`开启` ? t`关着` : joined([[fridge[t`冰箱模式`], fridge[t`设定温度`]].filter(Boolean).join(" "), fridge[t`冰箱门`] === t`打开‖门` && t`门开着`]) || t`开着`,
      warn: fridge[t`冰箱开关`] === t`开启` && fridge[t`冰箱门`] === t`打开‖门`,
    }]),
    ...(modes && MODES.some(([key]) => read(modes, key) !== null) ? [{ label: t`开着的模式`, value: on.join(t`、`) || t`没有` }] : []),
    ...(guard > 0 ? [{ label: t`守卫告警`, value: t`${guard} 次`, warn: true }] : []),
  ];
}

const dayOf = (at: number) => { const day = localDayKey(at); return day === localDayKey() ? "" : `${Number(day.slice(5, 7))}/${Number(day.slice(8))} `; };
const clockOf = (at: number) => fmtTime(at).split(" ").at(-1)!;

function lastTrip(trip: RecentJourney | null | undefined, today: number | null | undefined, error?: string | null): Row[] {
  if (!trip) return error ? [{ label: t`读取失败`, value: error, warn: true }] : [];
  const [start, end] = [tripTimeMs(trip.start_time), tripTimeMs(trip.end_time)];
  const ends = [trip.start_location, trip.end_location].map(placeLabel);
  const km = trip.trip_odometer;
  return [
    ...(start && end ? [{
      label: ends.every(name => name === DASH) ? t`时间` : ends[0] === ends[1] ? ends[0] : ends.join(" → "),
      value: `${dayOf(start)}${clockOf(start)}–${dayOf(end) === dayOf(start) ? "" : dayOf(end)}${clockOf(end)}`,
    }] : []),
    { label: t`里程`, value: joined([km == null ? null : `${km} km`, trip.journey_duration_by_minutes == null ? null : formatDurationSec(trip.journey_duration_by_minutes * 60)]) || DASH },
    ...(trip.avg_speed ? [{ label: t`平均速度`, value: `${trip.avg_speed.toFixed(1)} km/h` }] : []),
    ...(today == null ? [] : [{ label: t`今天一共`, value: `${Math.round(today * 10) / 10} km` }]),
  ];
}

function software(data: VehicleResponse): Row[] {
  const status = statusOf(data);
  const { running, before, coming } = softwareState(status.fota_status);
  const maintain = read(status.maintain_status, "maintain_status");
  const todo = (status.maintain_status?.current_maintenance_list ?? []) as Array<{ name?: string }>;
  const online = (status.connection_status as { connected?: unknown } | undefined)?.connected;
  return [
    ...(coming ? [{ label: t`新版本`, value: `${coming.version} ${coming.step}` }] : []),
    ...(running ? [{ label: t`当前版本`, value: running }] : []),
    ...(before ? [{ label: t`上一版本`, value: before }] : []),
    ...(maintain === null ? [] : [{ label: t`维保`, value: maintain >= 1 ? todo.map(item => item.name).filter(Boolean).join(t`、`) || t`有待办` : t`没有待办`, warn: maintain >= 1 }]),
    ...(typeof online === "boolean" ? [{ label: t`车辆网络`, value: online ? t`在线` : t`离线` }] : []),
  ];
}

export interface DetailsInput {
  data: VehicleResponse;
  power?: PowerFile | null;
  trip?: RecentJourney | null;
  tripError?: string | null;
  /** 今天开了多少公里 */
  today?: number | null;
  stock?: StockWatchState | null;
  brand?: Brand;
  model?: string;
}

/** 合并后的几张卡片，没有内容的不列。轮胎单独画，`rows` 是空的 */
export function detailGroups({ data, power, trip, tripError, today, stock, brand = "nio", model }: DetailsInput): Group[] {
  const groups: Group[] = [
    { id: "battery", title: t`电池与充电`, rows: battery(data, power, brand, model), page: "energy" },
    { id: "body", title: t`车身`, rows: body(data) },
    { id: "tyres", title: t`轮胎`, rows: [], page: "trends" },
    { id: "cabin", title: t`座舱`, rows: cabin(data) },
    { id: "trip", title: t`最近行程`, rows: lastTrip(trip, today, tripError), page: "drives" },
    { id: "software", title: t`软件与维保`, rows: software(data), page: "updates" },
    // 平时不列；点有货的通知会打开这个页面
    { id: "stock", title: t`库存提醒`, rows: (stock?.items ?? []).filter(item => item.status === "in_stock")
      .map(item => ({ label: item.name, value: t`有货，打开商品页`, href: item.url })) },
  ];
  return groups.filter(group => group.id === "tyres" ? tyreReadings(statusOf(data).tyre_status).some(tyre => tyre.press !== null) : group.rows.length > 0);
}
