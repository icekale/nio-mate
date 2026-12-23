/**
 * 记忆并校验主窗口位置与大小。
 * 保存的窗口区域必须落在当前显示器的工作区内，避免换显示器或分辨率变化后窗口跑到屏幕外。
 */

export interface WindowBounds {
  x: number;
  y: number;
  width: number;
  height: number;
}

export interface WorkArea {
  x: number;
  y: number;
  width: number;
  height: number;
}

export interface WindowPlacement {
  width: number;
  height: number;
  /** 未提供时由 Electron 居中打开 */
  x?: number;
  y?: number;
}

export const DEFAULT_WINDOW_SIZE = { width: 1180, height: 790 };
export const MIN_WINDOW_SIZE = { width: 960, height: 640 };

function finite(value: unknown): value is number {
  return typeof value === "number" && Number.isFinite(value);
}

function validArea(area: WorkArea | null | undefined): area is WorkArea {
  return (
    !!area &&
    finite(area.x) &&
    finite(area.y) &&
    finite(area.width) &&
    finite(area.height) &&
    area.width > 0 &&
    area.height > 0
  );
}

/** 从磁盘 JSON 中安全解析窗口位置，字段不全或非法时返回 null */
export function parseWindowBounds(raw: unknown): WindowBounds | null {
  if (!raw || typeof raw !== "object") return null;
  const obj = raw as Record<string, unknown>;
  if (!finite(obj.x) || !finite(obj.y) || !finite(obj.width) || !finite(obj.height)) return null;
  if (obj.width <= 0 || obj.height <= 0) return null;
  return { x: Math.round(obj.x), y: Math.round(obj.y), width: Math.round(obj.width), height: Math.round(obj.height) };
}

function intersection(a: WindowBounds, b: WorkArea): { width: number; height: number } {
  return {
    width: Math.max(0, Math.min(a.x + a.width, b.x + b.width) - Math.max(a.x, b.x)),
    height: Math.max(0, Math.min(a.y + a.height, b.y + b.height) - Math.max(a.y, b.y)),
  };
}

function clamp(value: number, min: number, max: number): number {
  if (max < min) return min;
  return Math.min(Math.max(value, min), max);
}

/**
 * 根据显示器工作区计算最终窗口位置。
 * - 没有保存记录或保存的位置不在任何屏幕上时，只返回尺寸（由 Electron 居中）
 * - 位置有效时把窗口完整限制在最近的那块屏幕内
 */
export function clampWindowBounds(saved: WindowBounds | null | undefined, workAreas: WorkArea[]): WindowPlacement {
  const areas = workAreas.filter(validArea);
  const width = Math.max(MIN_WINDOW_SIZE.width, Math.round(saved?.width ?? DEFAULT_WINDOW_SIZE.width));
  const height = Math.max(MIN_WINDOW_SIZE.height, Math.round(saved?.height ?? DEFAULT_WINDOW_SIZE.height));

  if (areas.length === 0) {
    return saved ? { x: Math.round(saved.x), y: Math.round(saved.y), width, height } : { width, height };
  }

  let best: { area: WorkArea; overlap: number } | null = null;
  if (saved) {
    for (const area of areas) {
      const overlap = intersection({ ...saved, width, height }, area);
      // 至少露出一块可抓取的区域，才算窗口仍在该屏幕上
      if (overlap.width >= 80 && overlap.height >= 40) {
        const score = overlap.width * overlap.height;
        if (!best || score > best.overlap) best = { area, overlap: score };
      }
    }
  }

  if (!saved || !best) {
    const primary = areas[0];
    return {
      width: Math.min(width, Math.floor(primary.width)),
      height: Math.min(height, Math.floor(primary.height)),
    };
  }

  const { area } = best;
  const fitWidth = Math.min(width, Math.floor(area.width));
  const fitHeight = Math.min(height, Math.floor(area.height));
  return {
    width: fitWidth,
    height: fitHeight,
    x: clamp(Math.round(saved.x), area.x, area.x + area.width - fitWidth),
    y: clamp(Math.round(saved.y), area.y, area.y + area.height - fitHeight),
  };
}
