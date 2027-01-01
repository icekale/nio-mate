import type { Level } from "./access.js";

export type ModulePageId = "updates" | "drives" | "geofences" | "energy" | "settings";
export type Section = "companion" | "dispatch" | "details" | "trips" | "timeline" | "places" | "journeys" | "camping" | "orders" | "stations" | "swaps" | "battery"
  | "stats" | "trends" | "achievements" | "checkin" | "tasks" | "stock" | "sync" | "account" | "app";
/** `details` 是概览页里展开的「全部车况」，不是单独的页面 */
export type PageId = "home" | Exclude<Section, "details"> | ModulePageId;
export interface NavGroup {
  id: "overview" | "trips" | "energy" | "stats" | "rewards" | "settings";
  label: string;
  pages: PageId[];
}

export const pageLabels: Record<PageId, string>;
export const navGroups: NavGroup[];
export const modulePages: ModulePageId[];
export const everyCarPages: Set<PageId>;
export function groupOf(page: PageId): NavGroup;
export function pageFromHash(hash: string): PageId;
export function partFromHash(hash: string): string;

export type Brand = "nio" | "onvo" | "firefly";
export function brandOf(value?: string): Brand;
export interface Seen {
  rewards?: boolean;
  tasks?: boolean;
  level?: Level;
  desktop?: boolean;
  /** 正在看老伙伴 */
  companion?: boolean;
}
export function navGroupsFor(seen?: Seen): NavGroup[];
export function pageAllowed(page: PageId, seen?: Seen): boolean;
export const feedbackPage: string;
export function feedbackUrl(app: "mac" | "docker" | "android", version: string): string;
export function labelOf(page: PageId, level?: Level): string;
