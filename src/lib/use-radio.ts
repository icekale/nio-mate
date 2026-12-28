import { useEffect, useRef, useState } from "react";
import { coverAt, RadioPlayer, type RadioCommand, type RadioNow } from "./radio";
import type { TrayBridge } from "./tray-bridge";

const RENEW_MS = 10 * 60_000;

/** 键盘的播放键和系统的「正在播放」 */
function mediaKeys(now: RadioNow, player: RadioPlayer) {
  const session = navigator.mediaSession;
  if (!session || !now.current) return;
  const { title, album, cover } = now.current;
  session.metadata = new MediaMetadata({ title, artist: album || "NIO Radio", artwork: cover ? [{ src: coverAt(cover, 300) }] : [] });
  session.playbackState = now.state === "playing" ? "playing" : "paused";
  const going = now.state === "playing" || now.state === "loading";
  session.setActionHandler("play", () => { if (!going) void player.run({ do: "toggle" }); });
  session.setActionHandler("pause", () => { if (going) void player.run({ do: "toggle" }); });
  session.setActionHandler("nexttrack", () => void player.run({ do: "next" }));
}

/** 关掉电台后，系统的「正在播放」里也不留 */
function clearMediaKeys() {
  const session = navigator.mediaSession;
  if (!session) return;
  session.metadata = null;
  session.playbackState = "none";
  for (const key of ["play", "pause", "nexttrack"] as const) session.setActionHandler(key, null);
}

/** 声音只由菜单栏面板的页面播放：面板收起后它仍在，小组件只发指令，所以不会同时响两份 */
export function useRadio(bridge: TrayBridge) {
  const [now, setNow] = useState<RadioNow | null>(null);
  const [shown, setShown] = useState(window.nioRadioShown ?? { panel: false, widget: false });
  const player = useRef<RadioPlayer | null>(null);

  useEffect(() => {
    const radio = new RadioPlayer(new Audio(), next => {
      setNow(next);
      bridge.radioState(next);
      mediaKeys(next, radio);
    });
    player.current = radio;
    window.nioRadioShow = setShown;
    window.nioRadioDo = command => void radio.run(command);
    const timer = window.setInterval(() => void radio.renew(), RENEW_MS);
    return () => { window.clearInterval(timer); void radio.show(false); };
  }, [bridge]);

  const on = shown.panel || shown.widget;
  useEffect(() => {
    void player.current?.show(on);
    if (!on) clearMediaKeys();
  }, [on]);

  return { now, inPanel: shown.panel, run: (command: RadioCommand) => void player.current?.run(command) };
}
