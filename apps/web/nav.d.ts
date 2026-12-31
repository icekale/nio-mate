import type { Level } from "./access.js";

export type ModulePageId = "updates" | "drives" | "geofences" | "energy" | "settings";
export type Section = "companion" | "dispatch" | "details" | "trips" | "timeline" | "places" | "journeys" | "orders" | "stations" | "swaps" | "battery"
  | "stats" | "trends" | "achievements" | "checkin" | "tasks" | "stock" | "sync" | "account" | "visitors" | "app";
export type PageId = "home" | Section | ModulePageId;
export interface NavGroup {
  id: "overview" | "trips" | "energy" | "stats" | "rewards" | "settings";
  label: string;
  pages: PageId[];
}

export const pageLabels: Record<PageId, string>;
export const navGroups: NavGroup[];
export const modulePages: ModulePageId[];
export function groupOf(page: PageId): NavGroup;
export function pageFromHash(hash: string): Exclude<PageId, "account">;

export type Brand = "nio" | "onvo" | "firefly";
export function brandOf(value?: string): Brand;
export interface Seen {
  rewards?: boolean;
  tasks?: boolean;
  level?: Level;
  guarded?: boolean;
  desktop?: boolean;
  /** 正在看老伙伴 */
  companion?: boolean;
}
export function navGroupsFor(seen?: Seen): NavGroup[];
export function pageAllowed(page: PageId, seen?: Seen): boolean;
export function labelOf(page: PageId, level?: Level): string;
