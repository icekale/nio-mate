export interface PosterData {
  title: string;
  subtitle: string;
  figures: Array<{ label: string; value: string }>;
  lines: string[];
  curve?: { label: string; unit: string; points: Array<{ x: number; y: number }> } | null;
  path?: Array<{ x: number; y: number }> | null;
  /** 一格一根柱子，如 12 个月 */
  bars?: { label: string; unit: string; values: number[]; names: string[] } | null;
}
export type PosterTheme = "light" | "dark" | "glow" | "warm";
export interface PosterColors { back: string; card: string; text: string; muted: string; accent: string }
export const posterStyles: Array<{ id: PosterTheme; label: string }>;
export function skinStyle(): PosterTheme;
export function posterColors(theme: PosterTheme): PosterColors;
export function write(ctx: CanvasRenderingContext2D, value: string, x: number, y: number, size: number, color: string,
  options?: { weight?: number; width?: number; smallest?: number; align?: CanvasTextAlign }): void;
export function toPng(canvas: HTMLCanvasElement): Promise<Blob>;
export function drivePoster(drive: Record<string, unknown>, positions: Array<{ sampledAt: number; lat: number; lng: number }>,
  options?: { curve?: boolean; route?: boolean; places?: boolean }): PosterData;
export function chargePoster(session: Record<string, unknown>, samples: Array<{ sampledAt: number; powerW: number | null }>,
  options?: { curve?: boolean; places?: boolean; cost?: boolean }): PosterData;
export function drawPoster(data: PosterData, theme: PosterTheme): Promise<Blob>;
