import { posterColors, toPng, write, type PosterTheme } from "../../apps/web/modules/poster.js";
import { t } from "../../apps/web/i18n.js";
import type { CarType } from "./car-type";
import { blurred, frameTrails, passes, type TrailView } from "./trails";

const WIDTH = 1080;
const HEIGHT = 1440;
const PAD = 84;
const INNER = WIDTH - 2 * PAD;

type Color = [number, number, number];
export type TrailStyle = "lime" | "aurora" | "sunset";
/** 底色，以及从走过一次到走得最多的颜色 */
const LIGHTS: Record<TrailStyle, { back: [Color, Color]; ramp: Color[] }> = {
  lime: { back: [[13, 20, 48], [24, 32, 78]], ramp: [[78, 70, 176], [150, 176, 84], [214, 245, 60], [238, 255, 130]] },
  aurora: { back: [[5, 14, 22], [8, 34, 46]], ramp: [[18, 86, 110], [26, 158, 160], [92, 236, 224], [240, 255, 253]] },
  sunset: { back: [[20, 9, 16], [52, 16, 24]], ramp: [[130, 34, 62], [226, 62, 24], [255, 158, 74], [255, 244, 222]] },
};
export const trailStyles: Array<{ id: TrailStyle; label: string }> = [{ id: "lime", label: t`萤光` }, { id: "aurora", label: t`极光` }, { id: "sunset", label: t`落日` }];

/** 没选过颜色时按页面的皮肤 */
export const skinTrail = (): TrailStyle => ({ firefly: "lime", onvo: "sunset" } as Record<string, TrailStyle>)[document.documentElement.dataset.skin ?? ""] ?? "aurora";

const mix = (from: Color, to: Color, part: number): Color => [0, 1, 2].map(i => from[i] + (to[i] - from[i]) * part) as Color;

/** 光轨：越常走的路越亮 */
export function drawTrails({ title, subtitle, figures, trails, view }: {
  title: string; subtitle: string; figures: string; trails: Array<Array<[number, number]>>; view: TrailView;
}, style: TrailStyle): Promise<Blob> {
  const [side, top, room] = [70, 90, HEIGHT - 480];
  const lines = frameTrails(trails, view, WIDTH - 2 * side, room).map(line => line.map(([x, y]) => [x + side, y + top] as [number, number]));
  const sum = blurred(passes(lines, WIDTH, HEIGHT), WIDTH, HEIGHT, 1);
  // 最亮的几个像素是车库门口那样的地方，不拿它们当标准
  const used = sum.filter(value => value > 0.01).sort();
  const most = Math.max(used[Math.floor(used.length * 0.995)] ?? 1, 0.5);
  const light = sum.map(value => Math.min(1, Math.log1p(value * 12) / Math.log1p(most * 12)));
  const [halo, haze] = [blurred(light, WIDTH, HEIGHT, 5), blurred(light, WIDTH, HEIGHT, 22)];

  const canvas = document.createElement("canvas");
  canvas.width = WIDTH;
  canvas.height = HEIGHT;
  const ctx = canvas.getContext("2d")!;
  const picture = ctx.createImageData(WIDTH, HEIGHT);
  const { back, ramp } = LIGHTS[style];
  const [far, near] = ramp;
  const shades = Array.from({ length: 256 }, (_, i) => {
    const at = i / 255 * (ramp.length - 1);
    const step = Math.min(ramp.length - 2, Math.floor(at));
    return mix(ramp[step], ramp[step + 1], at - step);
  });
  for (let i = 0; i < light.length; i++) {
    const row = Math.floor(i / WIDTH);
    // 下面写字的地方渐渐暗下去
    const fade = Math.min(1, Math.max(0, (HEIGHT - 230 - row) / 200));
    const ground = mix(back[1], back[0], Math.min(1, row / HEIGHT * 1.15));
    const shade = shades[Math.round(light[i] * 255)];
    for (let n = 0; n < 3; n++) {
      picture.data[i * 4 + n] = ground[n] + (shade[n] * Math.min(1, light[i] * 1.5) + near[n] * halo[i] * 0.45 + far[n] * haze[i]) * fade;
    }
    picture.data[i * 4 + 3] = 255;
  }
  ctx.putImageData(picture, 0, 0);

  const bright = `rgb(${ramp[2].join(" ")})`;
  const soft = "rgb(255 255 255 / 72%)";
  write(ctx, title, PAD, HEIGHT - 250, 76, "#fff", { weight: 700, smallest: 48 });
  write(ctx, figures, PAD, HEIGHT - 180, 38, bright, { weight: 600, smallest: 26 });
  write(ctx, t`越亮的路，走得越多`, PAD, HEIGHT - 124, 30, soft);
  write(ctx, "NIO Mate", PAD, HEIGHT - 66, 30, bright, { weight: 700, width: 300 });
  write(ctx, subtitle, WIDTH - PAD, HEIGHT - 66, 30, soft, { align: "right", width: 560, smallest: 22 });
  return toPng(canvas);
}

/** MBTI：四个字母，和每个字母的依据 */
export function drawCarType({ title, subtitle, type }: { title: string; subtitle: string; type: CarType }, theme: PosterTheme): Promise<Blob> {
  const colors = posterColors(theme);
  const canvas = document.createElement("canvas");
  canvas.width = WIDTH;
  canvas.height = HEIGHT;
  const ctx = canvas.getContext("2d")!;
  ctx.fillStyle = colors.back;
  ctx.fillRect(0, 0, WIDTH, HEIGHT);
  ctx.fillStyle = colors.card;
  ctx.beginPath();
  ctx.roundRect(36, 36, WIDTH - 72, HEIGHT - 72, 44);
  ctx.fill();

  write(ctx, title, PAD, 150, 36, colors.muted, { width: 620 });
  if (type.hours) {
    ctx.font = "600 32px -apple-system, \"PingFang SC\", \"Microsoft YaHei\", sans-serif";
    const width = ctx.measureText(type.hours).width + 56;
    ctx.strokeStyle = colors.accent;
    ctx.lineWidth = 3;
    ctx.beginPath();
    ctx.roundRect(WIDTH - PAD - width, 108, width, 60, 30);
    ctx.stroke();
    write(ctx, type.hours, WIDTH - PAD - width / 2, 149, 32, colors.accent, { weight: 600, align: "center" });
  }
  write(ctx, type.code, PAD - 10, 400, 250, colors.accent, { weight: 800, smallest: 180 });
  write(ctx, type.name, PAD, 510, 68, colors.text, { weight: 700, smallest: 48 });
  lines(ctx, type.line, 34).forEach((row, i) => write(ctx, row, PAD, 578 + i * 50, 34, colors.muted));

  type.axes.forEach((axis, i) => {
    const [y, left, right] = [716 + i * 156, PAD + 92, WIDTH - PAD - 62];
    write(ctx, axis.letter, PAD, y + 48, 64, colors.accent, { weight: 800, width: 70 });
    write(ctx, axis.name, left, y + 6, 36, colors.text, { weight: 600, width: INNER - 92 });
    write(ctx, axis.fact, left, y + 50, 28, colors.muted, { width: INNER - 92, smallest: 22 });
    // 越靠左越像大字母，竖线是分界
    const bar = y + 86;
    ctx.fillStyle = colors.muted;
    ctx.globalAlpha = 0.3;
    ctx.fillRect(left, bar - 3, right - left, 6);
    ctx.fillRect((left + right) / 2 - 2, bar - 14, 4, 28);
    ctx.globalAlpha = 1;
    write(ctx, axis.other, WIDTH - PAD, bar + 13, 36, colors.muted, { weight: 700, align: "right", width: 50 });
    ctx.fillStyle = colors.accent;
    ctx.beginPath();
    ctx.arc(left + 14 + (right - left - 28) * (1 - axis.strength) / 2, bar, 14, 0, 2 * Math.PI);
    ctx.fill();
  });
  write(ctx, "NIO Mate", PAD, HEIGHT - 82, 30, colors.accent, { weight: 700, width: 300 });
  write(ctx, subtitle, WIDTH - PAD, HEIGHT - 82, 30, colors.muted, { align: "right", width: 560, smallest: 22 });
  return toPng(canvas);
}

/** 按宽度折行：中文随处可断，英文在空格处断 */
function lines(ctx: CanvasRenderingContext2D, value: string, size: number): string[] {
  ctx.font = `400 ${size}px -apple-system, "PingFang SC", "Microsoft YaHei", sans-serif`;
  const rows = [""];
  for (const word of value.match(/[\x21-\x7e\u00c0-\u024f\u2019]+\s*|./gu) ?? []) {
    if (ctx.measureText((rows[rows.length - 1] + word).trimEnd()).width > INNER && rows[rows.length - 1]) rows.push("");
    rows[rows.length - 1] += word;
  }
  return rows;
}
