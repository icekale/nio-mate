import { t } from "../../apps/web/i18n.js";
import { may } from "../../apps/web/access.js";
import { recentView } from "../../apps/web/recent.js";
import type { PageId } from "../../apps/web/nav.js";
import { getJson } from "../lib/battery";
import type { Dispatch } from "../lib/dispatch";
import { localFetch } from "../lib/local-api";
import type { NioCar } from "../lib/nio-account";
import type { SwapArchive } from "../lib/swap-archive";

const or = <T,>(job: Promise<T>) => job.catch(() => null);

/** 首页除车况以外要读的；没读到的是 null */
export async function loadRecent() {
  const all = may("all");
  const list = (path: string, key: string) => all ? or(getJson<unknown>(path, key)) : null;
  const [dispatch, tray, drives, energy, stats, archive] = await Promise.all([
    or(getJson<Dispatch>("/api/dispatch", "dispatch")), or(localFetch("/api/tray").then(res => res.ok ? res.json() : null)),
    list("/api/drives?limit=1", "drives"), list("/api/energy-sessions?limit=1", "sessions"), list("/api/statistics", "statistics"),
    all ? or(getJson<SwapArchive>("/api/swap-archive", "archive")) : null,
  ]);
  return { dispatch, tray, drives, energy, stats, perk: archive?.perk };
}

/** 最近动态、本月用车和每辆车该不该充，文字和网页版首页一样 */
export function RecentRows({ cars, data, navigate }: { cars: NioCar[]; data: object | null; navigate: (page: PageId) => void }) {
  const view = recentView({ vehicles: cars }, data ?? {}, Date.now());
  const rows = (list: Array<[string, string]>) => <dl>{list.map(([label, value], i) => <div key={i}><dt>{label}</dt><dd>{value}</dd></div>)}</dl>;
  const head = (title: string, page: PageId, label: string) => <h3>{title}<button onClick={() => navigate(page)}>{label}</button></h3>;
  return <div className="vehicle-groups">
    {may("all") && <section>{head(t`最近动态`, "timeline", t`记录时间线`)}{rows(view.latest)}</section>}
    {may("all") && <section>{head(t`本月用车`, "stats", t`统计总览`)}{rows(view.month)}</section>}
    {view.cars.length > 0 && <section>{head(view.title, "dispatch", t`车辆调度`)}
      <dl>{view.cars.map((car, i) => <div key={i}><dt>{car.name}{car.tag && <b className="plan-tag" data-tone={car.tone}>{car.tag}</b>}</dt><dd>{car.value}</dd></div>)}</dl>
    </section>}
  </div>;
}
