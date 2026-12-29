export type ModulePageId = "updates" | "drives" | "geofences" | "energy" | "settings";
export type Section = "dispatch" | "details" | "trips" | "timeline" | "places" | "journeys" | "orders" | "swaps" | "battery"
  | "stats" | "trends" | "achievements" | "checkin" | "tasks" | "stock" | "sync" | "account" | "app";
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
export function navGroupsFor(brand?: string): NavGroup[];
export function pageAllowed(page: PageId, brand?: string): boolean;
