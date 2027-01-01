import { t } from "../../apps/web/i18n.js";

/** 改一项存一项：按点击的先后保存，连点时以最后一次为准 */
export function settingSaver<K extends string>(save: (change: Partial<Record<K, string>>) => Promise<void>) {
  let saved: Partial<Record<K, string>> = {};
  let queue: Promise<unknown> = Promise.resolve();
  const latest = new Map<K, symbol>();
  return {
    loaded(values: Partial<Record<K, string>>) { saved = { ...values }; },
    /** 返回现在存着的值；同一项后面又改过时返回 null，由后面那次决定 */
    keep(key: K, value: string): Promise<{ value: string; error?: string } | null> {
      const turn = Symbol();
      latest.set(key, turn);
      const run = queue.then(async () => {
        let error: string | undefined;
        try {
          await save({ [key]: value } as Partial<Record<K, string>>);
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
