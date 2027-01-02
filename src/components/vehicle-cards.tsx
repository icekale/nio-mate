/** 车况卡片：每张写什么，和紧凑视图里的那一句。怎么排列在 DashboardCards.tsx */
import { fromServer, locale, t } from "../../apps/web/i18n.js";
import { may } from "../../apps/web/access.js";
import type { Brand } from "../../apps/web/nav.js";
import { chargeEnd, socText } from "../../apps/web/modules/core.js";
import type { ReactNode } from "react";
import { cardLabel } from "../lib/card-layout";
import type { CheckinData } from "../lib/checkin";
import { localDayKey } from "../lib/date-utils";
import { formatDurationSec, NIO_SITE_CERT_NOT_AFTER, workStateLabel, type PowerFile } from "../lib/power";
import type { Block } from "../lib/rvs-normalize";
import { stockStatusTone, type StockWatchState } from "../lib/stock-watch";
import { placeLabel, tripTimeMs, type DailyFile, type JourneyFile } from "../lib/trip";
import {
  batteryPackLabel, chargeStateLabel, fmtTime, formatVehicleId, fullChargeRangeKm, heatLevelLabel, isValidGps, mapsUrl, vehicleStateLabel,
  type VehicleResponse, type VehicleStatus,
} from "../lib/vehicle";
import {
  autoRows, chargeLimit, chargerTypeLabel, degrees, formatChargingPowerKw, maintainStatusLabel, mirrorLabel, onOff, rowsFromBlock, softwareState,
  statusBlock, str, tripShareLabel, tyreReadings, vehlModeLabel, windowPosLabel,
} from "../lib/vehicle-display";
import { carWarnings } from "../lib/vehicle-issues";
import {
  IconBattery, IconCar, IconCube, IconDoor, IconGps, IconKey, IconLight, IconLock, IconModes, IconPlug, IconSeat, IconTemp, IconTyre, IconWifi,
  IconWindow, IconWrench,
} from "./icons";
import { RowItem, StatusPill } from "./ui";

export interface CardInput {
  data: VehicleResponse;
  /** 补齐了缺少的几组；车到底报了没有，看 `data` */
  status: VehicleStatus;
  address: string | null;
  checkin?: CheckinData | null;
  journey?: JourneyFile | null;
  daily?: DailyFile | null;
  power?: PowerFile | null;
  stock?: StockWatchState | null;
  /** 正在检查库存 */
  checking: boolean;
  onCheckStock: (id: string) => void;
  onCertificate: () => void;
  brand: Brand;
  model?: string;
}

export type Tone = "" | "blue" | "warm" | "hot";
export interface Card {
  icon: ReactNode;
  title: string;
  badge?: ReactNode;
  extra?: ReactNode;
  body: ReactNode;
  /** 紧凑视图里写的一句；`hot` 是需要留意的 */
  glance: string;
  tone: Tone;
}
type Drawn = Omit<Card, "title" | "glance" | "tone"> & Partial<Card>;

const DASH = "—";
const NO_DATA = t`暂无数据`;
const OFF = t`关闭‖开关`;
const km = (value: number) => `${value.toLocaleString(locale)} km`;
const yesNo = (value: unknown) => value ? t`是` : t`否`;
const upTo = (data: VehicleResponse) => `${chargeLimit(data.data.status.soc_status) ?? DASH}%`;

export const Blank = () => <p className="muted card-empty-hint">{NO_DATA}</p>;
type Line = { label: string; value: ReactNode };
const Lines = ({ lines }: { lines: (Line | false | null | undefined)[] }) => {
  const shown = lines.filter((line): line is Line => !!line);
  return shown.length ? shown.map(line => <RowItem key={line.label} {...line} />) : <Blank />;
};
const Alarm = ({ children }: { children: ReactNode }) => <span className="text-danger">{children}</span>;

const DOORS = [
  ["door_ajar_front_left_status", t`左前`], ["door_ajar_front_right_status", t`右前`], ["door_ajar_rear_left_status", t`左后`], ["door_ajar_rear_right_status", t`右后`],
  ["engine_hood_ajar_status", t`前备箱`], ["tailgate_ajar_status", t`尾门`], ["second_charge_port_ajar_status", t`充电口`],
];
const WINDOWS = { win_front_left_posn: t`左前窗`, win_front_right_posn: t`右前窗`, win_rear_left_posn: t`左后窗`, win_rear_right_posn: t`右后窗` };
const MODES: [key: string, label: string, from: number][] = [
  ["pet_mode", t`宠物模式`, 1], ["power_hold_mode", t`离车不下电`, 1], ["camping_mode", t`露营模式`, 1],
  // 1 只是准备好了，2 才在守卫
  ["defender_mode", t`守卫模式`, 2], ["remote_video", t`远程查看`, 1], ["cpd_mode", t`儿童遗留检测`, 1],
];

/** 照字段列出一组读数。还不清楚含义的字段也列，显示原名 */
const everything = (icon: ReactNode, block: string) => ({ status }: CardInput): Drawn => {
  const lines = autoRows(statusBlock(status, block));
  return { icon, body: <Lines lines={lines} />, glance: lines.length ? t`${lines.length} 项数据 · 点开查看` : NO_DATA };
};

function doors({ data, status }: CardInput): Drawn {
  const { door_status: read } = data.data.status as Partial<VehicleStatus>;
  const doors = DOORS.map(([key, label]) => ({ label, open: read?.[key] == null ? null : read[key] !== 1 }));
  const open = doors.filter(door => door.open).length, closed = doors.filter(door => door.open === false).length;
  const lock = read?.vehicle_lock_status, locked = lock === 1, lockText = lock == null ? DASH : locked ? t`已上锁` : t`未上锁`;
  return {
    icon: <IconDoor />,
    badge: <StatusPill tone={locked ? "dark" : "warning"}><span className="pill-with-icon"><IconLock /> {lockText}</span></StatusPill>,
    extra: <span className="door-summary">{t`${open} 开启 · ${closed} 关闭`}</span>,
    body: <>
      <div className="door-grid">
        {doors.map(({ label, open }) => <div key={label} className={`door-cell ${open === null ? "" : open ? "door-cell-open" : "door-cell-closed"}`}
          title={open === null ? NO_DATA : open ? t`开启‖门` : t`关闭‖门`}>{label}{open === null && " —"}</div>)}
      </div>
      <div className="door-legend">
        <span className="door-legend-item door-legend-closed">{t`关闭‖门`}</span>
        <span className="door-legend-item door-legend-open">{t`开启‖门`}</span>
      </div>
      <RowItem label={t`钥匙感应距离`} value={str(status.door_status, "peps_entry_distance")} />
    </>,
    // 有的门没有上报时，不说全部关闭
    ...(open ? { glance: t`${open} 处开启 · ${lockText}`, tone: "hot" }
      : closed < doors.length ? { glance: lockText } : { glance: t`全部关闭 · ${lockText}`, tone: locked ? "" : "hot" }),
  };
}

function windows({ status }: CardInput): Drawn {
  const block = status.window_status, roof = (block.sun_roof_posn ?? 0) > 0 && block.sun_roof_posn <= 100;
  // 大于 100 是车不知道，和没有上报一样
  const known = Object.keys(WINDOWS).map(key => block[key]).filter(value => value <= 100), open = known.filter(value => value > 0).length;
  const opened = [open > 0 && t`${open} 扇窗开着`, roof && t`天窗开着`].filter(Boolean).join(" · ");
  return {
    icon: <IconWindow />,
    body: <Lines lines={rowsFromBlock(block, { ...WINDOWS, sun_roof_posn: t`天窗`, mirr_frnt_le_sts: t`左后视镜`, mirr_frnt_ri_sts: t`右后视镜` },
      (key, value) => typeof value !== "number" ? null : key.startsWith("mirr_") ? mirrorLabel(value) : windowPosLabel(value))} />,
    glance: opened || (known.length === 4 ? t`全部关闭` : known.length ? t`有的没有上报` : NO_DATA),
    tone: opened ? "warm" : "",
  };
}

function tyres({ status }: CardInput): Drawn {
  const tyres = tyreReadings(status.tyre_status), none = tyres.every(tyre => tyre.press === null);
  const press = (value: number | null) => value?.toFixed(1) ?? DASH;
  return {
    icon: <IconTyre />,
    body: none ? <Blank /> : <div className="tyre-grid">
      {tyres.map(tyre => <div key={tyre.label} className="tyre-cell">
        <span className="tyre-cell-label">{tyre.label}</span>
        <span className="tyre-cell-press">{tyre.press === null ? DASH : `${press(tyre.press)} bar`}</span>
        <span className="tyre-cell-temp">{degrees(tyre.temp, "°C")}</span>
      </div>)}
    </div>,
    glance: none ? NO_DATA : `${tyres.map(tyre => press(tyre.press)).join(" / ")} bar`,
    tone: tyres.some(tyre => tyre.warn) ? "hot" : "",
  };
}

function software({ status: { fota_status: fota, position_status: { latitude, longitude } }, address }: CardInput): Drawn {
  const { running, before, coming } = softwareState(fota as unknown as Block);
  return {
    icon: <IconCube />,
    title: t`软件版本`,
    badge: coming && <StatusPill tone="warning">{coming.step}</StatusPill>,
    body: <>
      <Lines lines={[
        { label: t`当前版本`, value: running || DASH },
        coming && { label: t`新版本`, value: coming.version },
        !!before && { label: t`上一版本`, value: before },
        { label: coming ? t`新版本零件号` : t`零件号`, value: fota.current_part_no || DASH },
      ]} />
      {coming?.percent != null && <div className="fota-progress">
        <div className="fota-progress-track" role="progressbar" aria-label={coming.step} aria-valuenow={coming.percent} aria-valuemin={0} aria-valuemax={100}>
          <div className="fota-progress-bar" style={{ width: `${coming.percent}%` }} />
        </div>
      </div>}
      {may("all") && <>
        <div className="card-section-divider"><IconGps /><span>{t`GPS 位置`}</span></div>
        {isValidGps(latitude, longitude) ? <>
          <Lines lines={[{ label: t`经度`, value: longitude.toFixed(4) }, { label: t`纬度`, value: latitude.toFixed(4) }]} />
          <a className="address-pill" href={mapsUrl(latitude, longitude)} target="_blank" rel="noreferrer">{address ?? `${latitude.toFixed(2)}°N, ${longitude.toFixed(2)}°E`}</a>
        </> : <RowItem label={t`位置`} value={t`这次返回没有 GPS`} />}
      </>}
    </>,
    glance: !running ? t`暂无版本` : coming ? `${running} · ${coming.version} ${coming.step}` : running,
    tone: coming ? "blue" : "",
  };
}

function seats({ status: { heating_status: heating } }: CardInput): Drawn {
  const level = (...keys: string[]) => heatLevelLabel(Math.max(...keys.map(key => heating[key] ?? 0)));
  const lines = [
    { label: t`方向盘`, value: level("steer_wheel_heat_sts") },
    { label: t`前排左右`, value: level("seat_heat_frnt_le_sts", "seat_heat_frnt_ri_sts") },
    { label: t`后排左右`, value: level("seat_heat_re_le_sts", "seat_heat_re_ri_sts") },
    { label: t`三排左右`, value: level("seat_heat_thrd_le_sts", "seat_heat_thrd_ri_sts") },
    { label: t`通风（全部）`, value: level("seat_vent_frnt_le_sts", "seat_vent_frnt_ri_sts", "seat_vent_re_le_sts", "seat_vent_re_ri_sts") },
    { label: t`电池预热`, value: onOff(heating.hv_batt_pre_sts) },
    { label: t`电池保温`, value: onOff(heating.btry_warm_up_sts) },
  ];
  const on = lines.filter(({ value }) => value !== OFF && value !== DASH).map(({ label, value }) => `${label} ${value}`);
  return { icon: <IconSeat />, body: <Lines lines={lines} />, glance: on.slice(0, 2).join(" · ") || t`全部关闭`, tone: on.length ? "warm" : "" };
}

function connection({ data, status, checkin, brand, stock }: CardInput): Drawn {
  const link = data.data.status.connection_status as VehicleStatus["connection_status"] | undefined;
  const pill = (label: string, on: boolean) => ({ label, value: <StatusPill>{yesNo(on)}</StatusPill> });
  // 没有蔚来账号，或者账号没有分享给这台设备时，也读不到库存
  const points = brand === "nio" && !!stock;
  return {
    icon: <IconWifi />,
    body: <Lines lines={[
      points && { label: t`今日签到`, value: checkin ? <StatusPill tone={checkin.checked_in ? "success" : "neutral"}>{checkin.checked_in ? t`已签到` : t`未签到`}</StatusPill>
        : <span className="muted">{t`暂无数据，请刷新车辆`}</span> },
      points && checkin && { label: t`连续签到`, value: t`${checkin.continuous_days} 天` },
      ...(link ? [pill(t`车辆在线`, link.connected), pill(t`CDC 连接`, link.cdc_connected), pill(t`ADC 连接`, link.adc_connected),
        { label: t`连接更新`, value: fmtTime(link.update_time) }] : []),
      { label: t`车况采样`, value: fmtTime(status.soc_status.sample_time) },
    ]} />,
    glance: !link ? NO_DATA : (link.connected ? t`在线` : t`离线`) + (checkin && brand === "nio" ? t` · 连签 ${checkin.continuous_days} 天` : ""),
    tone: link && !link.connected ? "hot" : "",
  };
}

function homeCharger({ power, onCertificate }: CardInput): Drawn {
  const { spot, realtime, services: [last] = [], months, capturedAt } = power ?? {} as Partial<PowerFile>;
  const month = months?.[localDayKey().slice(0, 7)], online = spot?.is_online ? t`在线` : t`离线`;
  const clock = (time?: string) => time?.slice(0, 5) ?? DASH;
  return {
    icon: <IconPlug />,
    title: spot?.name,
    badge: spot && <StatusPill tone={spot.is_online ? "success" : "warning"}>{realtime?.effective_state_desc ?? online}</StatusPill>,
    body: <>
      {spot ? <Lines lines={[
        { label: t`型号`, value: [spot.model, spot.resource_type === "DCPowerCharger" && t`直流`].filter(Boolean).join(" · ") || DASH },
        { label: t`枪状态`, value: workStateLabel(spot.work_state) },
        { label: t`联网`, value: spot.is_online && spot.mobile_network_state ? t`在线 · 4G` : online },
        { label: t`预约充电`, value: spot.reservation_state ? `${clock(spot.reservation_starttime)} – ${clock(spot.reservation_endtime)}` : t`未开启` },
        { label: t`上次充电`, value: last?.start_time ? `${fmtTime(last.start_time)} · ${last.consume_power ?? DASH} kWh · ${formatDurationSec((last.charge_duration ?? 0) / 1000)}` : DASH },
        { label: t`本月`, value: month ? t`${month.total_charging_times} 次 · ${month.total_real_charge_kwh.toFixed(1)} kWh` : DASH },
        { label: t`固件`, value: spot.software_version ?? DASH },
        { label: t`站点证书`, value: <button type="button" className="row-link" onClick={onCertificate}>{t`至 ${NIO_SITE_CERT_NOT_AFTER}`}</button> },
      ]} /> : <p className="muted card-empty-hint">{t`在「导入与授权」中选择包含加电页面的 HAR 文件`}</p>}
      {capturedAt && <p className="muted card-foot-note">{t`数据来自抓包 · ${fmtTime(capturedAt)}`}</p>}
    </>,
  };
}

function lastTrip({ journey }: CardInput): Drawn {
  const trip = journey?.journey, start = tripTimeMs(trip?.start_time), end = tripTimeMs(trip?.end_time);
  const harsh = [trip?.rapid_acceleration, trip?.rapid_deceleration, trip?.rapid_swerve];
  return {
    icon: <IconGps />,
    badge: journey?.month && <StatusPill>{t`${journey.month} 月报`}</StatusPill>,
    body: <>
      {journey?.error && <p className="nas-error">{fromServer(journey.error)}</p>}
      {trip ? <Lines lines={[
        { label: t`时间`, value: start && end ? `${fmtTime(start)} – ${fmtTime(end)}` : DASH },
        { label: t`用时`, value: trip.journey_duration_by_minutes == null ? DASH : t`${trip.journey_duration_by_minutes} 分钟` },
        { label: t`里程`, value: trip.trip_odometer == null ? DASH : `${trip.trip_odometer} km` },
        { label: t`速度`, value: trip.avg_speed == null ? DASH : t`均 ${trip.avg_speed.toFixed(1)}${trip.max_speed == null ? "" : t` · 最高 ${trip.max_speed}`} km/h` },
        harsh.some(times => times != null) && { label: t`急加速 / 减速 / 转弯`, value: harsh.map(times => times ?? 0).join(" / ") },
        { label: t`起点`, value: placeLabel(trip.start_location) },
        { label: t`终点`, value: placeLabel(trip.end_location) },
      ]} /> : !journey?.error && <Blank />}
    </>,
  };
}

/** 换电券和驾享券有没有货 */
const stockCard = (id: "swap" | "drive") => ({ stock, checking, onCheckStock }: CardInput): Drawn => {
  const item = stock?.items.find(known => known.id === id), tone = stockStatusTone(item?.status ?? "unknown");
  const state = checking ? t`检查中…` : item?.label ?? t`尚未检查`;
  return {
    icon: <IconCube />,
    badge: <StatusPill tone={item ? tone : "neutral"}>{state}</StatusPill>,
    body: <>
      <Lines lines={[
        !!item?.goodsName && { label: t`商品`, value: item.goodsName },
        { label: t`状态`, value: state },
        !!item?.detectedText && { label: t`检测文本`, value: item.detectedText },
        !!item?.evidence && { label: t`判断依据`, value: item.evidence },
        { label: t`上次检查`, value: item?.at ? fmtTime(item.at) : DASH },
      ]} />
      {item?.error && <p className="nas-error stock-watch-error">{item.error}</p>}
      <div className="stock-watch-actions">
        <button type="button" className="btn secondary needs-operate" disabled={checking} onClick={() => onCheckStock(id)}>{checking ? t`检查中…` : t`立即检查`}</button>
        {item?.url && <a className="btn ghost" href={item.url} target="_blank" rel="noreferrer">{t`打开商品页`}</a>}
      </div>
    </>,
    glance: state,
    tone: tone === "success" ? "warm" : tone === "warning" ? "hot" : "",
  };
};

const DRAW: Record<string, (input: CardInput) => Drawn> = {
  battery: ({ data, status: { soc_status: { soc, charge_state, remaining_range, remaining_actual_range }, exterior_status }, brand, model }) => {
    const full = fullChargeRangeKm(remaining_range, soc), pack = full === null ? "" : batteryPackLabel(full, brand, model);
    return {
      icon: <IconBattery />,
      badge: <StatusPill>{chargeStateLabel(charge_state)}</StatusPill>,
      body: <>
        <div className="battery-row">
          <div className="battery-track"><div className="battery-fill" style={{ width: `${soc}%` }} /></div>
          <span className="battery-pct">{socText(soc)}%</span>
        </div>
        <Lines lines={[
          { label: t`CLTC 续航`, value: `${remaining_range} km` },
          { label: t`实估续航`, value: `${remaining_actual_range} km` },
          { label: t`总里程`, value: km(exterior_status.mileage) },
          { label: t`满电续航`, value: full === null ? DASH : <>{full} km{pack && <span className="battery-pack-hint"> {pack}</span>}</> },
          { label: t`充电上限`, value: upTo(data) },
        ]} />
      </>,
    };
  },
  charging: ({ data, status: { soc_status } }) => {
    const soc = soc_status as typeof soc_status & Record<string, number | undefined>, state = chargeStateLabel(soc.charge_state), charging = soc.charge_state === 1;
    return {
      icon: <IconPlug />,
      body: <Lines lines={[
        { label: t`充电状态`, value: state },
        { label: t`充电类型`, value: soc.charge_state === 0 ? t`未在充电` : chargerTypeLabel(soc.charger_type) },
        { label: t`预计充满`, value: chargeEnd(charging, soc.estimate_charge_time, soc.sample_time) || DASH },
        { label: t`充电功率`, value: formatChargingPowerKw(soc.charging_power) },
        { label: t`充电电流`, value: `${soc.charging_current ?? 0} A` },
        { label: t`充电电压`, value: `${soc.charging_voltage ?? 0} V` },
        { label: t`充电上限`, value: upTo(data) },
        { label: t`V2L 放电`, value: onOff(soc.v2l_status ?? 0) },
        { label: t`换电模式`, value: onOff(soc.pwr_swap_mod_sts ?? 0) },
        { label: t`智能充电`, value: onOff(soc.smt_chrg ?? 0) },
      ]} />,
      glance: t`${state} · 充到 ${chargeLimit(data.data.status.soc_status) ?? DASH}%`,
      tone: charging ? "blue" : "",
    };
  },
  doors_visual: doors,
  window: windows,
  tyre: tyres,
  software_gps: software,
  seat_heat: seats,
  connection,
  home_charger: homeCharger,
  recent_journey: lastTrip,
  stock_swap: stockCard("swap"),
  stock_drive: stockCard("drive"),
  modes: ({ status: { offcar_mode_status: modes } }) => {
    const lines = MODES.map(([key, label, from]) => ({ label, on: modes[key] >= from }));
    const on = lines.filter(line => line.on).map(({ label }) => label), alarms = modes.defender_mode_warn_count ?? 0;
    return {
      icon: <IconModes />,
      body: <Lines lines={[...lines.map(line => ({ label: line.label, value: line.on ? t`开启` : OFF })), alarms > 0 && { label: t`守卫告警`, value: <Alarm>{t`${alarms} 次`}</Alarm> }]} />,
      ...(alarms > 0 ? { glance: t`守卫告警 ${alarms} 次`, tone: "hot" } : { glance: on.join(" · ") || t`全部关闭`, tone: on.length ? "warm" : "" }),
    };
  },
  warnings: ({ data }) => {
    const warnings = carWarnings(data) ?? [];
    return {
      icon: <IconWrench />,
      body: <Lines lines={warnings.length ? warnings.map(label => ({ label, value: <Alarm>{t`报警中`}</Alarm> })) : [{ label: t`当前`, value: t`没有报警` }]} />,
      glance: warnings.join(" · ") || t`没有报警`,
      tone: warnings.length ? "hot" : "",
    };
  },
  vehicle_info: ({ status }) => {
    const { mileage, vehicle_state } = status.exterior_status;
    const state = vehicleStateLabel(vehicle_state, status.soc_status.charge_state, status.fota_status.fota_status);
    return {
      icon: <IconCar />,
      body: <Lines lines={[
        { label: t`总里程`, value: km(mileage) },
        { label: t`车辆 ID`, value: formatVehicleId(status.vehicle_id) },
        { label: t`车辆状态`, value: <span className={state === t`已驻车` ? "text-success" : ""}>{state}</span> },
      ]} />,
      glance: `${km(mileage)} · ${state}`,
    };
  },
  exterior_detail: ({ data }) => {
    const block = data.data.status.exterior_status as unknown as Block | undefined, mode = block?.vehl_mode;
    return {
      icon: <IconCar />,
      body: <Lines lines={rowsFromBlock(block ?? null,
        { vehl_mode: t`驾驶模式`, remote_park_mode: t`遥控泊车`, prkg_actv_feature: t`泊车功能`, psap_hmi_status: t`换电泊车 HMI`, comf_ena: t`舒适启用` },
        (key, value) => typeof value !== "number" ? null : key === "vehl_mode" ? vehlModeLabel(value) : onOff(value))} />,
      glance: typeof mode === "number" ? vehlModeLabel(mode) : DASH,
    };
  },
  temperature: ({ status: { hvac_status: climate } }) => {
    const on = climate.air_conditioner_on, { temperature, outside_temperature } = climate;
    return {
      icon: <IconTemp />,
      body: <Lines lines={[
        { label: t`车内`, value: degrees(temperature, "°C") },
        { label: t`车外`, value: degrees(outside_temperature, "°C") },
        { label: t`空调`, value: on ? t`开启` : OFF },
        ...rowsFromBlock(climate as unknown as Block, {
          cbn_ovr_ht_sts: t`座舱过热监测`, cbn_ovr_ht_act_sts: t`过热动作`, ccu_max_defrst_sts: t`最大除霜`, ccu_acmax_lamp_req: t`AC 最大`,
          ccu_heatg_max_lamp_req: t`暖风最大`, rem_sens_climate_set_sts: t`远程气候`, cbn_hi_t_dry_sts: t`高温干燥`,
        }, (_, value) => typeof value === "number" ? onOff(value) : null),
      ]} />,
      glance: t`车内 ${degrees(temperature)} · 车外 ${degrees(outside_temperature)}${on ? t` · 空调开` : ""}`,
      tone: on ? "warm" : "",
    };
  },
  maintain: ({ status: { maintain_status: { maintain_status: waiting, current_maintenance_list: list } } }) => {
    const due = waiting >= 1, label = maintainStatusLabel(waiting);
    return {
      icon: <IconWrench />,
      badge: <StatusPill tone={due ? "warning" : "success"}>{label}</StatusPill>,
      body: list?.length ? list.map(({ code, name }) => <RowItem key={code} label={name} value={code} />)
        : <RowItem label={t`待办`} value={due ? t`有，车辆没有写明是哪项` : t`没有`} />,
      glance: label,
      tone: due ? "hot" : "",
    };
  },
  light: ({ status: { light_status: light = {} } }) => {
    const on = [light.head_light_on >= 1 && t`大灯`, light.day_ti_runng_li_sts >= 1 && t`日行灯`,
      (light.parking_light_le_on >= 1 || light.parking_light_ri_on >= 1) && t`示宽灯`].filter(Boolean);
    return {
      icon: <IconLight />,
      body: <Lines lines={rowsFromBlock(light, { head_light_on: t`大灯`, parking_light_le_on: t`左示宽灯`, parking_light_ri_on: t`右示宽灯`, day_ti_runng_li_sts: t`日行灯` },
        (_, value) => onOff(value as number))} />,
      glance: on.length ? t`${on.join(t`、`)}开着` : t`全部关闭`,
      tone: on.length ? "warm" : "",
    };
  },
  key: ({ status }) => {
    const key = statusBlock(status, "key_status");
    return {
      icon: <IconKey />,
      body: <Lines lines={rowsFromBlock(key, { approach_door_unlock_on_off: t`近车自动解锁`, int_hndl_touch_ena_set: t`门把手感应` }, (_, value) => onOff(value as number))} />,
      glance: t`近车解锁 ${onOff(key?.approach_door_unlock_on_off as number)}`,
    };
  },
  special: ({ status }) => {
    const block = statusBlock(status, "special_status");
    return {
      icon: <IconWrench />,
      body: <Lines lines={rowsFromBlock(block, { repaired: t`维修标记`, repair_sample_time: t`维修采样时间` },
        (key, value) => key === "repair_sample_time" && typeof value === "number" ? fmtTime(value) : onOff(value as number))} />,
      glance: !block ? NO_DATA : block.repaired ? t`有维修标记` : t`无维修标记`,
      tone: block?.repaired ? "warm" : "",
    };
  },
  trip_share: ({ status }) => {
    const block = statusBlock(status, "trip_share_status"), share = block?.status;
    return {
      icon: <IconCar />,
      body: <Lines lines={rowsFromBlock(block, { status: t`分享状态` }, (_, value) => typeof value === "number" ? tripShareLabel(value) : String(value))} />,
      glance: typeof share === "number" ? tripShareLabel(share) : NO_DATA,
      tone: share === 2 ? "blue" : "",
    };
  },
  nearby_car: ({ status }) => {
    const block = statusBlock(status, "nearby_car_ctrl");
    return {
      icon: <IconKey />,
      body: <Lines lines={rowsFromBlock(block, { has_auth: t`已授权`, has_login: t`已登录`, auth_precon: t`授权前置` }, (_, value) => onOff(value as boolean))} />,
      glance: block ? t`授权 ${yesNo(block.has_auth)} · 登录 ${yesNo(block.has_login)}` : NO_DATA,
    };
  },
  power_swap_order: ({ status }) => {
    const block = statusBlock(status, "power_swap_order");
    return {
      icon: <IconPlug />,
      body: <Lines lines={rowsFromBlock(block, { show: t`展示订单` }, (_, value) => onOff(value as boolean))} />,
      glance: !block ? NO_DATA : block.show ? t`有订单展示` : t`无进行中订单`,
      tone: block?.show ? "blue" : "",
    };
  },
  daily_mileage: ({ daily }) => ({
    icon: <IconCar />,
    body: <>
      {daily?.error && <p className="nas-error">{fromServer(daily.error)}</p>}
      <Lines lines={[
        { label: t`今天`, value: daily?.daily_mileage == null ? DASH : `${Math.round(daily.daily_mileage * 10) / 10} km` },
        { label: t`累计`, value: daily?.mileage == null ? DASH : km(daily.mileage) },
        daily?.activate_days != null && { label: t`激活`, value: t`${daily.activate_days} 天` },
      ]} />
    </>,
  }),
  lv_batt: everything(<IconBattery />, "lv_batt_status"),
  device: everything(<IconWifi />, "device_status"),
  charge_order: everything(<IconPlug />, "charge_status_order"),
  remote_operate: everything(<IconWifi />, "remote_operate_status"),
  offcar_power_swap: everything(<IconPlug />, "offcar_power_swap_status"),
  box: everything(<IconCube />, "box_status"),
  frdg: everything(<IconTemp />, "frdg_status"),
};

export function vehicleCard(id: string, input: CardInput): Card {
  const { title = cardLabel("vehicle", id), glance = "", tone = "", ...card } = DRAW[id](input);
  return { ...card, title, glance, tone };
}
