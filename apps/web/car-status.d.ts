import type { CarStanding } from "./dispatch.js";
import type { PerkUse } from "../../src/lib/swap-archive";
import type { VehicleResponse } from "../../src/lib/vehicle";

type Data = VehicleResponse | null | undefined;
export interface Openings { doors: string[] | null; windows: string[] | null }
/** 图下面的一项；`warn` 是需要留意 */
export interface Fact { label: string; value: string; warn: boolean }
/** `low`、`high` 是胎压偏低和偏高，`hot` 是胎温偏高，`warn` 是其中任何一种 */
export interface TyreReading { label: string; press: number | null; temp: number | null; low: boolean; high: boolean; hot: boolean; warn: boolean }

export function openings(data: Data): Openings;
/** 开了多少（0–100），没有上报或车不知道时为 null */
export function windowOpen(block: Record<string, unknown> | null | undefined, key: string): number | null;
export function carWarnings(data: Data): string[] | null;
export function chargeStateLabel(state: number): string;
export function vehicleStateLabel(state: number, charge?: number | null, fota?: number | null): string;
export function formatChargingPowerKw(watts: number | null | undefined): string;
export function degrees(value: number | null | undefined, unit?: string): string;
export function tyreReadings(block: Record<string, unknown> | null | undefined): TyreReading[];
export function stateLine(data: Data): string;
export function isParked(data: Data): boolean;
export function carFacts(data: Data, old?: boolean): Fact[];
export function isValidGps(lat: number | null | undefined, lng: number | null | undefined): boolean;
export function mapsUrl(lat: number, lng: number): string;
export function parkedAt(data: Data, standing: CarStanding | null | undefined, now?: number): { text: string; href: string } | null;
export function freeSwaps(perk: PerkUse | null | undefined, old?: boolean, now?: number): Fact | null;
