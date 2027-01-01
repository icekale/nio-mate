/** NIO Radio 的节目单和播放器。节目单不用登录，没有公开文档，做法取自 nio-podcast-web。 */
import { t } from "../../apps/web/i18n.js";
const LIST_URL = "https://gateway-front-external.nio.com/moat/100914/v3/radio/list?pageSize=87";
/** 更短的是台呼和频道介绍 */
const SHORTEST_MS = 60_000;
/** 随机补进来的单曲，多数是几年前的，最多时有七十多首 */
const SONG = 3;
const STALE_MS = 30 * 60_000;
/** 连着这么多条放不了就停下，不把整张节目单都试一遍 */
const MAX_FAILURES = 3;
/** 断网时 WebKit 不报错，只是一直等；等这么久就当作断了 */
const PATIENCE_MS = 15_000;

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
  /** loading 是已经要播放，还在等声音 */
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
    .filter(row => !(Number(row.duration) < SHORTEST_MS) && row.audioType !== SONG)
    .map(row => ({
      id: String(row.audioId),
      title: String(row.audioName ?? "").trim() || t`未命名节目`,
      album: String(row.albumName ?? "").trim(),
      cover: secure(row.albumPic || row.audioPic),
      url: secure(row.aacPlayUrl192 || row.aacPlayUrl128 || row.mp3PlayUrl64),
      seconds: Math.round(Number(row.duration) / 1000) || 0,
    }))
    .filter(row => row.url);
}

export async function fetchProgrammes(): Promise<Programme[]> {
  const res = await fetch(LIST_URL, { signal: AbortSignal.timeout(12_000) });
  if (!res.ok) throw new Error(t`节目单读取失败`);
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

type Sound = Pick<HTMLAudioElement, "src" | "paused" | "currentTime" | "duration" | "play" | "pause" | "removeAttribute" | "load" | "addEventListener">;

export class RadioPlayer {
  private list: Programme[] = [];
  private listedAt = 0;
  private listing: Promise<void> | null = null;
  private current: Programme | null = null;
  private now: RadioNow | null = null;
  private state: RadioNow["state"] = "paused";
  /** 载入后才知道长度，才能改位置 */
  private loaded = false;
  /** 这次从哪里开始放；断网后也用它记住听到哪里 */
  private from = 0;
  private broken: Programme[] = [];
  /** 每次操作加一：等节目单时又有新操作，前一个就作废 */
  private turn = 0;
  private waiting: ReturnType<typeof setTimeout> | undefined;
  private on = false;

  constructor(
    private readonly sound: Sound,
    private readonly onChange: (now: RadioNow) => void,
    private readonly fetchList = fetchProgrammes,
    private readonly clock = Date.now,
    private readonly patience = PATIENCE_MS,
  ) {
    sound.addEventListener("loadedmetadata", () => {
      if (!sound.src) return;
      this.loaded = true;
      if (this.from) sound.currentTime = this.from;
      this.set(this.state);
    });
    sound.addEventListener("playing", () => { if (!sound.paused) { this.broken = []; this.set("playing"); } });
    sound.addEventListener("waiting", () => { if (this.state === "playing") this.set("loading"); });
    // 播完时也会先收到一次 pause
    sound.addEventListener("pause", () => { if (this.state === "playing") this.set("paused"); });
    sound.addEventListener("seeked", () => { if (this.on) this.set(this.state); });
    // 电脑睡眠时声音停了，时钟还在走
    sound.addEventListener("timeupdate", () => {
      if (this.now?.state === "playing" && Math.abs(positionOf(this.now, this.clock()) - sound.currentTime) > 2) this.set("playing");
    });
    sound.addEventListener("ended", () => void this.next());
    sound.addEventListener("error", () => void this.failed());
  }

  async show(on: boolean) {
    if (on === this.on) return;
    this.on = on;
    this.turn += 1;
    this.drop("paused", 0);
    if (!on) return;
    await this.refresh();
    if (this.on) this.set(this.current ? this.state : "failed");
  }

  /** 一直开着的小组件也要看到新节目 */
  async renew() {
    if (!this.on) return;
    const before = this.list;
    await this.refresh();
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
    const turn = ++this.turn;
    if (this.state === "playing" || this.state === "loading") {
      this.sound.pause();
      this.set("paused");
      return;
    }
    if (this.sound.src) return this.start();
    if (!this.current) {
      this.set("loading");
      await this.refresh();
      if (turn !== this.turn) return;
    }
    return this.play(this.current, this.from);
  }

  private async next() {
    if (!this.on) return;
    this.turn += 1;
    return this.play(this.after(this.current));
  }

  /** 点正在放的那条不会停，连点两下也一样 */
  private async choose(id: string) {
    const item = this.list.find(entry => entry.id === id);
    if (!item) return;
    if (item.id !== this.current?.id) { this.turn += 1; return this.play(item); }
    if (this.state === "paused" || this.state === "failed") return this.toggle();
  }

  private seek(to: number) {
    if (this.loaded) this.sound.currentTime = Math.min(Math.max(0, to), Math.max(0, this.total() - 1));
  }

  private after(item: Programme | null) {
    const at = this.list.findIndex(entry => entry.id === item?.id);
    return this.list[at + 1] ?? this.list[0] ?? null;
  }

  /** 节目单半小时内不重复请求；请求失败时继续用原来的 */
  private refresh() {
    if (this.list.length && this.clock() - this.listedAt < STALE_MS) return Promise.resolve();
    return this.listing ??= this.fetchList().then(list => {
      if (!list.length) return;
      this.list = list;
      this.listedAt = this.clock();
      if (!this.sound.src && !this.from) this.current = list.find(item => item.id === this.current?.id) ?? list[0];
    }).catch(() => { /* 没有节目单时显示放不了 */ }).finally(() => { this.listing = null; });
  }

  private async play(item: Programme | null, from = 0) {
    if (!this.on) return;
    if (!item) { this.set("failed"); return; }
    this.current = item;
    this.from = from;
    this.loaded = false;
    this.sound.src = item.url;
    return this.start();
  }

  private async start() {
    this.set("loading");
    // 换节目或停止时，前一次 play 会被中断；放不了时另有 error 事件
    await this.sound.play().catch(() => {});
  }

  /** 听到一半断了就从原处再试一次，还不行就停在那里；一开始就放不了的换下一条 */
  private async failed(stuck = false) {
    if (!this.on || !this.sound.src || !this.current) return;
    const at = this.loaded ? this.sound.currentTime : this.from;
    if (this.state === "paused") return this.drop("paused", at);
    if (at > this.from + 5) return this.play(this.current, at);
    if (!at && !stuck) {
      this.broken.push(this.current);
      if (this.broken.length < MAX_FAILURES) return this.play(this.after(this.current));
      this.current = this.broken[0];
    }
    this.drop("failed", at);
  }

  /** 放掉声音，记住听到哪里 */
  private drop(state: RadioNow["state"], from: number) {
    this.state = state;
    this.from = from;
    this.loaded = false;
    this.broken = [];
    this.sound.pause();
    this.sound.removeAttribute("src");
    this.sound.load();
    this.set(state);
  }

  private total() {
    return this.loaded && Number.isFinite(this.sound.duration) ? this.sound.duration : this.current?.seconds ?? 0;
  }

  private set(state: RadioNow["state"]) {
    this.state = state;
    clearTimeout(this.waiting);
    if (state === "loading" && this.sound.src) this.waiting = setTimeout(() => void this.failed(true), this.patience);
    this.now = {
      list: this.list, current: this.current, state, loaded: this.loaded,
      position: this.loaded ? this.sound.currentTime : this.from, total: this.total(), at: this.clock(),
    };
    this.onChange(this.now);
  }
}
