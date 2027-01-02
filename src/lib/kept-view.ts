/** 页面上选的时间、类型这些：切到别的页面再回来时，仍是上次选的。网页版换页会重新载入，所以记在这个标签页里，关掉就没有了。
 *  看老伙伴时（`alone`）分开记：它的「今天」停在最后一天 */
const place = (key: string, alone: boolean) => alone ? key + "-companion" : key;

export function readKept<T extends object>(key: string, first: T, alone = false): T {
  try {
    return { ...first, ...JSON.parse(sessionStorage.getItem(place(key, alone)) ?? "{}") as Partial<T> };
  } catch { return first; }
}
export function keep(key: string, view: object, alone = false): void {
  try { sessionStorage.setItem(place(key, alone), JSON.stringify(view)); } catch { /* 这次打开仍然生效 */ }
}
