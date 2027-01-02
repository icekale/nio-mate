import type { PosterTheme } from "../../apps/web/modules/poster.js";
import { keep, readKept } from "./kept-view";
import type { TrailStyle } from "./posters";
import type { TrailView } from "./trails";

export type AchievementsTab = "year" | "badges" | "poster";
export type PosterKind = "recap" | "trails" | "type";
/** 「成就与海报」上选的。年度回顾和海报看同一年，`year` 是 null 时由页面决定看哪一年；`all` 是海报上选了「全部」；
 *  没选过样式和颜色时按页面的皮肤 */
export interface AchievementsView {
  tab: AchievementsTab; year: string | null; all: boolean;
  kind: PosterKind; theme: PosterTheme | null; trailStyle: TrailStyle | null; area: TrailView;
}

const KEY = "nio-achievements-view";
const FIRST: AchievementsView = { tab: "year", year: null, all: false, kind: "recap", theme: null, trailStyle: null, area: "city" };

export const readAchievementsView = (alone = false): AchievementsView => readKept(KEY, FIRST, alone);
export const keepAchievementsView = (view: AchievementsView, alone = false) => keep(KEY, view, alone);
