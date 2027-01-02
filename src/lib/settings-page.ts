import { t } from "../../apps/web/i18n.js";
import { readChoice, skins } from "../../apps/web/skin.js";
import { loadAutoBackup } from "./auto-backup";
import type { EnvConfigResponse } from "./env-config";
import type { FetchLogSnapshot } from "./fetch-log";
import { localFetch } from "./local-api";
import { assistantKey, homeKey } from "./reader";
import { nearTime } from "./vehicle";

/** 「同步与设置」里的一项，也是地址里 #sync/ 后面的那一段 */
export type SettingsPart = "reading" | "alerts" | "backup" | "look" | "home" | "ai" | "tray" | "log" | "more";

export const partLabels: Record<SettingsPart, string> = {
  reading: t`数据读取`, alerts: t`提醒`, backup: t`备份与导出`, look: t`外观与卡片`,
  home: "Home Assistant", ai: t`AI 查询`, tray: t`菜单栏显示`, log: t`运行日志`, more: t`高级`,
};

/** 菜单分三段：常用的、接到别处的、查问题时才用的。`family` 是家庭成员里的管理员：AI 查询的密钥一直有效，只有主人能用 */
export function settingsParts({ mac, family }: { mac: boolean; family: boolean }): SettingsPart[][] {
  return [
    ["reading", "alerts", "backup", "look", ...(mac ? ["tray" as const] : [])],
    ["home", ...(family ? [] : ["ai" as const])],
    ["log", "more"],
  ];
}

export const isPart = (value: string | null | undefined): value is SettingsPart => Boolean(value) && Object.hasOwn(partLabels, value!);

export interface SettingsOwner {
  /** 登录的是家庭成员，不是主人 */
  family: boolean;
  signedIn: boolean;
  /** 正在看的车不再读取：登录已失效，或解除了绑定 */
  stopped: boolean;
  cars: number;
}

export async function fetchSettingsOwner(): Promise<SettingsOwner> {
  const res = await localFetch("/api/session");
  const { access, accounts, session } = await res.json() as {
    access?: { name?: string | null }; accounts?: unknown[]; session?: { result?: string; unbound?: boolean; vehicles?: { paused?: boolean }[] } | null;
  };
  return {
    family: Boolean(access?.name), signedIn: Boolean(session || accounts?.length), stopped: session?.result === "reauth" || Boolean(session?.unbound),
    cars: (session?.vehicles ?? []).filter(car => !car.paused).length,
  };
}

export interface Brief { text: string; bad?: boolean }
type Briefs = Partial<Record<SettingsPart, Brief>>;

/** 手机上每一项右边写的现状。有一项读不到时只是不写，不影响别的 */
export async function readBriefs(owner: SettingsOwner, env: EnvConfigResponse, log: FetchLogSnapshot | null, kinds: readonly string[]): Promise<Briefs> {
  const off = new Set(env.alerts.NIO_ALERT_OFF.split(",").map(kind => kind.trim()));
  const mine = <T,>(ask: () => Promise<T>) => owner.family ? Promise.resolve(null) : ask().catch(() => null);
  const [backup, ai, home] = await Promise.all([mine(loadAutoBackup), mine(assistantKey.load), mine(homeKey.load)]);
  const failed = (log?.logs ?? []).filter((entry, i, all) => entry.level === "error" && all.findIndex(other => other.slot === entry.slot) === i).length;
  const places = backup ? [backup.folder, backup.webdav, backup.s3].flatMap(place => place?.on ? [place] : []) : [];
  const last = Math.max(0, ...places.map(place => place.doneAt));
  return {
    reading: owner.stopped ? { text: t`已停止读取`, bad: true } : { text: t`${owner.cars} 辆车` },
    alerts: { text: t`${kinds.filter(kind => !off.has(kind)).length} 项开着` },
    ...(backup && { backup: places.some(place => place.error) ? { text: t`没有成功`, bad: true }
      : { text: last ? t`${nearTime(last)} 成功` : places.length ? t`等待第一次备份` : t`没有开启` } }),
    look: { text: skins.find(({ id }) => id === readChoice())?.label ?? "" },
    home: { text: home?.on ? t`已接入` : env.mqtt.NIO_MQTT_ENABLED === "1" ? t`MQTT 已开启` : t`没有接入` },
    ...(ai && { ai: { text: ai.on ? t`已开启` : t`没有开启` } }),
    log: failed ? { text: t`${failed} 项失败`, bad: true } : { text: "" },
    more: { text: t`地图、导入、文件位置` },
  };
}
