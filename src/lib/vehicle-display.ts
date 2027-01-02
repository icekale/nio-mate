import { t } from "../../apps/web/i18n.js";
import { updateStep } from "../../apps/web/modules/core.js";
import { isRecord, type Block } from "./rvs-normalize";
import type { VehicleStatus } from "./vehicle";

export { degrees, formatChargingPowerKw, tyreReadings, type TyreReading } from "../../apps/web/car-status.js";

/** 一组读数；车没有上报时为 null */
export function statusBlock(status: VehicleStatus, name: string): Block | null {
  const block: unknown = Reflect.get(status, name);
  return isRecord(block) ? block : null;
}

/** 读数照原样写，只把是和否换成文字 */
const plain = (value: unknown) => typeof value === "boolean" ? value ? t`是` : t`否` : String(value);
const number = (block: Block | null | undefined, key: string, otherwise: number) => Number.isFinite(block?.[key]) ? block![key] as number : otherwise;

export const str = (block: Block | null, key: string) => plain(block?.[key] === "" ? "—" : block?.[key] ?? "—");

export const onOff = (value: number | boolean | undefined) => value == null ? "—" : Number(value) >= 1 ? t`开启` : t`关闭‖开关`;

/** 车窗开了百分之几；大于 100 是车不知道 */
export const windowPosLabel = (open: number) => open > 100 ? "—" : open > 0 ? `${Math.round(open)}%` : t`关闭‖门`;

/** 充到多少会停。`lock_soc` 一直有值，锁定打开时才算数 */
export function chargeLimit(soc: object | null | undefined): number | null {
  const { charging_limit, soc_lock_status, lock_soc, max_soc } = (soc ?? {}) as Record<string, number | undefined>;
  return charging_limit ?? (soc_lock_status === 1 ? lock_soc : undefined) ?? max_soc ?? null;
}

/** 编号对应的名称；没见过的编号照写，方便对照 */
const named = (names: string[], other: (value: number) => string) => (value: number) => names[value] ?? other(value);
export const chargerTypeLabel = named([t`无`, t`交流慢充`, t`直流快充`, t`充电桩`], type => t`类型 ${type}`);
export const vehlModeLabel = named([t`未知`, t`舒适`, t`节能`, t`运动`, t`舒适+`], mode => t`模式 ${mode}`);
export const tripShareLabel = named([t`关闭‖开关`, t`开启`, t`进行中`], state => t`状态 ${state}`);
export const maintainStatusLabel = (waiting: number) => waiting >= 1 ? t`有待办` : t`正常`;

/** 对照行驶和锁车停放时的读数得出：行驶时是 0，锁车后是 1；2 很少见，还不清楚 */
export const mirrorLabel = (value: number) => ({ 0: t`已展开`, 1: t`已折叠` })[value] ?? t`状态 ${value}`;

/** 内部版本号 `ET7.G1.F.AO.01_l5ya6u*4.0.0` 里只有最后的 4.0.0 是给人看的 */
const versionName = (version: unknown) => typeof version === "string" ? (version.split("*").at(-1) ?? "").trim().replace(/^v/i, "") : "";

export interface SoftwareState {
  /** 正在用的版本和它之前的版本，不知道时为空 */
  running: string;
  before: string;
  /** 还没有装好的新版本 */
  coming: { version: string; step: string; percent: number | null } | null;
}

/**
 * 车上的软件。蔚来一开始下载就把新版本写成当前版本，装好之前车上仍是 `last_version`。
 */
export function softwareState(fota: Record<string, unknown> | null | undefined): SoftwareState {
  const [current, last] = [versionName(fota?.current_version), versionName(fota?.last_version)];
  const at = number(fota, "fota_status", 0);
  // 安装进度是千分数
  const done = at === 7 ? number(fota, "download_percent", NaN) : at === 4 ? number(fota, "flash_progress", NaN) / 10 : NaN;
  const step = updateStep(at, done);
  if (!step || !last || !current || last === current) return { running: current, before: last === current ? "" : last, coming: null };
  return { running: last, before: "", coming: { version: current, step, percent: Number.isFinite(done) ? Math.max(0, Math.min(100, Math.round(done))) : null } };
}

type Line = { label: string; value: string };

/** 列出写了名称的几项，没有上报的不列；`format` 返回 null 时照原样写 */
export const rowsFromBlock = (block: Block | null, labels: Record<string, string>, format?: (key: string, value: unknown) => string | null): Line[] =>
  Object.entries(labels).filter(([key]) => block?.[key] != null)
    .map(([key, label]) => ({ label, value: format?.(key, block![key]) ?? plain(block![key]) }));

const switchLabel = (v: number) => ({ 0: t`关闭‖开关`, 1: t`开启` })[v] ?? t`状态 ${v}`;

/** 蔚来没有公开这些字段的说明，数值含义不确定的只写“状态 N”“模式 N” */
const FIELDS: Record<string, [label: string, format: (value: number) => string]> = {
  lv_batt_soc_fr: [t`前电瓶电量`, (v) => `${v}%`],
  lv_batt_soc_re: [t`后电瓶电量`, (v) => `${v}%`],
  power_outlet_sts: [t`车内电源插座`, switchLabel],
  fridge_on_off_sts: [t`冰箱开关`, switchLabel],
  fridge_set_temp: [t`设定温度`, (v) => `${v}°C`],
  // 0 的名称由车主对照冰箱页面确认；ES9 共 6 种模式，其余编号还不知道名称
  fridge_mod_sts: [t`冰箱模式`, (v) => ({ 0: t`冷藏` })[v] ?? t`模式 ${v}`],
  // 没有官方说明：见过的采样都是 2，前后的车况是锁车停放，按关闭显示；1 是推断的，还没有见过
  fridge_door_sts: [t`冰箱门`, (v) => ({ 1: t`打开‖门`, 2: t`关闭‖门` })[v] ?? t`状态 ${v}`],
};

/** 列出整组字段；还没有中文名的显示原名 */
export function autoRows(block: Block | null): Line[] {
  const { sample_time: _, ...readings } = block ?? {};
  return Object.entries(readings).map(([key, value]) => {
    const known = Object.hasOwn(FIELDS, key) ? FIELDS[key] : undefined;
    return { label: known?.[0] ?? key, value: known && typeof value === "number" ? known[1](value) : plain(value) };
  });
}
