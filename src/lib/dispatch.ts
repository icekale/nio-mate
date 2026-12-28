import type { CarStanding, DispatchSettings } from "../../apps/web/dispatch.js";

export { chargePlan, dueBelow, planTones, standingText } from "../../apps/web/dispatch.js";
export type { CarStanding, DispatchSettings, PlanRow } from "../../apps/web/dispatch.js";

const HOUR = 3600_000;

export interface Dispatch { settings: DispatchSettings; cars: CarStanding[] }

export const parkedLong = (car: CarStanding, settings: DispatchSettings, now: number) =>
  car.parkedSince !== null && now - car.parkedSince >= settings.longParkDays * 24 * HOUR;

export const lowVoltageLow = (car: CarStanding, settings: DispatchSettings) =>
  [car.lowVoltage?.front, car.lowVoltage?.rear].some(value => value != null && value < settings.lowVoltageSoc);
