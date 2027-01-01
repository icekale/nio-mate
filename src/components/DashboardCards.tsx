import { t } from "../../apps/web/i18n.js";
import { say } from "../lib/say";
import { may } from "../../apps/web/access.js";
import type { Brand } from "../../apps/web/nav.js";
import { chargeEnd, socText } from "../../apps/web/modules/core.js";
import { memo, useEffect, useState, type ReactNode } from "react";
import {
  AddressPill,
  DashCard,
  RowItem,
  StatusPill,
} from "./ui";
import {
  IconBattery,
  IconCar,
  IconCube,
  IconDoor,
  IconGps,
  IconKey,
  IconLight,
  IconLock,
  IconModes,
  IconPlug,
  IconSeat,
  IconTemp,
  IconTyre,
  IconWifi,
  IconWindow,
  IconWrench,
} from "./icons";
import {
  batteryPackLabel,
  chargeStateLabel,
  fmtTime,
  extractVehicleStatus,
  formatVehicleId,
  fullChargeRangeKm,
  isValidGps,
  heatLevelLabel,
  mapsUrl,
  modeActive,
  vehicleStateLabel,
  type VehicleResponse,
} from "../lib/vehicle";
import {
  autoRows,
  chargeLimit,
  chargerTypeLabel,
  degrees,
  formatChargingPowerKw,
  maintainStatusLabel,
  mirrorLabel,
  onOff,
  rowsFromBlock,
  softwareState,
  statusBlock,
  str,
  tripShareLabel,
  tyreReadings,
  vehlModeLabel,
  windowPosLabel,
} from "../lib/vehicle-display";
import { VEHICLE_CARDS, cardLabel, toggleCardVisibility } from "../lib/card-layout";
import type { CheckinData } from "../lib/checkin";
import { getCardRvsPayload, isCardEmpty } from "../lib/card-rvs-data";
import { carWarnings } from "../lib/vehicle-issues";
import { stockStatusTone, type StockWatchState } from "../lib/stock-watch";
import { placeLabel, tripTimeMs, type DailyFile, type JourneyFile } from "../lib/trip";
import { formatDurationSec, NIO_SITE_CERT, NIO_SITE_CERT_NOT_AFTER, workStateLabel, type PowerFile } from "../lib/power";
import { localDayKey } from "../lib/date-utils";
import { useCardLayout } from "../hooks/useCardLayout";
import { SortableCardGrid, type CardControls } from "./SortableCardGrid";
import { CardRvsModal } from "./CardRvsModal";
import type { UiLook } from "../lib/ui-look";

interface Props {
  data: VehicleResponse;
  address: string | null;
  checkin?: CheckinData | null;
  journey?: JourneyFile | null;
  daily?: DailyFile | null;
  stockWatch?: StockWatchState | null;
  stockWatchLoading?: boolean;
  onRefreshStockWatch?: (targetId?: string) => void;
  power?: PowerFile | null;
  look?: UiLook;
  pollPills?: string[];
  brand?: Brand;
  model?: string;
}

type Tone = "" | "blue" | "warm" | "hot";
type BoardTab = "all" | "car" | "charge" | "swap" | "system";

const BIG_CARDS: Record<string, { tab: BoardTab; tone: Tone }> = {
  battery: { tab: "car", tone: "blue" },
  daily_mileage: { tab: "car", tone: "" },
  recent_journey: { tab: "car", tone: "" },
  home_charger: { tab: "charge", tone: "warm" },
};

const SMALL_SECTIONS: Array<{ tab: Exclude<BoardTab, "all">; title: string; ids: string[] }> = [
  {
    tab: "car",
    title: t`车况`,
    ids: [
      "doors_visual",
      "window",
      "tyre",
      "light",
      "temperature",
      "modes",
      "warnings",
      "seat_heat",
      "exterior_detail",
      "key",
      "vehicle_info",
      "frdg",
      "box",
      "special",
      "nearby_car",
      "trip_share",
    ],
  },
  { tab: "charge", title: t`充电`, ids: ["charging", "charge_order", "lv_batt"] },
  { tab: "swap", title: t`换电与券`, ids: ["power_swap_order", "offcar_power_swap", "stock_swap", "stock_drive"] },
  { tab: "system", title: t`系统`, ids: ["software_gps", "connection", "maintain", "remote_operate", "device"] },
];

const BOARD_TABS: Array<{ id: BoardTab; label: string }> = [
  { id: "all", label: t`全部` },
  { id: "car", label: t`车况` },
  { id: "charge", label: t`充电` },
  { id: "swap", label: t`换电与券` },
  { id: "system", label: t`系统` },
];

const NO_CONTROLS: CardControls = { dragHandleProps: {}, dragListeners: {}, isDragging: false };

function cardIcon(id: string): ReactNode {
  switch (id) {
    case "battery":
    case "lv_batt":
      return <IconBattery />;
    case "doors_visual":
      return <IconDoor />;
    case "window":
      return <IconWindow />;
    case "tyre":
      return <IconTyre />;
    case "light":
      return <IconLight />;
    case "temperature":
    case "frdg":
      return <IconTemp />;
    case "modes":
      return <IconModes />;
    case "seat_heat":
      return <IconSeat />;
    case "key":
    case "nearby_car":
      return <IconKey />;
    case "connection":
    case "device":
    case "remote_operate":
      return <IconWifi />;
    case "maintain":
    case "special":
    case "warnings":
      return <IconWrench />;
    case "software_gps":
    case "box":
    case "stock_swap":
    case "stock_drive":
      return <IconCube />;
    case "recent_journey":
      return <IconGps />;
    case "charging":
    case "charge_order":
    case "home_charger":
    case "power_swap_order":
    case "offcar_power_swap":
      return <IconPlug />;
    default:
      return <IconCar />;
  }
}


function doorOpen(status?: number): boolean | null {
  return status == null ? null : status !== 1;
}

function EmptyHint() {
  return <p className="muted card-empty-hint">{t`暂无数据`}</p>;
}

function BlockRows({ rows }: { rows: Array<{ label: string; value: ReactNode }> }) {
  if (rows.length === 0) return <EmptyHint />;
  return (
    <>
      {rows.map((row) => (
        <RowItem key={row.label} label={row.label} value={row.value} />
      ))}
    </>
  );
}

export const DashboardCards = memo(function DashboardCards({
  data,
  address,
  checkin,
  journey,
  daily,
  stockWatch,
  stockWatchLoading = false,
  onRefreshStockWatch,
  power,
  look = "new",
  pollPills = [],
  brand = "nio",
  model,
}: Props) {
  const monthKeyNow = localDayKey().slice(0, 7);
  const [layout, updateLayout] = useCardLayout("vehicle", VEHICLE_CARDS);
  const [rvsModal, setRvsModal] = useState<{ title: string; payload: Record<string, unknown> } | null>(null);
  const [certOpen, setCertOpen] = useState(false);
  const [boardTab, setBoardTab] = useState<BoardTab>("all");
  const [expanded, setExpanded] = useState<string | null>(null);
  const [showEmpty, setShowEmpty] = useState(false);
  const [justHidden, setJustHidden] = useState<string | null>(null);

  useEffect(() => {
    if (!expanded) return;
    const onKey = (event: KeyboardEvent) => {
      if (event.key === "Escape") setExpanded(null);
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [expanded]);
  const s = extractVehicleStatus(data);
  if (!s) {
    return (
      <section className="panel muted">
        <p>{t`车辆数据不完整，请刷新或检查 API 配置。`}</p>
      </section>
    );
  }
  const soc = s.soc_status.soc;
  const raw = data.data.status;
  const locked = raw.door_status?.vehicle_lock_status === 1;
  const lockLabel = raw.door_status?.vehicle_lock_status == null ? "—" : locked ? t`已上锁` : t`未上锁`;
  const blocks: Record<string, unknown> = {
    modes: raw.offcar_mode_status, seat_heat: raw.heating_status, maintain: raw.maintain_status,
    temperature: raw.hvac_status, exterior_detail: raw.exterior_status, light: raw.light_status,
    tyre: raw.tyre_status, window: raw.window_status, doors_visual: raw.door_status,
  };
  const unavailable = (id: string) => id in blocks && !blocks[id];
  const isEmpty = (id: string) => isCardEmpty(data, id, { daily, journey, power });
  // 这台设备没有权限看的卡片，不说成没有数据。读不到库存，就是没有蔚来账号或账号没有分享
  const withheld = [...(may("all") ? [] : ["daily_mileage", "recent_journey", "home_charger"]), ...(stockWatch ? [] : ["stock_swap", "stock_drive"])];
  const socExtra = s.soc_status as Record<string, number | boolean>;
  const hvacExtra = s.hvac_status as Record<string, number | boolean>;
  const heatExtra = s.heating_status as Record<string, number>;
  const extExtra = s.exterior_status as Record<string, number>;
  const defenderWarnCount = s.offcar_mode_status.defender_mode_warn_count ?? 0;

  const visualDoors = [
    { label: t`左前`, open: doorOpen(raw.door_status?.door_ajar_front_left_status) },
    { label: t`右前`, open: doorOpen(raw.door_status?.door_ajar_front_right_status) },
    { label: t`左后`, open: doorOpen(raw.door_status?.door_ajar_rear_left_status) },
    { label: t`右后`, open: doorOpen(raw.door_status?.door_ajar_rear_right_status) },
    { label: t`前备箱`, open: doorOpen(raw.door_status?.engine_hood_ajar_status) },
    { label: t`尾门`, open: doorOpen(raw.door_status?.tailgate_ajar_status) },
    { label: t`充电口`, open: doorOpen(raw.door_status?.second_charge_port_ajar_status) },
  ];

  const openCount = visualDoors.filter((d) => d.open).length;
  const closedCount = visualDoors.filter(d => d.open === false).length;

  const modes = [
    { label: t`宠物模式`, on: modeActive(s.offcar_mode_status.pet_mode) },
    { label: t`离车不下电`, on: modeActive(s.offcar_mode_status.power_hold_mode) },
    { label: t`露营模式`, on: modeActive(s.offcar_mode_status.camping_mode) },
    { label: t`守卫模式`, on: s.offcar_mode_status.defender_mode >= 2 },
    { label: t`远程查看`, on: modeActive(s.offcar_mode_status.remote_video) },
    { label: t`儿童遗留检测`, on: modeActive(s.offcar_mode_status.cpd_mode) },
  ];

  const heatItems = [
    { label: t`方向盘`, value: heatLevelLabel(s.heating_status.steer_wheel_heat_sts) },
    { label: t`前排左右`, value: heatLevelLabel(Math.max(s.heating_status.seat_heat_frnt_le_sts, s.heating_status.seat_heat_frnt_ri_sts)) },
    { label: t`后排左右`, value: heatLevelLabel(Math.max(s.heating_status.seat_heat_re_le_sts, s.heating_status.seat_heat_re_ri_sts)) },
    {
      label: t`三排左右`,
      value: heatLevelLabel(Math.max(heatExtra.seat_heat_thrd_le_sts ?? 0, heatExtra.seat_heat_thrd_ri_sts ?? 0)),
    },
    {
      label: t`通风（全部）`,
      value: heatLevelLabel(
        Math.max(
          s.heating_status.seat_vent_frnt_le_sts,
          s.heating_status.seat_vent_frnt_ri_sts,
          s.heating_status.seat_vent_re_le_sts,
          s.heating_status.seat_vent_re_ri_sts,
        ),
      ),
    },
    { label: t`电池预热`, value: onOff(heatExtra.hv_batt_pre_sts) },
    { label: t`电池保温`, value: onOff(heatExtra.btry_warm_up_sts) },
  ];

  const stateLabel = vehicleStateLabel(s.exterior_status.vehicle_state, s.soc_status.charge_state, s.fota_status?.fota_status);
  const vehicleReady = stateLabel === t`已驻车`;
  const software = softwareState(s.fota_status as unknown as Record<string, unknown>);
  const fullRange = fullChargeRangeKm(s.soc_status.remaining_range, soc);
  const fullRangeLabel = fullRange != null ? batteryPackLabel(fullRange, brand, model) : "";

  const hideCard = (id: string) => {
    updateLayout(toggleCardVisibility(layout, id));
    setJustHidden(id);
  };
  const showRvs = (id: string) => {
    const payload = getCardRvsPayload(data, id, checkin);
    setRvsModal({
      title: cardLabel(VEHICLE_CARDS, id),
      payload,
    });
  };

  const renderStockCard = (
    targetId: "swap" | "drive",
    title: string,
    chrome: {
      dragHandleProps: CardControls["dragHandleProps"];
      dragListeners: CardControls["dragListeners"];
      onHide: () => void;
    },
  ) => {
    const item = stockWatch?.items.find((entry) => entry.id === targetId);
    const tone = stockStatusTone(item?.status ?? "unknown");
    return (
      <DashCard
        icon={<IconCube />}
        title={title}
        badge={
          <StatusPill tone={item ? tone : "neutral"}>
            {stockWatchLoading ? t`检查中…` : item?.label ?? t`尚未检查`}
          </StatusPill>
        }
        {...chrome}
      >
        {item?.goodsName && <RowItem label={t`商品`} value={item.goodsName} />}
        <RowItem label={t`状态`} value={stockWatchLoading ? t`检查中…` : item?.label ?? t`尚未检查`} />
        {item?.detectedText && <RowItem label={t`检测文本`} value={item.detectedText} />}
        {item?.evidence && <RowItem label={t`判断依据`} value={item.evidence} />}
        <RowItem label={t`上次检查`} value={item?.at ? fmtTime(item.at) : "—"} />
        {item?.error && <p className="nas-error stock-watch-error">{item.error}</p>}
        <div className="stock-watch-actions">
          <button
            type="button"
            className="btn secondary needs-operate"
            disabled={stockWatchLoading}
            onClick={() => onRefreshStockWatch?.(targetId)}
          >
            {stockWatchLoading ? t`检查中…` : t`立即检查`}
          </button>
          {item?.url && (
            <a className="btn ghost" href={item.url} target="_blank" rel="noreferrer">{t`打开商品页`}</a>
          )}
        </div>
      </DashCard>
    );
  };

  const renderCard = (id: string, controls: CardControls) => {
    const chrome = {
      dragHandleProps: controls.dragHandleProps,
      dragListeners: controls.dragListeners,
      onHide: () => hideCard(id),
      ...(id === "stock_swap" ||
      id === "stock_drive" ||
      id === "daily_mileage" ||
      id === "recent_journey" ||
      id === "home_charger"
        ? {}
        : { onShowRvs: () => showRvs(id) }),
    };

    if (unavailable(id)) {
      return <DashCard icon={cardIcon(id)} title={cardLabel(VEHICLE_CARDS, id)} {...chrome}><EmptyHint /></DashCard>;
    }
    switch (id) {
      case "home_charger": {
        const spot = power?.spot;
        const realtime = power?.realtime;
        const lastService = power?.services?.[0];
        const thisMonth = power?.months?.[monthKeyNow];
        return (
          <DashCard
            icon={<IconPlug />}
            title={spot?.name ?? t`家充桩`}
            badge={
              spot ? (
                <StatusPill tone={spot.is_online ? "success" : "warning"}>
                  {realtime?.effective_state_desc ?? (spot.is_online ? t`在线` : t`离线`)}
                </StatusPill>
              ) : undefined
            }
            {...chrome}
          >
            {!spot && (
              <p className="muted card-empty-hint">{t`在「导入与授权」中选择包含加电页面的 HAR 文件`}</p>
            )}
            {spot && (
              <BlockRows
                rows={[
                  { label: t`型号`, value: [spot.model, spot.resource_type === "DCPowerCharger" ? t`直流` : null].filter(Boolean).join(" · ") || "—" },
                  { label: t`枪状态`, value: workStateLabel(spot.work_state) },
                  { label: t`联网`, value: spot.is_online ? (spot.mobile_network_state ? t`在线 · 4G` : t`在线`) : t`离线` },
                  {
                    label: t`预约充电`,
                    value: spot.reservation_state
                      ? `${spot.reservation_starttime?.slice(0, 5) ?? "—"} – ${spot.reservation_endtime?.slice(0, 5) ?? "—"}`
                      : t`未开启`,
                  },
                  {
                    label: t`上次充电`,
                    value: lastService?.start_time
                      ? `${fmtTime(lastService.start_time)} · ${lastService.consume_power ?? "—"} kWh · ${formatDurationSec((lastService.charge_duration ?? 0) / 1000)}`
                      : "—",
                  },
                  {
                    label: t`本月`,
                    value: thisMonth
                      ? t`${thisMonth.total_charging_times} 次 · ${thisMonth.total_real_charge_kwh.toFixed(1)} kWh`
                      : "—",
                  },
                  { label: t`固件`, value: spot.software_version ?? "—" },
                  {
                    label: t`站点证书`,
                    value: (
                      <button type="button" className="row-link" onClick={() => setCertOpen(true)}>{t`至 ${NIO_SITE_CERT_NOT_AFTER}`}</button>
                    ),
                  },
                ]}
              />
            )}
            {power?.capturedAt && (
              <p className="muted card-foot-note">{t`数据来自抓包 · ${fmtTime(power.capturedAt)}`}</p>
            )}
          </DashCard>
        );
      }

      case "battery":
        return (
          <DashCard
            icon={<IconBattery />}
            title={t`电池`}
            badge={<StatusPill tone="neutral">{chargeStateLabel(s.soc_status.charge_state)}</StatusPill>}
            {...chrome}
          >
            <div className="battery-row">
              <div className="battery-track">
                <div className="battery-fill" style={{ width: `${soc}%` }} />
              </div>
              <span className="battery-pct">{socText(soc)}%</span>
            </div>
            <RowItem label={t`CLTC 续航`} value={`${s.soc_status.remaining_range} km`} />
            <RowItem label={t`实估续航`} value={`${s.soc_status.remaining_actual_range} km`} />
            <RowItem label={t`总里程`} value={`${s.exterior_status.mileage.toLocaleString()} km`} />
            <RowItem
              label={t`满电续航`}
              value={
                fullRange != null ? (
                  <>
                    {fullRange} km{fullRangeLabel && <span className="battery-pack-hint"> {fullRangeLabel}</span>}
                  </>
                ) : (
                  "—"
                )
              }
            />
            <RowItem label={t`充电上限`} value={`${chargeLimit(raw.soc_status) ?? "—"}%`} />
          </DashCard>
        );

      case "charging":
        return (
          <DashCard icon={<IconPlug />} title={t`充电详情`} {...chrome}>
            <BlockRows
              rows={[
                { label: t`充电状态`, value: chargeStateLabel(s.soc_status.charge_state) },
                {
                  label: t`充电类型`,
                  value:
                    s.soc_status.charge_state === 0
                      ? t`未在充电`
                      : chargerTypeLabel(Number(socExtra.charger_type ?? 0)),
                },
                { label: t`预计充满`, value: chargeEnd(s.soc_status.charge_state === 1, s.soc_status.estimate_charge_time, s.soc_status.sample_time) || "—" },
                { label: t`充电功率`, value: formatChargingPowerKw(socExtra.charging_power as number | undefined) },
                { label: t`充电电流`, value: `${socExtra.charging_current ?? 0} A` },
                { label: t`充电电压`, value: `${socExtra.charging_voltage ?? 0} V` },
                { label: t`充电上限`, value: `${chargeLimit(raw.soc_status) ?? "—"}%` },
                { label: t`V2L 放电`, value: onOff(socExtra.v2l_status ?? 0) },
                { label: t`换电模式`, value: onOff(socExtra.pwr_swap_mod_sts ?? 0) },
                { label: t`智能充电`, value: onOff(socExtra.smt_chrg ?? 0) },
              ]}
            />
          </DashCard>
        );

      case "doors_visual":
        return (
          <DashCard
            icon={<IconDoor />}
            title={t`车门`}
            badge={
              <StatusPill tone={locked ? "dark" : "warning"}>
                <span className="pill-with-icon">
                  <IconLock /> {lockLabel}
                </span>
              </StatusPill>
            }
            headerExtra={<span className="door-summary">{t`${openCount} 开启 · ${closedCount} 关闭`}</span>}
            {...chrome}
          >
            <div className="door-grid">
              {visualDoors.map((d) => (
                <div
                  key={d.label}
                  className={`door-cell ${d.open == null ? "" : d.open ? "door-cell-open" : "door-cell-closed"}`}
                  title={d.open == null ? t`暂无数据` : d.open ? t`开启‖门` : t`关闭‖门`}
                >
                  {d.label}{d.open == null && " —"}
                </div>
              ))}
            </div>
            <div className="door-legend">
              <span className="door-legend-item door-legend-closed">{t`关闭‖门`}</span>
              <span className="door-legend-item door-legend-open">{t`开启‖门`}</span>
            </div>
            <RowItem label={t`钥匙感应距离`} value={str(s.door_status as Record<string, unknown>, "peps_entry_distance")} />
          </DashCard>
        );

      case "doors_toggle":
        return null;

      case "window": {
        const win = statusBlock(s, "window_status") ?? (s.window_status as Record<string, unknown>);
        const winRows = rowsFromBlock(win, {
          win_front_left_posn: t`左前窗`,
          win_front_right_posn: t`右前窗`,
          win_rear_left_posn: t`左后窗`,
          win_rear_right_posn: t`右后窗`,
          sun_roof_posn: t`天窗`,
          mirr_frnt_le_sts: t`左后视镜`,
          mirr_frnt_ri_sts: t`右后视镜`,
        }, (key, v) => {
          if (typeof v !== "number") return null;
          return key.startsWith("mirr_") ? mirrorLabel(v) : windowPosLabel(v);
        });
        return (
          <DashCard icon={<IconWindow />} title={t`车窗`} {...chrome}>
            <BlockRows rows={winRows} />
          </DashCard>
        );
      }

      case "tyre": {
        const tyres = tyreReadings(statusBlock(s, "tyre_status"));
        return (
          <DashCard icon={<IconTyre />} title={t`轮胎`} {...chrome}>
            {tyres.every((tyre) => tyre.press === null) ? (
              <EmptyHint />
            ) : (
              <div className="tyre-grid">
                {tyres.map((tyre) => (
                  <div key={tyre.label} className="tyre-cell">
                    <span className="tyre-cell-label">{tyre.label}</span>
                    <span className="tyre-cell-press">{tyre.press === null ? "—" : `${tyre.press.toFixed(1)} bar`}</span>
                    <span className="tyre-cell-temp">{degrees(tyre.temp, "°C")}</span>
                  </div>
                ))}
              </div>
            )}
          </DashCard>
        );
      }

      case "software_gps":
        return (
          <DashCard
            icon={<IconCube />}
            title={t`软件版本`}
            badge={software.coming && <StatusPill tone="warning">{software.coming.step}</StatusPill>}
            {...chrome}
          >
            <RowItem label={t`当前版本`} value={software.running || "—"} />
            {software.coming && <RowItem label={t`新版本`} value={software.coming.version} />}
            {software.before && <RowItem label={t`上一版本`} value={software.before} />}
            <RowItem label={software.coming ? t`新版本零件号` : t`零件号`} value={s.fota_status.current_part_no || "—"} />
            {software.coming?.percent != null && (
              <div className="fota-progress">
                <div className="fota-progress-track" role="progressbar" aria-label={software.coming.step} aria-valuenow={software.coming.percent} aria-valuemin={0} aria-valuemax={100}>
                  <div className="fota-progress-bar" style={{ width: `${software.coming.percent}%` }} />
                </div>
              </div>
            )}
            {may("all") && <div className="card-section-divider">
              <IconGps />
              <span>{t`GPS 位置`}</span>
            </div>}
            {!may("all") ? null : isValidGps(s.position_status.latitude, s.position_status.longitude) ? (
              <>
                <RowItem label={t`经度`} value={s.position_status.longitude.toFixed(4)} />
                <RowItem label={t`纬度`} value={s.position_status.latitude.toFixed(4)} />
                <AddressPill href={mapsUrl(s.position_status.latitude, s.position_status.longitude)}>
                  {address ?? `${s.position_status.latitude.toFixed(2)}°N, ${s.position_status.longitude.toFixed(2)}°E`}
                </AddressPill>
              </>
            ) : (
              <RowItem label={t`位置`} value={t`这次返回没有 GPS`} />
            )}
          </DashCard>
        );

      case "modes":
        return (
          <DashCard icon={<IconModes />} title={t`特殊模式`} {...chrome}>
            {modes.map((mode) => (
              <RowItem key={mode.label} label={mode.label} value={mode.on ? t`开启` : t`关闭‖开关`} />
            ))}
            {defenderWarnCount > 0 && (
              <RowItem
                label={t`守卫告警`}
                value={<span className="text-danger">{t`${defenderWarnCount} 次`}</span>}
              />
            )}
          </DashCard>
        );

      case "warnings": {
        const warnings = carWarnings(data) ?? [];
        return (
          <DashCard icon={<IconWrench />} title={t`车辆报警`} {...chrome}>
            {warnings.length ? warnings.map((text) => <RowItem key={text} label={text} value={<span className="text-danger">{t`报警中`}</span>} />)
              : <RowItem label={t`当前`} value={t`没有报警`} />}
          </DashCard>
        );
      }

      case "vehicle_info":
        return (
          <DashCard icon={<IconCar />} title={t`车辆信息`} {...chrome}>
            <RowItem label={t`总里程`} value={`${s.exterior_status.mileage.toLocaleString()} km`} />
            <RowItem label={t`车辆 ID`} value={formatVehicleId(s.vehicle_id)} />
            <RowItem
              label={t`车辆状态`}
              value={<span className={vehicleReady ? "text-success" : ""}>{stateLabel}</span>}
            />
          </DashCard>
        );

      case "exterior_detail":
        return (
          <DashCard icon={<IconCar />} title={t`行驶 / 泊车`} {...chrome}>
            <BlockRows
              rows={rowsFromBlock(extExtra as Record<string, unknown>, {
                vehl_mode: t`驾驶模式`,
                remote_park_mode: t`遥控泊车`,
                prkg_actv_feature: t`泊车功能`,
                psap_hmi_status: t`换电泊车 HMI`,
                comf_ena: t`舒适启用`,
              }, (key, v) => {
                if (key === "vehl_mode" && typeof v === "number") return vehlModeLabel(v);
                if (typeof v === "number") return onOff(v);
                return null;
              })}
            />
          </DashCard>
        );

      case "seat_heat":
        return (
          <DashCard icon={<IconSeat />} title={t`座椅加热`} {...chrome}>
            {heatItems.map((item) => (
              <RowItem key={item.label} label={item.label} value={item.value} />
            ))}
          </DashCard>
        );

      case "connection":
        return (
          <DashCard icon={<IconWifi />} title={t`连接状态`} {...chrome}>
            {brand === "nio" && stockWatch && (checkin ? (
              <>
                <RowItem
                  label={t`今日签到`}
                  value={
                    <StatusPill tone={checkin.checked_in ? "success" : "neutral"}>
                      {checkin.checked_in ? t`已签到` : t`未签到`}
                    </StatusPill>
                  }
                />
                <RowItem label={t`连续签到`} value={t`${checkin.continuous_days} 天`} />
              </>
            ) : (
              <RowItem label={t`今日签到`} value={<span className="muted">{t`暂无数据，请刷新车辆`}</span>} />
            ))}
            {raw.connection_status && <>
            <RowItem
              label={t`车辆在线`}
              value={<StatusPill tone="neutral">{s.connection_status.connected ? t`是` : t`否`}</StatusPill>}
            />
            <RowItem
              label={t`CDC 连接`}
              value={<StatusPill tone="neutral">{s.connection_status.cdc_connected ? t`是` : t`否`}</StatusPill>}
            />
            <RowItem
              label={t`ADC 连接`}
              value={<StatusPill tone="neutral">{s.connection_status.adc_connected ? t`是` : t`否`}</StatusPill>}
            />
            <RowItem label={t`连接更新`} value={fmtTime(s.connection_status.update_time)} />
            </>}
            <RowItem label={t`车况采样`} value={fmtTime(s.soc_status.sample_time)} />
          </DashCard>
        );

      case "temperature":
        return (
          <DashCard icon={<IconTemp />} title={t`温度 / 空调`} {...chrome}>
            <RowItem label={t`车内`} value={degrees(s.hvac_status.temperature, "°C")} />
            <RowItem label={t`车外`} value={degrees(s.hvac_status.outside_temperature, "°C")} />
            <RowItem label={t`空调`} value={s.hvac_status.air_conditioner_on ? t`开启` : t`关闭‖开关`} />
            <BlockRows
              rows={rowsFromBlock(hvacExtra as Record<string, unknown>, {
                cbn_ovr_ht_sts: t`座舱过热监测`,
                cbn_ovr_ht_act_sts: t`过热动作`,
                ccu_max_defrst_sts: t`最大除霜`,
                ccu_acmax_lamp_req: t`AC 最大`,
                ccu_heatg_max_lamp_req: t`暖风最大`,
                rem_sens_climate_set_sts: t`远程气候`,
                cbn_hi_t_dry_sts: t`高温干燥`,
              }, (_, v) => (typeof v === "number" ? onOff(v) : null))}
            />
          </DashCard>
        );

      case "maintain": {
        const list = s.maintain_status.current_maintenance_list ?? [];
        return (
          <DashCard
            icon={<IconWrench />}
            title={t`维保`}
            badge={<StatusPill tone={s.maintain_status.maintain_status >= 1 ? "warning" : "success"}>{maintainStatusLabel(s.maintain_status.maintain_status)}</StatusPill>}
            {...chrome}
          >
            {list.length === 0 ? (
              <RowItem label={t`待办`} value={s.maintain_status.maintain_status >= 1 ? t`有，车辆没有写明是哪项` : t`没有`} />
            ) : (
              list.map((item) => (
                <RowItem key={item.code} label={item.name} value={item.code} />
              ))
            )}
          </DashCard>
        );
      }

      case "light":
        return (
          <DashCard icon={<IconLight />} title={t`灯光`} {...chrome}>
            <BlockRows
              rows={rowsFromBlock(statusBlock(s, "light_status"), {
                head_light_on: t`大灯`,
                parking_light_le_on: t`左示宽灯`,
                parking_light_ri_on: t`右示宽灯`,
                day_ti_runng_li_sts: t`日行灯`,
              }, (_, v) => onOff(v as number))}
            />
          </DashCard>
        );

      case "key":
        return (
          <DashCard icon={<IconKey />} title={t`钥匙`} {...chrome}>
            <BlockRows
              rows={rowsFromBlock(statusBlock(s, "key_status"), {
                approach_door_unlock_on_off: t`近车自动解锁`,
                int_hndl_touch_ena_set: t`门把手感应`,
              }, (_, v) => onOff(v as number))}
            />
          </DashCard>
        );

      case "special":
        return (
          <DashCard icon={<IconWrench />} title={t`特殊状态`} {...chrome}>
            <BlockRows
              rows={rowsFromBlock(statusBlock(s, "special_status"), {
                repaired: t`维修标记`,
                repair_sample_time: t`维修采样时间`,
              }, (key, v) => (key.endsWith("_time") && typeof v === "number" ? fmtTime(v) : onOff(v as number)))}
            />
          </DashCard>
        );

      case "trip_share":
        return (
          <DashCard icon={<IconCar />} title={t`行程分享`} {...chrome}>
            <BlockRows
              rows={rowsFromBlock(statusBlock(s, "trip_share_status"), {
                status: t`分享状态`,
              }, (_, v) => (typeof v === "number" ? tripShareLabel(v) : String(v)))}
            />
          </DashCard>
        );

      case "nearby_car":
        return (
          <DashCard icon={<IconKey />} title={t`近车控制`} {...chrome}>
            <BlockRows
              rows={rowsFromBlock(statusBlock(s, "nearby_car_ctrl"), {
                has_auth: t`已授权`,
                has_login: t`已登录`,
                auth_precon: t`授权前置`,
              }, (_, v) => onOff(v as boolean))}
            />
          </DashCard>
        );

      case "power_swap_order":
        return (
          <DashCard icon={<IconPlug />} title={t`换电订单`} {...chrome}>
            <BlockRows
              rows={rowsFromBlock(statusBlock(s, "power_swap_order"), {
                show: t`展示订单`,
              }, (_, v) => onOff(v as boolean))}
            />
          </DashCard>
        );

      case "lv_batt":
        return (
          <DashCard icon={<IconBattery />} title={t`低压电瓶`} {...chrome}>
            <BlockRows rows={autoRows(statusBlock(s, "lv_batt_status"))} />
          </DashCard>
        );

      case "device":
        return (
          <DashCard icon={<IconWifi />} title={t`设备状态`} {...chrome}>
            <BlockRows rows={autoRows(statusBlock(s, "device_status"))} />
          </DashCard>
        );

      case "charge_order":
        return (
          <DashCard icon={<IconPlug />} title={t`充电订单`} {...chrome}>
            <BlockRows rows={autoRows(statusBlock(s, "charge_status_order"))} />
          </DashCard>
        );

      case "remote_operate":
        return (
          <DashCard icon={<IconWifi />} title={t`远程操作`} {...chrome}>
            <BlockRows rows={autoRows(statusBlock(s, "remote_operate_status"))} />
          </DashCard>
        );

      case "offcar_power_swap":
        return (
          <DashCard icon={<IconPlug />} title={t`离车换电`} {...chrome}>
            <BlockRows rows={autoRows(statusBlock(s, "offcar_power_swap_status"))} />
          </DashCard>
        );

      case "box":
        return (
          <DashCard icon={<IconCube />} title={t`储物箱`} {...chrome}>
            <BlockRows rows={autoRows(statusBlock(s, "box_status"))} />
          </DashCard>
        );

      case "frdg":
        return (
          <DashCard icon={<IconTemp />} title={t`冰箱`} {...chrome}>
            <BlockRows rows={autoRows(statusBlock(s, "frdg_status"))} />
          </DashCard>
        );

      case "daily_mileage":
        return (
          <DashCard icon={<IconCar />} title={t`当日里程`} {...chrome}>
            {daily?.error && <p className="nas-error">{daily.error}</p>}
            <BlockRows
              rows={[
                {
                  label: t`今天`,
                  value: daily?.daily_mileage != null ? `${Math.round(daily.daily_mileage * 10) / 10} km` : "—",
                },
                { label: t`累计`, value: daily?.mileage != null ? `${daily.mileage.toLocaleString()} km` : "—" },
                ...(daily?.activate_days != null ? [{ label: t`激活`, value: t`${daily.activate_days} 天` }] : []),
              ]}
            />
          </DashCard>
        );

      case "recent_journey": {
        const trip = journey?.journey;
        const start = tripTimeMs(trip?.start_time);
        const end = tripTimeMs(trip?.end_time);
        return (
          <DashCard
            icon={<IconGps />}
            title={t`最近行程`}
            badge={
              journey?.month ? <StatusPill tone="neutral">{t`${journey.month} 月报`}</StatusPill> : undefined
            }
            {...chrome}
          >
            {journey?.error && <p className="nas-error">{journey.error}</p>}
            {!trip && !journey?.error && <EmptyHint />}
            {trip && (
              <BlockRows
                rows={[
                  {
                    label: t`时间`,
                    value: start && end ? `${fmtTime(start)} – ${fmtTime(end)}` : "—",
                  },
                  {
                    label: t`用时`,
                    value: trip.journey_duration_by_minutes != null ? t`${trip.journey_duration_by_minutes} 分钟` : "—",
                  },
                  {
                    label: t`里程`,
                    value: trip.trip_odometer != null ? `${trip.trip_odometer} km` : "—",
                  },
                  {
                    label: t`速度`,
                    value:
                      trip.avg_speed != null
                        ? t`均 ${trip.avg_speed.toFixed(1)}${trip.max_speed != null ? t` · 最高 ${trip.max_speed}` : ""} km/h`
                        : "—",
                  },
                  ...(trip.rapid_acceleration != null || trip.rapid_deceleration != null || trip.rapid_swerve != null ? [{
                    label: t`急加速 / 减速 / 转弯`,
                    value: `${trip.rapid_acceleration ?? 0} / ${trip.rapid_deceleration ?? 0} / ${trip.rapid_swerve ?? 0}`,
                  }] : []),
                  { label: t`起点`, value: placeLabel(trip.start_location) },
                  { label: t`终点`, value: placeLabel(trip.end_location) },
                ]}
              />
            )}
          </DashCard>
        );
      }

      case "stock_swap":
        return renderStockCard("swap", t`换电券提醒`, chrome);
      case "stock_drive":
        return renderStockCard("drive", t`驾享券提醒`, chrome);

      default:
        return null;
    }
  };

  const smallSummary = (id: string): { text: string; tone: Tone } => {
    if (unavailable(id)) return { text: t`暂无数据`, tone: "" };
    switch (id) {
      case "doors_visual":
        if (openCount === 0 && closedCount !== visualDoors.length) return { text: lockLabel, tone: "" };
        if (openCount > 0) return { text: t`${openCount} 处开启 · ${lockLabel}`, tone: "hot" };
        return { text: t`全部关闭 · ${lockLabel}`, tone: locked ? "" : "hot" };
      case "window": {
        const w = (s.window_status ?? {}) as Record<string, number>;
        const open = ["win_front_left_posn", "win_front_right_posn", "win_rear_left_posn", "win_rear_right_posn"].filter(
          (key) => (w[key] ?? 0) > 0,
        ).length;
        const roof = (w.sun_roof_posn ?? 0) > 0;
        if (open || roof) return { text: [open ? t`${open} 扇窗开着` : null, roof ? t`天窗开着` : null].filter(Boolean).join(" · "), tone: "warm" };
        return { text: t`全部关闭`, tone: "" };
      }
      case "tyre": {
        const tyres = tyreReadings(statusBlock(s, "tyre_status"));
        if (tyres.every((tyre) => tyre.press === null)) return { text: t`暂无数据`, tone: "" };
        return { text: `${tyres.map((tyre) => tyre.press?.toFixed(1) ?? "—").join(" / ")} bar`, tone: tyres.some((tyre) => tyre.warn) ? "hot" : "" };
      }
      case "light": {
        const l = statusBlock(s, "light_status");
        const on = [
          (l?.head_light_on as number) >= 1 ? t`大灯` : null,
          (l?.day_ti_runng_li_sts as number) >= 1 ? t`日行灯` : null,
          (l?.parking_light_le_on as number) >= 1 || (l?.parking_light_ri_on as number) >= 1 ? t`示宽灯` : null,
        ].filter(Boolean);
        return on.length ? { text: t`${on.join(t`、`)}开着`, tone: "warm" } : { text: t`全部关闭`, tone: "" };
      }
      case "temperature":
        return {
          text: t`车内 ${degrees(s.hvac_status.temperature)} · 车外 ${degrees(s.hvac_status.outside_temperature)}${s.hvac_status.air_conditioner_on ? t` · 空调开` : ""}`,
          tone: s.hvac_status.air_conditioner_on ? "warm" : "",
        };
      case "modes": {
        const on = modes.filter((m) => m.on).map((m) => m.label);
        if (defenderWarnCount > 0) return { text: t`守卫告警 ${defenderWarnCount} 次`, tone: "hot" };
        return on.length ? { text: on.join(" · "), tone: "warm" } : { text: t`全部关闭`, tone: "" };
      }
      case "warnings": {
        const warnings = carWarnings(data) ?? [];
        return { text: warnings.join(" · ") || t`没有报警`, tone: warnings.length ? "hot" : "" };
      }
      case "seat_heat": {
        const on = heatItems.filter((item) => item.value !== t`关闭‖开关` && item.value !== "—").map((item) => `${item.label} ${item.value}`);
        return on.length ? { text: on.slice(0, 2).join(" · "), tone: "warm" } : { text: t`全部关闭`, tone: "" };
      }
      case "exterior_detail":
        return { text: typeof extExtra.vehl_mode === "number" ? vehlModeLabel(extExtra.vehl_mode) : "—", tone: "" };
      case "key": {
        const k = statusBlock(s, "key_status");
        return { text: t`近车解锁 ${onOff(k?.approach_door_unlock_on_off as number)}`, tone: "" };
      }
      case "vehicle_info":
        return {
          text: `${s.exterior_status.mileage.toLocaleString()} km · ${stateLabel}`,
          tone: "",
        };
      case "charging":
        return {
          text: t`${chargeStateLabel(s.soc_status.charge_state)} · 充到 ${chargeLimit(raw.soc_status) ?? "—"}%`,
          tone: s.soc_status.charge_state === 1 ? "blue" : "",
        };
      case "software_gps":
        if (!software.running) return { text: t`暂无版本`, tone: "" };
        return software.coming
          ? { text: `${software.running} · ${software.coming.version} ${software.coming.step}`, tone: "blue" }
          : { text: software.running, tone: "" };
      case "connection":
        if (!raw.connection_status) return { text: t`暂无数据`, tone: "" };
        return {
          text: `${s.connection_status.connected ? t`在线` : t`离线`}${checkin && brand === "nio" ? t` · 连签 ${checkin.continuous_days} 天` : ""}`,
          tone: s.connection_status.connected ? "" : "hot",
        };
      case "maintain":
        return {
          text: maintainStatusLabel(s.maintain_status.maintain_status),
          tone: s.maintain_status.maintain_status >= 1 ? "hot" : "",
        };
      case "stock_swap":
      case "stock_drive": {
        const item = stockWatch?.items.find((entry) => entry.id === (id === "stock_swap" ? "swap" : "drive"));
        const tone = stockStatusTone(item?.status ?? "unknown");
        return {
          text: stockWatchLoading ? t`检查中…` : item?.label ?? t`尚未检查`,
          tone: tone === "success" ? "warm" : tone === "warning" ? "hot" : "",
        };
      }
      case "trip_share": {
        const v = statusBlock(s, "trip_share_status")?.status;
        return { text: typeof v === "number" ? tripShareLabel(v) : t`暂无数据`, tone: v === 2 ? "blue" : "" };
      }
      case "nearby_car": {
        const b = statusBlock(s, "nearby_car_ctrl");
        if (!b) return { text: t`暂无数据`, tone: "" };
        return { text: t`授权 ${b.has_auth ? t`是` : t`否`} · 登录 ${b.has_login ? t`是` : t`否`}`, tone: "" };
      }
      case "special": {
        const b = statusBlock(s, "special_status");
        if (!b) return { text: t`暂无数据`, tone: "" };
        return { text: b.repaired ? t`有维修标记` : t`无维修标记`, tone: b.repaired ? "warm" : "" };
      }
      case "power_swap_order": {
        const b = statusBlock(s, "power_swap_order");
        return { text: b ? (b.show ? t`有订单展示` : t`无进行中订单`) : t`暂无数据`, tone: b?.show ? "blue" : "" };
      }
      case "frdg":
      case "box":
      case "lv_batt":
      case "device":
      case "charge_order":
      case "remote_operate":
      case "offcar_power_swap": {
        const key =
          {
            frdg: "frdg_status",
            box: "box_status",
            lv_batt: "lv_batt_status",
            device: "device_status",
            charge_order: "charge_status_order",
            remote_operate: "remote_operate_status",
            offcar_power_swap: "offcar_power_swap_status",
          }[id] ?? id;
        const rows = autoRows(statusBlock(s, key));
        return { text: rows.length ? t`${rows.length} 项数据 · 点开查看` : t`暂无数据`, tone: "" };
      }
      default:
        return { text: "", tone: "" };
    }
  };

  const emptyIds = layout.order.filter((id) => !layout.hidden.includes(id) && !withheld.includes(id) && isEmpty(id));
  const emptyNote = emptyIds.length > 0 && (
    <p className="empty-cards">
      <span>{t`${emptyIds.length} 张卡片没有数据${showEmpty ? "" : t`，已收起：${emptyIds.map((id) => cardLabel(VEHICLE_CARDS, id)).join(t`、`)}`}`}</span>
      <button type="button" className="btn ghost" onClick={() => setShowEmpty(!showEmpty)}>{showEmpty ? t`收起` : t`显示`}</button>
    </p>
  );
  // 刚隐藏的可以马上放回来，以后在设置里恢复；家庭成员没有那一页，隐藏也只在这次打开时有效
  const hiddenNote = justHidden && layout.hidden.includes(justHidden) && (
    <p className="empty-cards" role="status">
      <span>{say`已隐藏「${cardLabel(VEHICLE_CARDS, justHidden)}」${may("admin") && t`，以后可以在「设置 → 同步与设置 → 外观与卡片」里恢复`}`}</span>
      <button type="button" className="btn ghost" onClick={() => updateLayout(toggleCardVisibility(layout, justHidden))}>{t`撤销`}</button>
    </p>
  );
  if (look === "adjust") {
    const visible = new Set(layout.order.filter((id) => !layout.hidden.includes(id) && !withheld.includes(id) && (showEmpty || !isEmpty(id))));
    const bigIds = layout.order.filter((id) => visible.has(id) && BIG_CARDS[id]);
    const sections = SMALL_SECTIONS.map((section) => ({
      ...section,
      items: layout.order
        .filter((id) => visible.has(id) && section.ids.includes(id))
        .map((id) => ({ id, ...smallSummary(id) })),
    }));
    const hotCount = (tab: BoardTab) =>
      sections.filter((sec) => tab === "all" || sec.tab === tab).reduce((n, sec) => n + sec.items.filter((i) => i.tone === "hot").length, 0);
    const total = bigIds.length + sections.reduce((n, sec) => n + sec.items.length, 0);
    const shownBig = bigIds.filter((id) => boardTab === "all" || BIG_CARDS[id].tab === boardTab);
    const shownSections = sections.filter((sec) => sec.items.length > 0 && (boardTab === "all" || sec.tab === boardTab));

    return (
      <div className="adjust-board">
        <div className="adjust-toolbar">
          {BOARD_TABS.map((tab) => {
            const hot = tab.id === "all" ? 0 : hotCount(tab.id);
            return (
              <button
                key={tab.id}
                type="button"
                className={`adjust-tab${boardTab === tab.id ? " active" : ""}`}
                onClick={() => setBoardTab(tab.id)}
              >
                {tab.label}
                {hot > 0 && <i>{hot}</i>}
              </button>
            );
          })}
          <span className="adjust-spacer" />
          <span className="adjust-meta">{say`共 ${<b>{total}</b>} 项${hotCount("all") > 0 && <>{say` · ${<b className="adjust-hot-text">{hotCount("all")}</b>} 项需注意`}</>}`}</span>
          {pollPills.map((pill) => (
            <span key={pill} className="adjust-mini">
              {pill}
            </span>
          ))}
        </div>

        {shownBig.length > 0 && (
          <>
            <p className="adjust-section">{t`重点`}</p>
            <div className="adjust-bigs">
              {shownBig.map((id) => (
                <div key={id} className={`adjust-big ${BIG_CARDS[id].tone}`} data-card={id}>
                  {renderCard(id, NO_CONTROLS)}
                </div>
              ))}
            </div>
          </>
        )}

        {shownSections.map((sec) => (
          <div key={sec.tab}>
            <p className="adjust-section">{sec.title}</p>
            <div className="adjust-smalls">
              {sec.items.map((item) => (
                <button
                  key={item.id}
                  type="button"
                  className={`adjust-small ${item.tone}`}
                  onClick={() => setExpanded(item.id)}
                  title={t`点开看详情`}
                >
                  <span className="adjust-ic">{cardIcon(item.id)}</span>
                  <span className="adjust-txt">
                    <span className="adjust-t">{cardLabel(VEHICLE_CARDS, item.id)}</span>
                    <span className="adjust-s">{item.text || t`点开看详情`}</span>
                  </span>
                </button>
              ))}
            </div>
          </div>
        ))}

        {hiddenNote}
        {emptyNote}
        {expanded && (
          <div className="adjust-overlay" role="dialog" aria-modal="true" onClick={() => setExpanded(null)}>
            <div className="adjust-detail" onClick={(event) => event.stopPropagation()}>
              <button type="button" className="adjust-close" onClick={() => setExpanded(null)} aria-label={t`关闭`}>
                ×
              </button>
              {renderCard(expanded, NO_CONTROLS)}
            </div>
          </div>
        )}
        {rvsModal && <CardRvsModal title={rvsModal.title} payload={rvsModal.payload} onClose={() => setRvsModal(null)} />}
        {certOpen && (
          <CardRvsModal title={t`站点证书`} kind={t`证书信息`} payload={NIO_SITE_CERT} onClose={() => setCertOpen(false)} />
        )}
      </div>
    );
  }

  return (
    <>
      <SortableCardGrid layout={layout} collapsed={showEmpty ? withheld : [...withheld, ...emptyIds]} onLayoutChange={updateLayout}>
        {renderCard}
      </SortableCardGrid>
      {hiddenNote}
      {emptyNote}
      {rvsModal && (
        <CardRvsModal
          title={rvsModal.title}
          payload={rvsModal.payload}
          onClose={() => setRvsModal(null)}
        />
      )}
      {certOpen && (
        <CardRvsModal
          title={t`站点证书`}
          kind={t`证书信息`}
          payload={NIO_SITE_CERT}
          onClose={() => setCertOpen(false)}
        />
      )}
    </>
  );
});
