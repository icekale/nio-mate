export function carLabel(car: { name: string; model?: string | null }, cars: Array<{ name: string; model?: string | null }>): string;
export function fullName(car: { name: string; model?: string | null }, cars: Array<{ name: string; model?: string | null }>): string;
export function companionLabel<T extends { name?: string | null; model?: string | null }>(car: T, cars: T[], label?: typeof fullName): string;
export function shownCompanions<T extends { key: string }>(cars: unknown[], companions: T[], key?: string): T[];
/** 换成另一种续航，记在这台设备上 */
export function switchRange(): void;
type Range = [label: string, km: number];
export function rangeView(reading: { range: number | null; actualRange: number | null }, wantsEstimate?: boolean): { shown?: Range; other?: Range };
