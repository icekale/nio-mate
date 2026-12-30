type Range = [label: string, km: number];
export function rangeView(reading: { range: number | null; actualRange: number | null }, wantsEstimate?: boolean): { shown?: Range; other?: Range };
