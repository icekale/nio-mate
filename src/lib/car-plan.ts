import { localFetch, workspaceKey } from "./local-api";

/** 车型代号，如 ES9、ET5T、L90、Firefly；没有单独的车型时从名称里找 */
export function modelCode(car?: { model?: string; name?: string }): string | undefined {
  return [car?.model, car?.name].map(label => {
    const text = label?.toUpperCase().replace(/\s/g, "").replace("TOURING", "T") ?? "";
    return text.match(/E[SCT]\dT?|L[689]0/)?.[0] ?? (/FIREFLY|萤火虫/.test(text) ? "Firefly" : undefined);
  }).find(Boolean);
}

/** 当前车辆的车型；读不到时为 undefined，按默认车型画 */
export async function fetchModelCode(): Promise<string | undefined> {
  try {
    const { session } = await (await localFetch("/api/session")).json() as
      { session?: { vehicles?: Array<{ key: string; model?: string; name?: string; selected?: boolean }> } };
    return modelCode(session?.vehicles?.find(car => workspaceKey ? car.key === workspaceKey : car.selected));
  } catch {
    return undefined;
  }
}

/** [长, 宽, 轴距 mm, 前轴, 风挡下沿, 车顶前沿, 中柱, 后门后沿, 车顶后沿, 后风挡下沿, 车头车尾的方正程度]
 *  位置从车头 0 到车尾 1，按侧面图量取。 */
const SHAPES: Record<string, number[]> = {
  ES6: [4854, 1995, 2915, .180, .272, .415, .535, .745, .905, .955, .10],
  ES8: [5280, 2010, 3130, .186, .245, .390, .515, .730, .920, .965, .16],
  ES9: [5365, 2029, 3250, .172, .250, .394, .510, .735, .925, .970, .18],
  EC6: [4849, 1995, 2915, .180, .272, .415, .535, .745, .800, .935, .06],
  EC7: [4968, 1974, 2960, .180, .270, .415, .535, .745, .800, .940, .04],
  ET5: [4790, 1960, 2888, .176, .265, .425, .540, .750, .790, .930, 0],
  ET5T: [4790, 1960, 2888, .176, .265, .425, .540, .750, .905, .965, .04],
  ET7: [5101, 1987, 3060, .178, .270, .420, .530, .750, .785, .930, 0],
  ET9: [5325, 2017, 3250, .175, .245, .400, .530, .740, .800, .940, .06],
  L60: [4828, 1930, 2950, .185, .240, .410, .535, .745, .800, .945, .04],
  L80: [5145, 1998, 3110, .180, .262, .400, .525, .735, .925, .970, .13],
  L90: [5145, 1998, 3110, .180, .262, .400, .525, .735, .925, .970, .13],
  Firefly: [4003, 1781, 2615, .167, .222, .417, .562, .800, .894, .948, .14],
};
const SCALE = 0.0985;

/** 分段线性：把样图里的横坐标移到这款车对应的位置 */
const remap = (from: number[], to: number[]) => (x: number) => {
  const i = Math.max(1, from.findIndex((edge, at) => at > 0 && (x <= edge || at === from.length - 1)));
  return to[i - 1] + (x - from[i - 1]) / (from[i] - from[i - 1]) * (to[i] - to[i - 1]);
};

/** 俯视图只画一套线条（长 480、宽 196、中心在 y=150），再按车型的长宽、轴距和车窗位置拉伸 */
export function carPlan(model?: string) {
  const [length, width, wheelbase, axle, ...rest] = SHAPES[model ?? ""] ?? SHAPES.ES6;
  const boxy = rest.pop()!;
  const at = (part: number) => 300 + (part - 0.5) * length * SCALE;
  const front = at(axle);
  const rear = front + wheelbase * SCALE;
  const body = remap([60, 147, 435, 540], [at(0), front, rear, at(1)]);
  const cabin = remap([60, 193.5, 253.5, 309.5, 400, 457.5, 494.5, 540], [at(0), ...rest.map(at), at(1)]);
  const across = (x: number, y: number) => {
    const off = Math.abs(y - 150);
    const corner = Math.min(1, Math.max(0, (122 - x) / 62, (x - 470) / 70));
    const wide = corner ? Math.min(off * (1 + boxy * corner), Math.max(off, 97)) : off;
    return 150 + Math.sign(y - 150) * wide * width / 1995;
  };
  /** 路径里的坐标都写成「x y」，不用 H、V 和相对命令 */
  const bend = (map: (x: number) => number) => (path: string) =>
    path.replace(/(-?[\d.]+) (-?[\d.]+)/g, (_, x: string, y: string) => `${map(+x).toFixed(1)} ${across(+x, +y).toFixed(1)}`);
  return { front, rear, body, cabin, length: at(1) - at(0), width: width * SCALE, bodyPath: bend(body), cabinPath: bend(cabin) };
}
