import assert from "node:assert/strict";
import test from "node:test";
import { clockText, positionOf, programmes, RadioPlayer, type RadioNow } from "./radio";

const row = (id: number, more: Record<string, unknown> = {}) => ({
  audioId: id, audioName: `节目 ${id}`, albumName: "资讯充电站", duration: 463_000, aacPlayUrl192: `http://cdn.nio.com/${id}.m4a`, ...more,
});

class Sound {
  src = "";
  currentTime = 0;
  duration = 463;
  paused = true;
  /** 断网时 WebKit 往往不报错，只是一直等 */
  stuck = false;
  private on: Record<string, () => void> = {};
  addEventListener(name: string, run: () => void) { this.on[name] = run; }
  async play() {
    this.paused = false;
    if (this.stuck) return;
    if (this.src.includes("broken")) return this.emit("error");
    this.emit("loadedmetadata");
    this.emit("playing");
  }
  pause() { if (!this.paused) { this.paused = true; this.emit("pause"); } }
  load() {}
  removeAttribute() { this.src = ""; }
  emit(name: string) { this.on[name]?.(); }
}
const settle = () => new Promise(resolve => setTimeout(resolve, 5));
const player = (rows: unknown[]) => {
  const sound = new Sound();
  const seen: RadioNow[] = [];
  let asked = 0;
  const radio = new RadioPlayer(sound as never, now => seen.push(now), async () => { asked += 1; return programmes({ result: rows }); }, Date.now, 20);
  return { sound, radio, seen, asked: () => asked, now: () => { const { current, state } = seen.at(-1)!; return [current?.title, state]; } };
};

test("电台打开后不自动出声，播完接着放下一条，关掉就停", async () => {
  const { sound, radio, asked, now } = player([row(1, { duration: 13_000 }), row(2), row(3), row(4, { albumName: "Music", audioType: 3 })]);
  assert.equal(asked(), 0);
  await radio.show(true);
  // 台呼和补进来的单曲不算节目；地址改用 https，否则页面不允许播放
  assert.deepEqual([now(), sound.src], [["节目 2", "paused"], ""]);
  await radio.run({ do: "toggle" });
  assert.deepEqual([now(), sound.src], [["节目 2", "playing"], "https://cdn.nio.com/2.m4a"]);
  sound.emit("ended");
  await settle();
  assert.deepEqual(now(), ["节目 3", "playing"]);
  await radio.run({ do: "toggle" });
  assert.deepEqual(now(), ["节目 3", "paused"]);
  await radio.run({ do: "next" });
  assert.deepEqual(now(), ["节目 2", "playing"], "最后一条之后回到第一条");
  await radio.show(false);
  assert.equal(sound.src, "");
  await radio.show(true);
  assert.deepEqual(now(), ["节目 2", "paused"]);
  assert.equal(asked(), 1);
});

test("放不了的节目跳过，连着都放不了就停下说明", async () => {
  const broken = { aacPlayUrl192: "http://cdn.nio.com/broken.m4a" };
  const one = player([row(1, broken), row(2)]);
  await one.radio.show(true);
  await one.radio.run({ do: "toggle" });
  await settle();
  assert.deepEqual(one.now(), ["节目 2", "playing"]);
  const all = player([1, 2, 3, 4, 5].map(id => row(id, broken)));
  await all.radio.show(true);
  await all.radio.run({ do: "toggle" });
  await settle();
  assert.equal(all.now()[1], "failed");
  assert.equal(all.sound.src, "");
});

test("点节目单放那一条，进度可以拖动并自己往前走", async () => {
  const { sound, radio, seen, now } = player([row(1), row(2), row(3)]);
  await radio.show(true);
  await radio.run({ do: "seek", to: 60 });
  assert.equal(sound.currentTime, 0, "还没载入时不能拖");
  await radio.run({ do: "play", id: "3" });
  assert.deepEqual(now(), ["节目 3", "playing"]);
  await radio.run({ do: "play", id: "3" });
  assert.deepEqual(now(), ["节目 3", "playing"], "再点一次不会停");
  await radio.run({ do: "seek", to: 100 });
  await radio.run({ do: "skip", by: -15 });
  sound.emit("seeked");
  const last = seen.at(-1)!;
  assert.deepEqual([last.position, last.total, positionOf(last, last.at + 5000)], [85, 463, 90]);
  await radio.run({ do: "skip", by: 9000 });
  assert.equal(sound.currentTime, 462, "快进不会越过结尾");
  assert.deepEqual([clockText(754), clockText(3723)], ["12:34", "1:02:03"]);
});

test("听到一半断网停在原处，恢复后接着听", async () => {
  const { sound, radio, seen, now } = player([row(1), row(2)]);
  await radio.show(true);
  await radio.run({ do: "toggle" });
  sound.currentTime = 200;
  sound.stuck = true;
  sound.emit("waiting");
  await new Promise(resolve => setTimeout(resolve, 80));
  assert.deepEqual([now(), seen.at(-1)!.position], [["节目 1", "failed"], 200]);
  sound.stuck = false;
  sound.currentTime = 0;
  await radio.run({ do: "toggle" });
  assert.deepEqual([now(), sound.currentTime], [["节目 1", "playing"], 200]);
});

test("等节目单时又点了暂停，读到后不会自己响起来", async () => {
  const { sound, radio, now } = player([row(1)]);
  const opened = radio.show(true);
  void radio.run({ do: "toggle" });
  assert.equal(now()[1], "loading");
  void radio.run({ do: "toggle" });
  await opened;
  await settle();
  assert.deepEqual([now(), sound.src], [["节目 1", "paused"], ""]);
});
