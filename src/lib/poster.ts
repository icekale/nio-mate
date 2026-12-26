export interface PosterData {
  title: string;
  subtitle: string;
  figures: Array<{ label: string; value: string }>;
  lines: string[];
}
export type PosterTheme = "light" | "dark";

const THEMES = {
  light: { back: "#f6f3ec", card: "#fffdf8", text: "#1c1b19", muted: "#7a756b", accent: "#00807f" },
  dark: { back: "#0e1116", card: "#171b22", text: "#f2f4f7", muted: "#98a1ae", accent: "#3dd6d0" },
};
const WIDTH = 1080;
const PAD = 84;
const FONT = '-apple-system, "PingFang SC", "Microsoft YaHei", sans-serif';

/** 生成一张 PNG 海报；高度随内容变化 */
export function drawPoster(data: PosterData, theme: PosterTheme): Promise<Blob> {
  const colors = THEMES[theme];
  const rows = Math.ceil(data.figures.length / 2);
  const canvas = document.createElement("canvas");
  canvas.width = WIDTH;
  canvas.height = 420 + rows * 200 + data.lines.length * 62 + (data.lines.length ? 70 : 0) + 130;
  const ctx = canvas.getContext("2d")!;
  /** 超出宽度时截断 */
  const text = (value: string, x: number, y: number, size: number, color: string, weight = 400, width = WIDTH - 2 * PAD) => {
    ctx.font = `${weight} ${size}px ${FONT}`;
    ctx.fillStyle = color;
    let shown = value;
    while (shown.length > 1 && ctx.measureText(shown).width > width) shown = shown.slice(0, -2) + "…";
    ctx.fillText(shown, x, y);
  };
  ctx.fillStyle = colors.back;
  ctx.fillRect(0, 0, canvas.width, canvas.height);
  ctx.fillStyle = colors.card;
  ctx.beginPath();
  ctx.roundRect(36, 36, WIDTH - 72, canvas.height - 72, 44);
  ctx.fill();
  ctx.fillStyle = colors.accent;
  ctx.fillRect(PAD, 130, 72, 10);
  text(data.title, PAD, 236, 76, colors.text, 700);
  text(data.subtitle, PAD, 306, 34, colors.muted);
  data.figures.forEach((figure, i) => {
    const x = PAD + i % 2 * ((WIDTH - 2 * PAD) / 2);
    const y = 440 + Math.floor(i / 2) * 200;
    text(figure.label, x, y, 32, colors.muted, 400, 430);
    text(figure.value, x, y + 78, 68, colors.text, 700, 430);
  });
  const top = 440 + rows * 200;
  if (data.lines.length) {
    ctx.fillStyle = colors.muted;
    ctx.globalAlpha = 0.3;
    ctx.fillRect(PAD, top - 40, WIDTH - 2 * PAD, 2);
    ctx.globalAlpha = 1;
  }
  data.lines.forEach((line, i) => text(line, PAD, top + 40 + i * 62, 34, colors.text));
  text("NIO Mate", PAD, canvas.height - 90, 30, colors.accent, 700);
  return new Promise((resolve, reject) => canvas.toBlob(blob => blob ? resolve(blob) : reject(new Error("无法生成海报")), "image/png"));
}
