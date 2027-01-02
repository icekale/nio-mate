import { keep, readKept } from "./kept-view";
import type { Span } from "./statistics";
import type { TimelineFilter } from "./timeline";

/** 记录时间线上选的时间、类型，和是否列出每条记录。`range` 是 null 时由页面决定看多久；`dates` 是自选日期。`from` 是点柱子之前看的范围 */
export interface TimelineView { kind: TimelineFilter; range: string | null; dates: Span | null; listed: boolean; from: { range: string; dates: Span } | null }

const KEY = "nio-timeline-view";
const FIRST: TimelineView = { kind: "all", range: null, dates: null, listed: true, from: null };

export const readTimelineView = (alone = false): TimelineView => readKept(KEY, FIRST, alone);
export const keepTimelineView = (view: TimelineView, alone = false) => keep(KEY, view, alone);
