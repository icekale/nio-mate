import type { ReactNode } from "react";

export interface RewardItem {
  key: string;
  title: string;
  /** 小字，几项之间用 · 隔开 */
  notes: (string | 0 | false | null | undefined)[];
  /** 右边，通常是奖励 */
  side?: ReactNode;
}

/** 福利页里的一行行任务和奖品 */
export function RewardList({ items }: { items: RewardItem[] }) {
  return <ul className="reward-list">
    {items.map(({ key, title, notes, side }) => {
      const note = notes.filter(Boolean).join(" · ");
      return <li key={key}>
        <div><span>{title}</span>{note && <small>{note}</small>}</div>
        {side && <b>{side}</b>}
      </li>;
    })}
  </ul>;
}
