import { t } from "../../apps/web/i18n.js";
import { useState } from "react";
import { saveChangeEnv, saveVehicleEnv, VEHICLE_POLL_FIELDS, type EnvConfigResponse, type VehicleEnv } from "../lib/env-config";
import { workspaceKey } from "../lib/local-api";
import { CHANGE_POLL_OPTIONS, changePollLabel, DEFAULT_CHANGE_POLL_SEC, intervalsMatter, normalizeVehiclePollEnv, readingPace, toMinutes, toSeconds } from "../lib/poll-schedule";
import { settingSaver } from "../lib/setting-saver";
import { HiddenCompanions } from "./HiddenCompanions";
import { PausedCars } from "./PausedCars";
import type { Tell } from "./SettingsPage";

type Key = "NIO_DRIVE_TRACKING" | "NIO_PAUSED_CARS" | "NIO_VEHICLE_POLL_DRIVING_SEC" | "NIO_VEHICLE_POLL_DAY_SEC" | "NIO_VEHICLE_POLL_NIGHT_SEC";

/** 以分钟填写的一个间隔，离开输入框或按回车时保存 */
function Minutes({ label, sec, onKeep }: { label: string; sec: string; onKeep: (sec: string) => void }) {
  const [text, setText] = useState<string | null>(null);
  const next = text === null ? sec : toSeconds(text);
  return <label className="setting-row"><span>{label}{next === null && <small className="nas-error">{t`请填写分钟数，最短 0.25`}</small>}</span>
    <span className="setting-unit"><input type="number" min="0.25" step="any" inputMode="decimal" value={text ?? toMinutes(sec)}
      onChange={event => setText(event.target.value)}
      onKeyDown={event => { if (event.key === "Enter") event.currentTarget.blur(); }}
      onBlur={() => {
        if (next === null) return;
        // 没有改过就不存，换算成分钟时的零头不会写回去
        if (text !== null && text !== toMinutes(sec)) onKeep(next);
        setText(null);
      }} />{t`分钟`}</span></label>;
}

export function ReadingPanel({ env, tell }: { env: EnvConfigResponse; tell: Tell }) {
  const [draft, setDraft] = useState<VehicleEnv>(() => ({ ...env.vehicle, ...normalizeVehiclePollEnv(env.vehicle) }));
  const [saver] = useState(() => {
    const made = settingSaver<Key>(saveVehicleEnv);
    made.loaded(draft);
    return made;
  });
  const keep = async (key: Key, value: string) => {
    setDraft(prev => ({ ...prev, [key]: value }));
    const kept = await saver.keep(key, value);
    if (!kept) return;
    setDraft(prev => ({ ...prev, [key]: kept.value }));
    tell(kept.error);
    // 边栏和首页标出暂停的车
    if (key !== "NIO_PAUSED_CARS" || kept.error) return;
    if (workspaceKey) parent.postMessage("refresh-state", location.origin);
    else window.dispatchEvent(new Event("nio-cars"));
  };
  const [orders, setOrders] = useState(env.change.NIO_CHANGE_POLL_INTERVAL || String(DEFAULT_CHANGE_POLL_SEC));
  const [ordersSaver] = useState(() => {
    const made = settingSaver<"NIO_CHANGE_POLL_INTERVAL">(saveChangeEnv);
    made.loaded({ NIO_CHANGE_POLL_INTERVAL: orders });
    return made;
  });
  const tracking = draft.NIO_DRIVE_TRACKING !== "0";

  return <div className="settings-cols">
    <div>
      <section>
        <h3>{t`读取车况`}</h3>
        <label className="setting-row">
          <span>{t`记录所有车辆的行程`}<small>{t`关掉后只读取正在看的那辆车，能少问蔚来几次，但短途行程可能漏记`}</small></span>
          <input type="checkbox" role="switch" checked={tracking} onChange={event => void keep("NIO_DRIVE_TRACKING", event.target.checked ? "1" : "0")} />
        </label>
        <div className="setting-row"><span>{t`多久读一次`}<small>{t`${readingPace(draft)}，系统更新期间每 2 分钟`}</small></span></div>
        {intervalsMatter(draft) && VEHICLE_POLL_FIELDS.map(({ key, label }) =>
          <Minutes key={key} label={label} sec={draft[key as Key]} onKeep={sec => void keep(key as Key, sec)} />)}
      </section>
      <section>
        <h3>{t`读取服务订单`}</h3>
        <label className="setting-row">
          <span>{t`自动刷新`}<small>{t`也可以在服务订单页手动刷新`}</small></span>
          <select value={orders} onChange={async event => {
            setOrders(event.target.value);
            const kept = await ordersSaver.keep("NIO_CHANGE_POLL_INTERVAL", event.target.value);
            if (kept) { setOrders(kept.value); tell(kept.error); }
          }}>
            {!CHANGE_POLL_OPTIONS.some(({ sec }) => String(sec) === orders) && <option value={orders}>{changePollLabel(Number(orders))}</option>}
            {CHANGE_POLL_OPTIONS.map(({ sec, label }) => <option key={sec} value={String(sec)}>{label}</option>)}
          </select>
        </label>
      </section>
    </div>
    <div>
      <PausedCars value={draft.NIO_PAUSED_CARS} onChange={value => void keep("NIO_PAUSED_CARS", value)} />
      <HiddenCompanions />
    </div>
  </div>;
}
