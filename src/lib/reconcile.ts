import { locale, t } from "../../apps/web/i18n.js";
import { localDayKey } from "./date-utils";

/** 本应用的数字，和蔚来的 */
export interface Pair { here: number; nio: number }
export type Compared = "km" | "swaps" | "charge";

/** 服务器查到的原因，逐条的意思见 docs/contracts/http-api.md */
export type Why =
  | { kind: "across" }
  | { kind: "gap"; from: number; to: number; km: number }
  | { kind: "unordered"; at: number; kwh: number }
  | { kind: "alone"; count: number }
  | { kind: "uncounted"; here: number; nio: number }
  | { kind: "parked"; days: number }
  | { kind: "since"; day: string };
export interface Difference { of: Compared; why: Why[] }

/** 一个过完的月；没有可比的为 null */
export interface MonthCheck extends Record<Compared, Pair | null> {
  month: string;
  /** 这里不知道那个月的充电时，蔚来记的度数 */
  charged: number | null;
  differences: Difference[];
}

/** 全部换电和充电订单 */
export interface OrderCheck {
  orders: number;
  paid: number;
  /** 没有记上的订单的下单时间 */
  missing: number[];
  /** 车主改过花费的次数，和一共比订单多多少 */
  changed: number;
  changedBy: number;
  /** 还没读到实付、先按原价算的 */
  unsettled: number;
  /** 付过钱的充电订单 */
  charges: number;
  chargesPaid: number;
}

const number = (value: number, digits = 0) => value.toLocaleString(locale, { maximumFractionDigits: digits });
const money = (value: number) => `¥${value.toLocaleString(locale, { minimumFractionDigits: 2, maximumFractionDigits: 2 })}`;
const fullDay = (day: string) => t`${day.slice(0, 4)} 年 ${Number(day.slice(5, 7))} 月 ${Number(day.slice(8))} 日`;
const shortDay = (day: string) => t`${Number(day.slice(5, 7))} 月 ${Number(day.slice(8))} 日`;
export const monthName = (month: string) => t`${month.slice(0, 4)} 年 ${Number(month.slice(5))} 月`;

export const COMPARED: Record<Compared, { name: string; text: (value: number) => string }> = {
  km: { name: t`里程`, text: value => `${number(value)} km` },
  swaps: { name: t`换电`, text: value => t`${number(value)} 次` },
  charge: { name: t`充电`, text: value => `${number(value)} kWh` },
};
const KINDS = Object.keys(COMPARED) as Compared[];

/** 能比的月份加起来，两边都是 0 的不列 */
export function totals(checks: MonthCheck[]): Array<Pair & { of: Compared; since: string }> {
  return KINDS.flatMap(of => {
    const rows = checks.filter(check => check[of]);
    const sum = (side: keyof Pair) => rows.reduce((total, check) => total + check[of]![side], 0);
    const [here, nio] = [sum("here"), sum("nio")];
    return here || nio ? [{ of, since: rows[0].month, here, nio }] : [];
  });
}

/** 蔚来的合计，和差多少 */
export function beside({ of, here, nio }: Pair & { of: Compared }): string {
  const text = COMPARED[of].text(nio);
  if (text === COMPARED[of].text(here)) return t`蔚来也是 ${text}`;
  if (of === "swaps") return t`蔚来 ${text}`;
  const percent = Math.abs(here - nio) / Math.max(here, nio) * 100;
  return percent < 0.1 ? t`蔚来 ${text}，相差不到 0.1%` : t`蔚来 ${text}，相差 ${number(percent, 1)}%`;
}

/** 在哪几天，写前三天 */
function days(times: number[], name: (day: string) => string): string {
  const all = [...new Set(times.map(at => localDayKey(at)))];
  return all.slice(0, 3).map(name).join(t`、`) + (all.length > 3 ? t`等 ${all.length} 天` : "");
}

export function reason({ of, why }: Difference): string {
  const pick = <K extends Why["kind"]>(kind: K) => why.filter((row): row is Extract<Why, { kind: K }> => row.kind === kind);
  const [first] = why;
  switch (first?.kind) {
    case "across":
      return of === "km" ? t`有一次行程跨过月底，两边算在不同的月份。` : of === "swaps" ? t`有一次换电在月底，两边算在不同的月份。` : t`有一次充电跨过月底，两边算在不同的月份。`;
    case "gap": {
      const gaps = pick("gap");
      return t`里程表显示 ${days(gaps.map(gap => gap.from), shortDay)}还开了 ${number(gaps.reduce((sum, gap) => sum + gap.km, 0))} km，蔚来的行程列表里没有。`;
    }
    case "unordered":
      return t`${days(pick("unordered").map(swap => swap.at), shortDay)}的电量像换过电一样突然变多，但账号里没有订单，可能是用别的账号下的单。`;
    case "alone": return t`有 ${first.count} 次换电没有对应的订单。`;
    case "uncounted": return t`按电量变化充了 ${first.here} 次，蔚来的月报只记了 ${first.nio} 次。`;
    case "parked": return t`充电前后停了 ${first.days} 天，停着时用掉又充回来的电这里算不出来。`;
    case "since": return t`${shortDay(first.day)}以前的充电这里不知道。`;
    default: return t`原因还查不出来。`;
  }
}

export function ordersText({ orders, paid, missing, changed, changedBy, unsettled, charges, chargesPaid }: OrderCheck): string {
  return [
    !orders ? "" : missing.length ? t`${orders} 笔换电订单里有 ${missing.length} 笔没有记上（${days(missing, fullDay)}）。` : t`${orders} 笔换电订单都记上了，实付合计 ${money(paid)}。`,
    changed ? t`其中 ${changed} 笔的花费你改过，合计比订单${changedBy < 0 ? t`少` : t`多`} ${money(Math.abs(changedBy))}。` : "",
    unsettled ? t`有 ${unsettled} 笔还没读到实付，先按原价算。` : "",
    charges ? t`${charges} 笔充电订单的实付 ${money(chargesPaid)} 也算进了花费。` : "",
  ].join("");
}
