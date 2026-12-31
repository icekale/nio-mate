export function companionLabel(car: { name?: string | null; model?: string | null }, cars: Array<{ name?: string | null; model?: string | null }>): string;
export function shownCompanions<T extends { key: string }>(cars: unknown[], companions: T[], key?: string): T[];
type Range = [label: string, km: number];
export function rangeView(reading: { range: number | null; actualRange: number | null }, wantsEstimate?: boolean): { shown?: Range; other?: Range };
