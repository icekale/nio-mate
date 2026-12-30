import { may } from "../../apps/web/access.js";
import { socText } from "../../apps/web/modules/core.js";
import {
  useEffect,
  useRef,
  useState,
  type KeyboardEvent as ReactKeyboardEvent,
  type PointerEvent as ReactPointerEvent,
  type ReactNode,
} from "react";
import { carPlan } from "../lib/car-plan";
import { workspaceKey } from "../lib/local-api";
import { chargeStateLabel, fmtTime, vehicleStateLabel, type VehicleResponse } from "../lib/vehicle";
import { chargeLimit, formatChargingPowerKw, onOff, windowPosLabel } from "../lib/vehicle-display";
import { formatDurationSec, workStateLabel, type PowerFile } from "../lib/power";
import { localDayKey } from "../lib/date-utils";
import {
  PHOTO_ANGLES,
  PHOTO_SPOTS,
  cutoutWhiteBackground,
  photoUrl,
  useVehiclePhotos,
  type PhotoAngle,
} from "../lib/vehicle-photos";
import { angleAfterHorizontalDrag, orderedPhotoAngles } from "../lib/photo-angle-drag";

type Status = VehicleResponse["data"]["status"];

export type HeroAction = "vehicle" | "change" | "token" | "log" | "settings";

interface Props {
  status: Status;
  rawStatus?: Status;
  /** 车型代号，决定俯视图的比例 */
  model?: string;
  power?: PowerFile | null;
  variant?: "new" | "adjust";
  busy?: "vehicle" | "change" | "all" | null;
  onAction?: (action: HeroAction) => void;
}

const HERO_ACTIONS: Array<{ id: HeroAction; label: string; icon: ReactNode }> = [
  {
    id: "vehicle",
    label: "刷新车辆",
    icon: <path d="M20 12a8 8 0 1 1-2.34-5.66M20 4v5h-5" />,
  },
  { id: "change", label: "刷新换电", icon: <path d="M4 7h13l-3-3M20 17H7l3 3" /> },
  {
    id: "token",
    label: window.nioAccount || workspaceKey ? "我的账号" : "导入与授权",
    icon: (
      <>
        <circle cx="8" cy="15" r="4" />
        <path d="M11 12l9-9M17 6l3 3" />
      </>
    ),
  },
  { id: "log", label: "运行日志", icon: <path d="M5 5h14M5 10h14M5 15h9M5 20h6" /> },
  {
    id: "settings",
    label: "数据同步",
    icon: (
      <>
        <path d="M4 7h10M18 7h2M4 17h4M12 17h8" />
        <circle cx="16" cy="7" r="2" />
        <circle cx="10" cy="17" r="2" />
      </>
    ),
  },
];

interface Spot {
  id: string;
  title: string;
  /** 提示框锚点，SVG 坐标 */
  x: number;
  y: number;
  rows: Array<[string, ReactNode]>;
  tone?: "ok" | "warn" | "idle";
  place?: "above" | "below" | "corner";
}

/** 俯视图车头朝左；上侧是车的右边，下侧是左边 */
const VB_W = 760;
const VB_H = 300;
/** 不画充电桩时把车移到正中 */
const CENTER_SHIFT = 80;
const MIRROR = `matrix(1 0 0 -1 0 ${VB_H})`;

function numOf(block: Record<string, unknown> | undefined, key: string): number | null {
  const v = block?.[key];
  return typeof v === "number" && Number.isFinite(v) ? v : null;
}

function isOpen(value: number | undefined): boolean {
  return value != null && value !== 1;
}

function tyreTone(press: number | null, temp: number | null): Spot["tone"] {
  if (press == null) return "idle";
  if (press < 2.2 || press > 3.4 || (temp != null && temp > 75)) return "warn";
  return "ok";
}

export function VehicleHero({ status: s, rawStatus = s, model, power, variant = "new", busy = null, onAction }: Props) {
  const [active, setActive] = useState<string | null>(null);
  const plan = carPlan(model);
  const adjust = variant === "adjust";
  const photos = useVehiclePhotos();
  const photoAngles = adjust ? PHOTO_ANGLES.filter((a) => photos?.[a.id]) : [];
  const dragAngles = orderedPhotoAngles(photoAngles.map((item) => item.id));
  const [angle, setAngle] = useState<PhotoAngle>("side");
  const [dragging, setDragging] = useState(false);
  const dragStart = useRef<{ pointerId: number; x: number; angle: PhotoAngle } | null>(null);
  const dragged = useRef(false);
  const shownAngle = photoAngles.some((a) => a.id === angle) ? angle : photoAngles[0]?.id;
  const shownVersion = shownAngle ? photos?.[shownAngle] ?? null : null;
  const [cutout, setCutout] = useState<{ key: string; src: string } | null>(null);
  const cutoutKey = shownAngle && shownVersion ? `${shownAngle}:${shownVersion}` : null;

  useEffect(() => {
    if (!shownAngle || !shownVersion || !cutoutKey) return;
    let alive = true;
    cutoutWhiteBackground(photoUrl(shownAngle, shownVersion))
      .then((src) => alive && setCutout({ key: cutoutKey, src }))
      .catch(() => alive && setCutout(null));
    return () => {
      alive = false;
    };
  }, [shownAngle, shownVersion, cutoutKey]);

  const photoSrc = cutout && cutout.key === cutoutKey ? cutout.src : null;
  const photoSpots = shownAngle ? PHOTO_SPOTS[shownAngle] : null;

  const chooseAngle = (next: PhotoAngle) => {
    setAngle(next);
    setActive(null);
  };

  const onPhotoPointerDown = (event: ReactPointerEvent<HTMLDivElement>) => {
    if (!event.isPrimary || dragStart.current) return;
    if (!shownAngle || dragAngles.length < 2 || (event.pointerType === "mouse" && event.button !== 0)) return;
    dragStart.current = { pointerId: event.pointerId, x: event.clientX, angle: shownAngle };
    dragged.current = false;
    event.currentTarget.setPointerCapture(event.pointerId);
    setDragging(true);
  };

  const onPhotoPointerMove = (event: ReactPointerEvent<HTMLDivElement>) => {
    const start = dragStart.current;
    if (!start || start.pointerId !== event.pointerId) return;
    const next = angleAfterHorizontalDrag(dragAngles, start.angle, event.clientX - start.x);
    if (next !== start.angle) dragged.current = true;
    if (next !== shownAngle) chooseAngle(next);
  };

  const finishPhotoDrag = (event: ReactPointerEvent<HTMLDivElement>) => {
    if (dragStart.current?.pointerId !== event.pointerId) return;
    if (event.currentTarget.hasPointerCapture(event.pointerId)) {
      event.currentTarget.releasePointerCapture(event.pointerId);
    }
    dragStart.current = null;
    setDragging(false);
  };

  const onPhotoKeyDown = (event: ReactKeyboardEvent<HTMLDivElement>) => {
    if (event.target !== event.currentTarget || !shownAngle || dragAngles.length < 2) return;
    const direction = event.key === "ArrowLeft" ? -1 : event.key === "ArrowRight" ? 1 : 0;
    if (!direction) return;
    event.preventDefault();
    const index = dragAngles.indexOf(shownAngle);
    const next = dragAngles[Math.max(0, Math.min(dragAngles.length - 1, index + direction))];
    if (next) chooseAngle(next);
  };

  const soc = s.soc_status.soc;
  const socExtra = s.soc_status as unknown as Record<string, number>;
  const locked = s.door_status.vehicle_lock_status === 1;
  const charging = s.soc_status.charge_state === 1;
  const doors = rawStatus.door_status ?? {};
  const lockLabel = doors.vehicle_lock_status == null ? "—" : locked ? "已上锁" : "未上锁";
  const win = s.window_status ?? {};
  const tyre = s.tyre_status as Record<string, unknown> | undefined;
  const light = s.light_status ?? {};
  const spot = power?.spot;
  const plugged = Boolean(spot?.work_state && spot.work_state !== "unplugin");
  const lastService = power?.services?.[0];
  const thisMonth = power?.months?.[localDayKey().slice(0, 7)];

  const tyreSpot = (id: string, title: string, key: string, x: number, y: number): Spot => {
    const press = numOf(tyre, `${key}_wheel_press_bar`);
    const temp = numOf(tyre, `${key}_wheel_temp`);
    return {
      id,
      title,
      x,
      y,
      tone: tyreTone(press, temp),
      rows: [
        ["胎压", press != null ? `${press.toFixed(1)} bar` : "—"],
        ["胎温", temp != null ? `${temp}°C` : "—"],
      ],
    };
  };

  const doorSpot = (id: string, title: string, doorKey: string, winKey: string, x: number, y: number): Spot => {
    const open = isOpen(doors[doorKey]);
    return {
      id,
      title,
      x,
      y,
      tone: open ? "warn" : "ok",
      rows: [
        ["车门", doors[doorKey] == null ? "—" : open ? "开启" : "关闭"],
        ["车窗", win[winKey] == null ? "—" : windowPosLabel(win[winKey])],
      ],
    };
  };

  const hoodOpen = isOpen(doors.engine_hood_ajar_status);
  const tailOpen = isOpen(doors.tailgate_ajar_status);
  const portOpen = isOpen(doors.second_charge_port_ajar_status);
  const headOn = (light.head_light_on ?? 0) >= 1;
  const drlOn = (light.day_ti_runng_li_sts ?? 0) >= 1;
  const parkOn = (light.parking_light_le_on ?? 0) >= 1 || (light.parking_light_ri_on ?? 0) >= 1;

  const spots: Spot[] = [
    tyreSpot("tyre_fl", "左前轮", "front_left", plan.front, 252),
    tyreSpot("tyre_fr", "右前轮", "front_right", plan.front, 48),
    tyreSpot("tyre_rl", "左后轮", "rear_left", plan.rear, 252),
    tyreSpot("tyre_rr", "右后轮", "rear_right", plan.rear, 48),
    doorSpot("door_fl", "左前门", "door_ajar_front_left_status", "win_front_left_posn", plan.cabin(257), 244),
    doorSpot("door_fr", "右前门", "door_ajar_front_right_status", "win_front_right_posn", plan.cabin(257), 56),
    doorSpot("door_rl", "左后门", "door_ajar_rear_left_status", "win_rear_left_posn", plan.cabin(355), 244),
    doorSpot("door_rr", "右后门", "door_ajar_rear_right_status", "win_rear_right_posn", plan.cabin(355), 56),
    {
      id: "hood",
      title: "前备箱",
      x: plan.cabin(125),
      y: 150,
      tone: hoodOpen ? "warn" : "ok",
      rows: [["状态", doors.engine_hood_ajar_status == null ? "—" : hoodOpen ? "开启" : "关闭"]],
    },
    {
      id: "tail",
      title: "尾门",
      x: plan.cabin(515),
      y: 150,
      tone: tailOpen ? "warn" : "ok",
      rows: [["状态", doors.tailgate_ajar_status == null ? "—" : tailOpen ? "开启" : "关闭"]],
    },
    {
      id: "port",
      title: "充电口",
      x: plan.body(474),
      y: 238,
      tone: charging ? "ok" : portOpen ? "warn" : "idle",
      rows: [
        ["充电口", doors.second_charge_port_ajar_status == null ? "—" : portOpen ? "开启" : "关闭"],
        ["充电状态", chargeStateLabel(s.soc_status.charge_state)],
        ["功率", formatChargingPowerKw(socExtra.charging_power)],
        ["充电上限", `${chargeLimit(s.soc_status) ?? "—"}%`],
      ],
    },
    {
      id: "cabin",
      title: "座舱",
      x: 12,
      y: 12,
      place: "corner",
      tone: locked ? "ok" : "warn",
      rows: [
        ["车锁", lockLabel],
        ["车辆", vehicleStateLabel(s.exterior_status.vehicle_state, s.soc_status.charge_state, s.fota_status?.fota_status)],
        ["车内设定", `${s.hvac_status.temperature}°C`],
        ["车外", `${s.hvac_status.outside_temperature}°C`],
        ["空调", s.hvac_status.air_conditioner_on ? "开启" : "关闭"],
        ["天窗", win.sun_roof_posn == null ? "—" : windowPosLabel(win.sun_roof_posn)],
      ],
    },
    {
      id: "lights",
      title: "灯光",
      x: plan.body(72),
      y: 92,
      tone: headOn || drlOn || parkOn ? "ok" : "idle",
      rows: [
        ["大灯", onOff(light.head_light_on)],
        ["日行灯", onOff(light.day_ti_runng_li_sts)],
        ["示宽灯", light.parking_light_le_on == null && light.parking_light_ri_on == null ? "—" : parkOn ? "开启" : "关闭"],
      ],
    },
    {
      id: "charger",
      title: spot?.name ?? "家充桩",
      x: 666,
      y: 128,
      tone: !spot ? "idle" : spot.is_online ? "ok" : "warn",
      rows: spot
        ? [
            ["状态", power?.realtime?.effective_state_desc ?? (spot.is_online ? "在线" : "离线")],
            ["枪", workStateLabel(spot.work_state)],
            [
              "预约",
              spot.reservation_state
                ? `${spot.reservation_starttime?.slice(0, 5) ?? "—"} – ${spot.reservation_endtime?.slice(0, 5) ?? "—"}`
                : "未开启",
            ],
            [
              "上次充电",
              lastService?.start_time
                ? `${fmtTime(lastService.start_time)} · ${lastService.consume_power ?? "—"} kWh · ${formatDurationSec((lastService.charge_duration ?? 0) / 1000)}`
                : "—",
            ],
            [
              "本月",
              thisMonth
                ? `${formatDurationSec(thisMonth.total_charging_duration)} / ${thisMonth.total_charging_times} 次 / ${thisMonth.total_real_charge_kwh.toFixed(1)} kWh`
                : "—",
            ],
          ]
        : [["数据", "在「导入与授权」中导入 HAR"]],
    },
  ];

  const byId = new Map(spots.map((spot) => [spot.id, spot]));
  const current = active ? byId.get(active) : undefined;

  const bind = (id: string) => {
    const spot = byId.get(id)!;
    return {
      role: "button",
      tabIndex: 0,
      "aria-label": spot.title,
      className: `hero-spot tone-${spot.tone ?? "idle"}${active === id ? " active" : ""}`,
      onMouseEnter: () => setActive(id),
      onMouseLeave: () => setActive((prev) => (prev === id ? null : prev)),
      onFocus: () => setActive(id),
      onBlur: () => setActive((prev) => (prev === id ? null : prev)),
      onClick: () => setActive(id),
    } as const;
  };

  const doorsAllClosed = spots
    .filter((spot) => spot.id.startsWith("door_") || spot.id === "hood" || spot.id === "tail")
    .every((spot) => spot.tone !== "warn");
  const windowsAllClosed = ["win_front_left_posn", "win_front_right_posn", "win_rear_left_posn", "win_rear_right_posn"].every(
    (key) => (win[key] ?? 0) <= 0,
  );
  const tyreWarn = spots.some((spot) => spot.id.startsWith("tyre_") && spot.tone === "warn");
  const summary = [
    !["front_left", "front_right", "rear_left", "rear_right"].every(side =>
      doors["door_ajar_" + side + "_status"] != null && win["win_" + side + "_posn"] != null
    ) ? "门窗数据不全" : doorsAllClosed && windowsAllClosed ? "车门车窗全关" : doorsAllClosed ? "车窗未关" : "车门未关",
    tyreWarn ? "胎压需注意" : spots.filter(item => item.id.startsWith("tyre_") && item.tone === "ok").length === 4 ? "胎压正常" : null,
    spot
      ? `家充桩${power?.realtime?.effective_state_desc ?? (spot.is_online ? "在线" : "离线")}${
          spot.reservation_state && spot.reservation_starttime ? `（预约 ${spot.reservation_starttime.slice(0, 5)}）` : ""
        }`
      : null,
  ]
    .filter(Boolean)
    .join(" · ");

  const showCharger = Boolean(spot) || charging;
  const carShift = showCharger ? 0 : CENTER_SHIFT;
  const usePhoto = Boolean(photoSrc && photoSpots);
  const hasSelectedPhoto = Boolean(shownAngle && shownVersion && photoSpots);
  const tipAnchor = (() => {
    if (!current || current.place === "corner") return null;
    if (usePhoto) {
      const pos = photoSpots?.[current.id];
      if (!pos) return null;
      return { left: pos[0], top: pos[1] };
    }
    const x = current.x + (current.id === "charger" ? 0 : carShift);
    return { left: (x / VB_W) * 100, top: (current.y / VB_H) * 100 };
  })();

  const wheel = (id: string, x: number, left: boolean) => (
    <g {...bind(id)}>
      <g transform={left ? MIRROR : undefined}>
        <rect className="hero-tyre" x={x - 36} y={44} width={72} height={24} rx={8} />
        <path className="hero-tread" d={`M ${x - 28} 48.5 H ${x + 28}`} />
      </g>
      {byId.get(id)?.tone === "warn" && <text className="hero-note" x={x} y={left ? 274 : 36} textAnchor="middle">{byId.get(id)?.rows[0][1]}</text>}
    </g>
  );

  /** 一扇门连同它的车窗。开着的门绕前铰链转出来，开着的窗涂成琥珀色 */
  const door = (id: string, name: string, key: string, front: boolean, left: boolean) => {
    const open = isOpen(doors[`door_ajar_${key}_status`]);
    const position = win[`win_${key}_posn`] ?? 0;
    const windowOpen = position > 0 && position <= 100;
    const x = plan.cabin;
    const hinge = x(front ? 208 : 312);
    const reach = x(front ? 307 : 398) - hinge - 8;
    const skin = front
      ? "M 208 55.5 L 307 56 L 307 66 L 221 70 Q 210 66 208 55.5 Z"
      : "M 312 56 L 398 54 Q 405 61 399 67.5 L 312 66 Z";
    const glass = front ? "M 223 73 L 307 69 L 307 82 Q 284 83 264 89 Z" : "M 312 69 L 398 70 L 398 83 Q 354 81 312 82 Z";
    const mirror = front && <path className="hero-mirror" d={plan.cabinPath("M 224 57 L 217 43 Q 215 36 222 36 L 233 37 Q 238 38 237 43 L 234 57 Z")} />;
    const note = open ? `${name}门开着` : windowOpen ? `${name}窗 ${windowPosLabel(position)}` : "";
    const y = open ? (front ? 13 : 23) : 41;
    return (
      <g {...bind(id)}>
        <g transform={left ? MIRROR : undefined}>
          <path d={plan.cabinPath(front ? "M 206 53 L 309 53 L 309 85 L 206 85 Z" : "M 310 53 L 402 53 L 402 85 L 310 85 Z")} fill="transparent" />
          {!open && mirror}
          <path className={`hero-door${open ? " open" : ""}`} d={plan.cabinPath(skin)} />
          <path className={`hero-window${windowOpen ? " open" : ""}`} d={plan.cabinPath(glass)} />
          {!open && <path className="hero-handle" d={plan.cabinPath(front ? "M 287 60.5 L 299 60.5" : "M 380 60 L 391 60")} />}
          {open && (
            <g transform={`rotate(-28 ${hinge} 58)`}>
              {mirror}
              <path className="hero-leaf" d={`M ${hinge} 52.5 H ${hinge + reach - 8} Q ${hinge + reach} 57.5 ${hinge + reach - 8} 62.5 H ${hinge} Q ${hinge - 4} 57.5 ${hinge} 52.5 Z`} />
            </g>
          )}
        </g>
        {note && (
          <text className="hero-note" x={open ? hinge + reach - 1 : x(front ? 282 : 355)} y={left ? VB_H - y + 10 : y} textAnchor={open ? "start" : "middle"}>
            {note}
          </text>
        )}
      </g>
    );
  };

  return (
    <section className={`vehicle-hero${adjust ? " vehicle-hero-adjust" : ""}`}>
      <div className="vehicle-hero-stats">
        <div className="vehicle-hero-soc">
          <span className="vehicle-hero-soc-num">{socText(soc)}</span>
          <span className="vehicle-hero-soc-unit">%</span>
        </div>
        <div className="vehicle-hero-range">
          <span>
            <strong>{s.soc_status.remaining_range}</strong> km 标准
          </span>
          <span>
            <strong>{s.soc_status.remaining_actual_range}</strong> km 实际
          </span>
        </div>
        <div className="vehicle-hero-bar" aria-hidden="true">
          <div className="vehicle-hero-bar-fill" style={{ width: `${Math.max(0, Math.min(100, soc))}%` }} />
        </div>
        <div className="vehicle-hero-chips">
          <span className={`hero-chip ${locked ? "ok" : "warn"}`}>{lockLabel}</span>
          <span className="hero-chip">{vehicleStateLabel(s.exterior_status.vehicle_state, s.soc_status.charge_state, s.fota_status?.fota_status)}</span>
          <span className={`hero-chip ${charging ? "ok" : ""}`}>{chargeStateLabel(s.soc_status.charge_state)}</span>
        </div>
        <div className="vehicle-hero-temps">
          <div>
            <span className="vehicle-hero-temp-num">{s.hvac_status.temperature}°</span>
            <span className="muted">车内设定</span>
          </div>
          <div>
            <span className="vehicle-hero-temp-num">{s.hvac_status.outside_temperature}°</span>
            <span className="muted">车外</span>
          </div>
        </div>
        <p className="muted vehicle-hero-hint">选择图中部件查看详情</p>
      </div>

      <div className="vehicle-hero-stage">
        {photoAngles.length > 1 && (
          <div className="hero-angles" role="tablist" aria-label="照片角度">
            {photoAngles.map((a) => (
              <button
                key={a.id}
                type="button"
                role="tab"
                aria-selected={a.id === shownAngle}
                className={a.id === shownAngle ? "active" : ""}
                onClick={() => chooseAngle(a.id)}
              >
                {a.label}
              </button>
            ))}
          </div>
        )}
        <div
          className={`hero-canvas${hasSelectedPhoto ? " photo" : ""}${dragging ? " dragging" : ""}`}
          role={hasSelectedPhoto && dragAngles.length > 1 ? "group" : undefined}
          aria-label={hasSelectedPhoto && dragAngles.length > 1 ? "车辆照片，可左右拖动或使用方向键切换角度" : undefined}
          tabIndex={hasSelectedPhoto && dragAngles.length > 1 ? 0 : undefined}
          onPointerDown={hasSelectedPhoto ? onPhotoPointerDown : undefined}
          onPointerMove={hasSelectedPhoto ? onPhotoPointerMove : undefined}
          onPointerUp={hasSelectedPhoto ? finishPhotoDrag : undefined}
          onPointerCancel={hasSelectedPhoto ? finishPhotoDrag : undefined}
          onLostPointerCapture={hasSelectedPhoto ? finishPhotoDrag : undefined}
          onKeyDown={hasSelectedPhoto ? onPhotoKeyDown : undefined}
          onClickCapture={
            hasSelectedPhoto
              ? (event) => {
                  if (!dragged.current) return;
                  event.preventDefault();
                  event.stopPropagation();
                  dragged.current = false;
                }
              : undefined
          }
        >
        {usePhoto ? (
          <div className="hero-photo">
            <img src={photoSrc!} alt="车辆照片" draggable={false} />
            {Object.entries(photoSpots!).map(([id, [x, y]]) =>
              byId.has(id) ? (
                <span key={id} {...bind(id)} className={`${bind(id).className} hero-dot`} style={{ left: `${x}%`, top: `${y}%` }} />
              ) : null,
            )}
            {dragAngles.length > 1 && <span className="hero-drag-hint">左右拖动切换角度</span>}
          </div>
        ) : (
        <svg viewBox={`0 0 ${VB_W} ${VB_H}`} className="vehicle-hero-svg" aria-label="车况示意图">
          <defs>
            <linearGradient id="hero-paint" x1="0" y1="0" x2="0" y2="1">
              <stop offset="0" stopColor="var(--hero-paint-edge)" />
              <stop offset="0.13" stopColor="var(--hero-paint)" />
              <stop offset="0.5" stopColor="var(--hero-paint-top)" />
              <stop offset="0.87" stopColor="var(--hero-paint)" />
              <stop offset="1" stopColor="var(--hero-paint-edge)" />
            </linearGradient>
            <linearGradient id="hero-glass" x1="0" y1="0" x2="1" y2="1">
              <stop offset="0" stopColor="var(--hero-glass-light)" />
              <stop offset="1" stopColor="var(--hero-glass)" />
            </linearGradient>
            <radialGradient id="hero-shadow">
              <stop offset="0.6" stopColor="var(--hero-shadow)" />
              <stop offset="1" stopColor="var(--hero-shadow)" stopOpacity="0" />
            </radialGradient>
            <linearGradient id="hero-beam" x1="1" y1="0" x2="0" y2="0">
              <stop offset="0" stopColor="#fcd34d" stopOpacity="0.55" />
              <stop offset="1" stopColor="#fcd34d" stopOpacity="0" />
            </linearGradient>
          </defs>

          {showCharger && (
            <g {...bind("charger")}>
              <rect className="hero-charger" x={640} y={84} width={52} height={96} rx={13} />
              <rect className="hero-charger-face" x={647} y={91} width={38} height={58} rx={8} />
              <path className="hero-charger-bolt" d="M 668 104 L 658 122 H 665 L 663 136 L 674 117 H 667 Z" />
              <path className={`hero-charger-led${charging || spot?.is_online ? " on" : ""}`} d="M 656 164 H 676" />
            </g>
          )}
          {(charging || plugged) && (
            <path className={`hero-cable${charging ? " live" : ""}`} d={`M 666 180 C 666 268 ${plan.body(474) + 86} 296 ${plan.body(474) + 28} 280 C ${plan.body(474) + 10} 275 ${plan.body(474)} 264 ${plan.body(474)} 246`} />
          )}

          <g transform={`translate(${carShift} 0)`}>
            <ellipse cx={302} cy={158} rx={plan.length / 2 + 36} ry={128} fill="url(#hero-shadow)" />
            {headOn && [false, true].map((left) => (
              <path key={String(left)} d={plan.bodyPath("M 74 78 L 6 44 L 6 118 L 66 104 Z")} fill="url(#hero-beam)" transform={left ? MIRROR : undefined} />
            ))}

            {wheel("tyre_fr", plan.front, false)}
            {wheel("tyre_rr", plan.rear, false)}
            {wheel("tyre_fl", plan.front, true)}
            {wheel("tyre_rl", plan.rear, true)}

            <path
              className="hero-body"
              d={plan.bodyPath("M 60 150 C 60 118 62 97 70 83 C 79 66 97 57 122 54 C 136 52 152 52 168 53 C 202 55 236 56 270 56 C 320 56 370 55 405 53 C 425 52 450 52 470 54 C 502 57 522 66 531 85 C 538 101 540 124 540 150 C 540 176 538 199 531 215 C 522 234 502 243 470 246 C 450 248 425 248 405 247 C 370 245 320 244 270 244 C 236 244 202 245 168 247 C 152 248 136 248 122 246 C 97 243 79 234 70 217 C 62 203 60 182 60 150 Z")}
            />

            <g {...bind("hood")}>
              <path className={`hero-panel${hoodOpen ? " open" : ""}`} d={plan.cabinPath("M 74 110 Q 82 82 122 76 L 201 82 Q 169 150 201 218 L 122 224 Q 82 218 74 190 Q 69 150 74 110 Z")} />
              <path className="hero-crease" d={plan.cabinPath("M 88 124 Q 130 108 180 106 M 88 176 Q 130 192 180 194")} />
              {hoodOpen && <text className="hero-note" x={plan.cabin(126)} y={154} textAnchor="middle">前备箱开着</text>}
            </g>
            <g {...bind("tail")}>
              <path className={`hero-panel${tailOpen ? " open" : ""}`} d={plan.cabinPath("M 496 84 Q 518 88 525 104 Q 531 150 525 196 Q 518 212 496 216 Q 507 150 496 84 Z")} />
              <path className="hero-glass" d={plan.cabinPath("M 454 97 L 489 84 Q 500 150 489 216 L 454 203 Q 461 150 454 97 Z")} />
              {tailOpen && <text className="hero-note" x={300 + plan.length / 2 + 9} y={154}>尾门开着</text>}
            </g>

            <path className="hero-glass" d={plan.cabinPath("M 212 76 Q 175 150 212 224 L 260 208 Q 247 150 260 92 Z")} />
            <path className="hero-glass" d={plan.cabinPath("M 403 70 Q 427 73 443 88 Q 424 85 403 83.5 Z")} />
            <path className="hero-glass" d={plan.cabinPath("M 403 70 Q 427 73 443 88 Q 424 85 403 83.5 Z")} transform={MIRROR} />

            <g {...bind("cabin")}>
              <path className="hero-roof" d={plan.cabinPath("M 262 92 Q 300 84 350 84 Q 412 84 447 94 Q 454 150 447 206 Q 412 216 350 216 Q 300 216 262 208 Q 249 150 262 92 Z")} />
              <path className="hero-glass" d={plan.cabinPath("M 274 102 Q 310 95 350 95 Q 402 95 433 103 Q 438 150 433 197 Q 402 205 350 205 Q 310 205 274 198 Q 264 150 274 102 Z")} />
              <rect className="hero-lidar" x={plan.cabin(252)} y={138} width={9} height={24} rx={4} />
              <g className={`hero-lock${doors.vehicle_lock_status == null || locked ? "" : " open"}`} transform={`translate(${plan.cabin(353) - 351} 0)`}>
                {doors.vehicle_lock_status != null && (
                  <path d={locked ? "M 344 133 V 127 a 7 7 0 0 1 14 0 V 133" : "M 344 133 V 125 a 7 7 0 0 1 13.4 -2.8"} />
                )}
                {doors.vehicle_lock_status != null && <rect x={340} y={133} width={22} height={16} rx={4} />}
                <text x={351} y={170} textAnchor="middle">{lockLabel}</text>
              </g>
            </g>

            {door("door_fr", "右前", "front_right", true, false)}
            {door("door_rr", "右后", "rear_right", false, false)}
            {door("door_fl", "左前", "front_left", true, true)}
            {door("door_rl", "左后", "rear_left", false, true)}

            <path className="hero-taillight" d={plan.bodyPath("M 531 92 Q 536 118 536 150 Q 536 182 531 208")} />
            <g {...bind("lights")}>
              <path className={`hero-light${headOn || drlOn ? " on" : ""}`} d={plan.bodyPath("M 74 84 Q 84 69 106 63 M 74 216 Q 84 231 106 237")} />
              <path className="hero-light-hit" d={plan.bodyPath("M 70 90 Q 82 67 108 61 M 70 210 Q 82 233 108 239")} />
            </g>
            <g {...bind("port")}>
              <circle className={`hero-port${charging ? " live" : portOpen ? " open" : ""}`} cx={plan.body(474)} cy={236} r={6} />
              <circle cx={plan.body(474)} cy={236} r={14} fill="transparent" />
              {portOpen && !charging && !plugged && <text className="hero-note" x={plan.body(486)} y={266}>充电口开着</text>}
            </g>
          </g>
        </svg>
        )}

        {current && (current.place === "corner" || tipAnchor) && (
          <div
            className={`hero-tip ${
              !tipAnchor
                ? "corner"
                : `${tipAnchor.top > 50 ? "above" : "below"}${tipAnchor.left > 70 ? " end" : ""}`
            }`}
            style={tipAnchor ? { left: `${tipAnchor.left}%`, top: `${tipAnchor.top}%` } : undefined}
            role="status"
          >
            <p className="hero-tip-title">{current.title}</p>
            {current.rows.map(([label, value]) => (
              <div key={label} className="hero-tip-row">
                <span>{label}</span>
                <span>{value}</span>
              </div>
            ))}
          </div>
        )}
        </div>
        {adjust && <div className="hero-summary">{summary}</div>}
        {adjust && onAction && (
          <div className="hero-actions">
            {HERO_ACTIONS.filter(action => may(action.id === "vehicle" || action.id === "change" ? "operate" : "admin")).filter(action => action.id !== "vehicle" || (!window.nioAccount && !workspaceKey)).map((action) => (
              <button
                key={action.id}
                type="button"
                className={`hero-action${action.id === "vehicle" ? " primary" : ""}`}
                disabled={(action.id === "vehicle" || action.id === "change") && busy !== null}
                onClick={() => onAction(action.id)}
              >
                <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth={1.9} strokeLinecap="round" strokeLinejoin="round">
                  {action.icon}
                </svg>
                {busy === action.id ? "…" : action.label}
              </button>
            ))}
          </div>
        )}
      </div>
    </section>
  );
}
