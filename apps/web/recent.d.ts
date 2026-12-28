export interface RecentView {
  latest: Array<[string, string]>;
  month: Array<[string, string]>;
  title: string;
  cars: Array<{ name: string; tag: string; tone: string; value: string }>;
}
export function recentView(session: any, data: Record<string, any>, now: number): RecentView;
export function renderRecent(session?: any): void;
