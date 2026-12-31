import { useState } from "react";
import { getJson } from "../lib/battery";
import type { StationLive } from "../lib/swap-archive";
import { fmtTime } from "../lib/vehicle";
import { useLoaded } from "./SimpleCharts";

/** 一座站现在的电池和排队，打开时读一次。换过电的站用站名，地图上的站用编号 */
export function StationNow({ station, number }: { station?: string; number?: string }) {
  const query = number ? `number=${encodeURIComponent(number)}` : `station=${encodeURIComponent(station ?? "")}`;
  const [asked, setAsked] = useState(0);
  const { data, error } = useLoaded(() => getJson<StationLive>(`/api/station-live?${query}`, "live"), query, asked);
  if (!data && !error) return <p className="stat-note" role="status">正在读取现在的电池…</p>;
  return <div className="station-now">
    {error ? <p className="problem" role="alert">{error}</p> : data && <>
      <dl className="place-facts">
        <div><dt>可用电池</dt><dd>{data.ready} / {data.total} 块</dd></div>
        <div><dt>正在排队</dt><dd>{data.waiting} 辆</dd></div>
        <div><dt>正在前往</dt><dd>{data.coming} 辆</dd></div>
      </dl>
      {data.kinds.length > 0 && <ul>{data.kinds.map(kind => <li key={kind.name + kind.size}>
        <span>{kind.name}{kind.size && ` ${kind.size}`}</span><small>{kind.ready} / {kind.total} 块可用{kind.next && `，最快${kind.next}`}</small></li>)}</ul>}
    </>}
    <p className="stat-note">{data && !error && `${fmtTime(data.at)} 的情况，只算适合这辆车的电池。`}
      <button type="button" className="timeline-preset" onClick={() => setAsked(count => count + 1)}>{error ? "重试" : "刷新"}</button></p>
  </div>;
}
