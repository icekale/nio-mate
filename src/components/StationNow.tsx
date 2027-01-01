import { t } from "../../apps/web/i18n.js";
import { say } from "../lib/say";
import { useState } from "react";
import { getJson } from "../lib/battery";
import type { StationLive } from "../lib/swap-archive";
import { fmtTime } from "../lib/vehicle";
import { useLoaded } from "./SimpleCharts";

function Kinds({ kinds }: { kinds: StationLive["kinds"] }) {
  return <ul>{kinds.map(kind => <li key={kind.name + kind.size}>
    <span>{kind.name}{kind.size && ` ${kind.size}`}</span><small>{say`${kind.ready} / ${kind.total} 块可用${kind.next && t`，最快${kind.next}`}`}</small></li>)}</ul>;
}

/** 一座站现在的电池和排队，打开时读一次。换过电的站用站名，地图上的站用编号 */
export function StationNow({ station, number }: { station?: string; number?: string }) {
  const query = number ? `number=${encodeURIComponent(number)}` : `station=${encodeURIComponent(station ?? "")}`;
  const [asked, setAsked] = useState(0);
  const { data, error } = useLoaded(() => getJson<StationLive>(`/api/station-live?${query}`, "live"), query, asked);
  const own = data?.kinds.filter(kind => kind.fits !== false) ?? [], others = data?.kinds.filter(kind => kind.fits === false) ?? [];
  const unnamed = data?.unnamed ?? 0;
  if (!data && !error) return <p className="stat-note" role="status">{t`正在读取现在的电池…`}</p>;
  return <div className="station-now">
    {error ? <p className="problem" role="alert">{error}</p> : data && <>
      <dl className="place-facts">
        <div><dt>{t`这辆车可用`}</dt><dd>{t`${data.ready} / ${data.total} 块`}</dd></div>
        <div><dt>{t`正在排队`}</dt><dd>{t`${data.waiting} 辆`}</dd></div>
        <div><dt>{t`正在前往`}</dt><dd>{t`${data.coming} 辆`}</dd></div>
      </dl>
      {own.length > 0 && <Kinds kinds={own} />}
      {(others.length > 0 || unnamed > 0) && <>
        <h4>{t`不适合这辆车的`}</h4>
        {others.length > 0 && <Kinds kinds={others} />}
        {unnamed > 0 && <p className="stat-note">{t`${others.length > 0 ? t`另有` : t`有`} ${unnamed} 块认不出型号。`}</p>}
      </>}
    </>}
    <p className="stat-note">{data && !error && t`${fmtTime(data.at)} 的情况`}
      <button type="button" className="timeline-preset" onClick={() => setAsked(count => count + 1)}>{error ? t`重试` : t`刷新`}</button></p>
  </div>;
}
