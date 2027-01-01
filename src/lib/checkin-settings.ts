import { t } from "../../apps/web/i18n.js";
import type { VehicleEnv } from "./env-config";

/** 签到页上改了就保存的项 */
export type CheckinKey =
  | "NIO_CHECKIN_AUTO"
  | "NIO_CHECKIN_RANDOM"
  | "NIO_RADIO_CHECKIN_AUTO"
  | "NIO_WELFARE_AUTO_COMPENSATE"
  | "NIO_WELFARE_AUTO_CLAIM"
  | "NIO_WELFARE_AUTO_CLAIM_CENTER"
  | "NIO_WELFARE_AUTO_BROWSE"
  | "NIO_WELFARE_AUTO_DAILY"
  | "NIO_LANDING_BOX_AUTO_OPEN"
  | "NIO_GROUP_BOX_AUTO_RECEIVE"
  | "NIO_GROUP_BOX_LINKS"
  | "NIO_ACTIVITY_AUTO_CHECKIN"
  | "NIO_ACTIVITY_IDS"
  | "NIO_MYSTERY_BOX_AUTO_OPEN"
  | "NIO_MYSTERY_BOX_CHANNEL"
  | "NIO_MYSTERY_BOX_BLACKBOX"
  | "NIO_ONVO_DAILY_AUTO"
  | "NIO_ONVO_AUTO_CLAIM"
  | "NIO_FIREFLY_CHECKIN_AUTO"
  | "NIO_FIREFLY_BROWSE_AUTO";

/** 按点击的先后一项一项保存，连点时以最后一次为准 */
export function checkinSaver(save: (change: Partial<VehicleEnv>) => Promise<void>) {
  let saved: Partial<VehicleEnv> = {};
  let queue: Promise<unknown> = Promise.resolve();
  const latest = new Map<CheckinKey, symbol>();
  return {
    loaded(vehicle: Partial<VehicleEnv>) { saved = { ...vehicle }; },
    /** 返回现在存着的值；同一项后面又改过时返回 null，由后面那次决定 */
    keep(key: CheckinKey, value: string): Promise<{ value: string; error?: string } | null> {
      const turn = Symbol();
      latest.set(key, turn);
      const run = queue.then(async () => {
        let error: string | undefined;
        try {
          await save({ [key]: value });
          saved[key] = value;
        } catch (err) {
          error = err instanceof Error ? err.message : t`保存失败`;
        }
        return latest.get(key) === turn ? { value: saved[key] ?? "", error } : null;
      });
      queue = run;
      return run;
    },
  };
}
