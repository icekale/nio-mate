import type { TrayCarReading, TrayDashboardCar } from "../../src/lib/tray-panel";

export interface DispatchSettings {
  /** 家里能同时充几辆；0 表示没有家充，null 表示还没设置 */
  homeChargers: number | null;
  /** 电量低于多少该充；null 时用默认值 */
  chargeBelow: number | null;
  longParkDays: number;
  lowVoltageSoc: number;
}

export interface CarStanding {
  id: string;
  parkedSince: number | null;
  /** 没看到它停下，实际停得更久 */
  atLeast: boolean;
  place: string | null;
  idleSoc: number;
  lowVoltage: { front: number | null; rear: number | null; at: number } | null;
}

export interface PlanRow {
  id: string;
  name: string;
  soc: number | null;
  /** 实际续航 */
  km: number | null;
  tag: "先充" | "接着充" | "该补能" | "不急" | "充电中" | "行驶中" | "不排序";
  reason: string;
}

export const planTones: Partial<Record<PlanRow["tag"], "now" | "next" | "charging">>;
export function dueBelow(settings: DispatchSettings): number;
export function chargePlan(cars: TrayDashboardCar[], readings: TrayCarReading[], settings: DispatchSettings): PlanRow[];
export function standingText(car: CarStanding, now: number): string;
