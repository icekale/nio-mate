export interface PosterData {
  title: string;
  subtitle: string;
  figures: Array<{ label: string; value: string }>;
  lines: string[];
  curve?: { label: string; unit: string; points: Array<{ x: number; y: number }> } | null;
  path?: Array<{ x: number; y: number }> | null;
}
export type PosterTheme = "light" | "dark";
export function drivePoster(drive: Record<string, unknown>, positions: Array<{ sampledAt: number; lat: number; lng: number }>,
  options?: { curve?: boolean; route?: boolean; places?: boolean }): PosterData;
export function chargePoster(session: Record<string, unknown>, samples: Array<{ sampledAt: number; powerW: number | null }>,
  options?: { curve?: boolean; places?: boolean; cost?: boolean }): PosterData;
export function drawPoster(data: PosterData, theme: PosterTheme): Promise<Blob>;
