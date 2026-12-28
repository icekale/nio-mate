/** NIO Radio 的节目单和播放器。节目单不用登录，没有公开文档，做法取自 nio-podcast-web。 */
const LIST_URL = "https://gateway-front-external.nio.com/moat/100914/v3/radio/list?pageSize=87";
/** 更短的是台呼和频道介绍 */
const SHORTEST_MS = 60_000;
const STALE_MS = 30 * 60_000;
/** 连着这么多条放不了就停下，不把整张节目单都试一遍 */
const MAX_FAILURES = 3;

export interface Programme {
  id: string;
  title: string;
  album: string;
  cover: string;
  url: string;
  seconds: number;
}

/** 面板和小组件显示的内容。播放位置只在变化时发一次，之后由页面自己往前算 */
export interface RadioNow {
  list: Programme[];
  current: Programme | null;
  state: "loading" | "paused" | "playing" | "failed";
  /** 已经载入，可以拖动进度 */
  loaded: boolean;
  position: number;
  total: number;
  at: number;
}

export type RadioCommand = { do: "toggle" } | { do: "next" } | { do: "play"; id: string } | { do: "seek"; to: number } | { do: "skip"; by: number };

/** 哪里能控制播放；两处都关掉就停止，也不再请求节目单 */
export interface RadioShown {
  panel: boolean;
  widget: boolean;
}

const secure = (url: unknown) => (typeof url === "string" ? url.replace(/^http:/, "https:") : "");

export function programmes(body: unknown): Programme[] {
  const rows = (body as { result?: unknown } | null)?.result;
  if (!Array.isArray(rows)) return [];
  return rows
    .filter(row => !(Number(row.duration) < SHORTEST_MS))
    .map(row => ({
      id: String(row.audioId),
      title: String(row.audioName ?? "").trim() || "未命名节目",
      album: String(row.albumName ?? "").trim(),
      cover: secure(row.albumPic || row.audioPic),
      url: secure(row.aacPlayUrl192 || row.aacPlayUrl128 || row.mp3PlayUrl64),
      seconds: Math.round(Number(row.duration) / 1000) || 0,
    }))
    .filter(row => row.url);
}

export async function fetchProgrammes(): Promise<Programme[]> {
  const res = await fetch(LIST_URL, { signal: AbortSignal.timeout(12_000) });
  if (!res.ok) throw new Error("节目单读取失败");
  return programmes(await res.json());
}

/** 原图最大有 3500 像素，取蔚来图片服务器缩好的 */
export const coverAt = (url: string, width: number) => (url && !url.includes("?") ? `${url}?imageView2/2/w/${width}` : url);

export function positionOf(now: RadioNow, clock = Date.now()): number {
  const passed = now.state === "playing" ? Math.max(0, clock - now.at) / 1000 : 0;
  return Math.min(now.position + passed, now.total || Infinity);
}

/** 12:34；一小时以上写 1:02:03 */
export function clockText(seconds: number): string {
  const whole = Math.max(0, Math.floor(seconds));
  const pad = (value: number) => String(value).padStart(2, "0");
  const [h, m, s] = [Math.floor(whole / 3600), Math.floor(whole / 60) % 60, whole % 60];
  return h ? `${h}:${pad(m)}:${pad(s)}` : `${m}:${pad(s)}`;
}

type Sound = Pick<HTMLAudioElement, "src" | "currentTime" | "duration" | "error" | "play" | "pause" | "removeAttribute" | "load" | "addEventListener">;

export class RadioPlayer {
  private list: Programme[] = [];
  private listedAt = 0;
  private current: Programme | null = null;
  private state: RadioNow["state"] = "loading";
  private failures = 0;
  private on = false;

  constructor(
    private readonly sound: Sound,
    private readonly onChange: (now: RadioNow) => void,
    private readonly fetchList = fetchProgrammes,
    private readonly clock = Date.now,
  ) {
    sound.addEventListener("playing", () => { this.failures = 0; this.set("playing"); });
    sound.addEventListener("waiting", () => { if (this.state === "playing") this.set("loading"); });
    // 播完时也会先收到一次 pause
    sound.addEventListener("pause", () => { if (this.state === "playing") this.set("paused"); });
    sound.addEventListener("seeked", () => { if (this.on) this.set(this.state); });
    sound.addEventListener("ended", () => void this.next());
    sound.addEventListener("error", () => void this.skipBroken());
  }

  async show(on: boolean) {
    if (on === this.on) return;
    this.on = on;
    if (!on) return this.stop();
    await this.refresh();
    // 读节目单时可能已经点了播放
    if (this.on && !this.sound.src) this.set(this.current ? "paused" : "failed");
  }

  /** 一直开着的小组件也要看到新节目 */
  async renew() {
    const before = this.list;
    if (this.on) await this.refresh();
    if (this.on && this.list !== before) this.set(this.state === "failed" ? "paused" : this.state);
  }

  async run(command: RadioCommand) {
    if (!this.on) return;
    switch (command.do) {
      case "toggle": return this.toggle();
      case "next": return this.next();
      case "play": return this.choose(command.id);
      case "seek": return this.seek(command.to);
      case "skip": return this.seek(this.sound.currentTime + command.by);
    }
  }

  private async toggle() {
    if (this.state === "playing") { this.sound.pause(); return; }
    // 载入时再点一次就是先不听了
    if (this.state === "loading" && this.sound.src) { this.sound.pause(); this.set("paused"); return; }
    this.failures = 0;
    if (this.sound.src && !this.sound.error) return this.start();
    await this.refresh();
    return this.play(this.current);
  }

  private async next() {
    if (!this.on) return;
    const from = this.current;
    this.set("loading");
    await this.refresh();
    const at = this.list.findIndex(item => item.id === from?.id);
    return this.play(this.list[at + 1] ?? this.list[0]);
  }

  /** 点正在放的那条不会停，连点两下也一样 */
  private async choose(id: string) {
    const item = this.list.find(entry => entry.id === id);
    if (!item) return;
    this.failures = 0;
    if (item.id !== this.current?.id || !this.sound.src || this.sound.error) return this.play(item);
    if (this.state === "paused") return this.start();
  }

  private seek(to: number) {
    if (!this.sound.src) return;
    this.sound.currentTime = Math.min(Math.max(0, to), Math.max(0, this.total() - 1));
  }

  /** 节目单半小时内不重复请求；请求失败时继续用原来的 */
  private async refresh() {
    if (this.list.length && this.clock() - this.listedAt < STALE_MS) return;
    try {
      const list = await this.fetchList();
      if (list.length) { this.list = list; this.listedAt = this.clock(); }
    } catch { /* 没有节目单时显示放不了 */ }
    if (!this.sound.src) this.current = this.list.find(item => item.id === this.current?.id) ?? this.list[0] ?? null;
  }

  private async play(item?: Programme | null) {
    if (!this.on) return;
    if (!item) { this.set("failed"); return; }
    this.current = item;
    this.sound.src = item.url;
    return this.start();
  }

  private async start() {
    this.set("loading");
    // 换节目或停止时，前一次 play 会被中断；放不了时另有 error 事件
    await this.sound.play().catch(() => {});
  }

  private async skipBroken() {
    if (!this.on || !this.sound.src || this.state === "paused") return;
    this.failures += 1;
    if (this.failures < MAX_FAILURES) return this.next();
    this.stop();
    this.set("failed");
  }

  private stop() {
    this.state = "paused";
    this.sound.pause();
    this.sound.removeAttribute("src");
    this.sound.load();
  }

  private total() {
    return Number.isFinite(this.sound.duration) && this.sound.src ? this.sound.duration : this.current?.seconds ?? 0;
  }

  private set(state: RadioNow["state"]) {
    this.state = state;
    const loaded = Boolean(this.sound.src);
    this.onChange({
      list: this.list, current: this.current, state, loaded,
      position: loaded ? this.sound.currentTime || 0 : 0, total: this.total(), at: this.clock(),
    });
  }
}
