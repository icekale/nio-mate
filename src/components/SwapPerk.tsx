import { perkReview, type PerkUse, type Swap } from "../lib/swap-archive";
import { shanghaiToday } from "../lib/usage";

const money = (value: number) => `¥${value.toLocaleString("zh-CN", { maximumFractionDigits: 0 })}`;
const dayName = (day: string) => `${day.slice(0, 4)} 年 ${Number(day.slice(5, 7))} 月 ${Number(day.slice(8))} 日`;

/** 免费换电的权益和还剩几次，每天从蔚来读取 */
export function SwapPerk({ perk, swaps }: { perk: PerkUse; swaps: Swap[] }) {
  const review = perkReview(swaps, perk);
  return <section className="stat-chart">
    <h2>免费次数</h2>
    <dl className="stat-tiles plain">
      <div><dt>还剩</dt><dd>{perk.left === null ? "不限" : `${perk.left} 次`}</dd>
        {perk.count !== null && <dd className="stat-note">一共 {perk.count} 次{perk.last && `，${dayName(perk.last)}到期`}</dd>}</div>
      <div><dt>{perk.count === null ? "免费换过" : "这一期用了"}</dt><dd>{perk.used} 次</dd>
        {review.saved > 0 && <dd className="stat-note">省了 {money(review.saved)}</dd>}</div>
      {review.city.count > 0 && <div><dt>在市区站花了</dt><dd>{money(review.city.cost)}</dd><dd className="stat-note">{review.city.count} 次，不在服务区的站不能免费</dd></div>}
    </dl>
    {review.early.length > 0 && <p className="stat-note">有 {review.early.length} 次电还剩一半以上就用了免费次数：{review.early
      .map(swap => `${dayName(shanghaiToday(swap.startAt)).slice(7)}剩 ${Math.round(swap.reading!.before.soc)}%，省 ${money(swap.saved!)}`).join("；")}。平均一次能省 {money(review.saved / review.free)}，次数留到电量低时用更划算。</p>}
    <p className="stat-note">来自蔚来 APP 的「{perk.name}」，每天更新。{perk.count !== null && "用免费次数充电也会算进去。"}{perk.other && `最近一次换电用的是「${perk.other}」，不占这里的次数。`}</p>
  </section>;
}
