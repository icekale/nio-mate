import { locale } from "../../apps/web/i18n.js";

/** 蔚来的时间有的是秒，有的是毫秒 */
export const toMillis = (at: number) => at < 1e11 ? at * 1000 : at;

/**
 * 按一种写法写时间。toLocaleString 每次都重新建一遍格式，约 30 微秒，长列表里很明显；这里只建一次。
 * 电脑换了时区后重建，不然写的还是原来的时区。
 */
export const dateWriter = (options: Intl.DateTimeFormatOptions) => {
  let format: Intl.DateTimeFormat | undefined;
  let zone = 0;
  return (at: number): string => {
    const date = new Date(at), here = new Date().getTimezoneOffset();
    if (Number.isNaN(date.getTime())) return "—";
    if (!format || zone !== here) {
      format = new Intl.DateTimeFormat(locale, options);
      zone = here;
    }
    return format.format(date);
  };
};

const two = (value: number) => String(value).padStart(2, "0");

/** 这一刻在本地是哪一天，写成 2027-01-03 */
export const localDayKey = (at = Date.now()): string => {
  const date = new Date(at);
  return `${date.getFullYear()}-${two(date.getMonth() + 1)}-${two(date.getDate())}`;
};

const thisYear = dateWriter({ month: "long", day: "numeric", weekday: "short" });
const otherYear = dateWriter({ year: "numeric", month: "long", day: "numeric", weekday: "short" });

/** 和 `known` 不是同一年的写上年份；`known` 是前面已经写明的年份，没有就是今年 */
export const dayLabel = (key: string, known = new Date().getFullYear()): string => {
  const [year, month, date] = key.split("-").map(Number);
  return (year === known ? thisYear : otherYear)(new Date(year, month - 1, date).getTime());
};

export const fmtClock = dateWriter({ hour: "2-digit", minute: "2-digit" });
