import { fromServer, t } from "../../apps/web/i18n.js";
import { useMemo, useState, type ReactNode } from "react";
import { useCardLayout } from "../hooks/useCardLayout";
import { toggleCardVisibility } from "../lib/card-layout";
import {
  analyzeServiceOrders, findOrders, fmtMoney, fmtSwapDate, orderAmount, orderDetailLines, orderLocation, orderStatusTone, orderTypeLabel, orderYears,
  type ChangeResponse, type ServiceOrder, type ServiceSummary,
} from "../lib/change";
import { everyCar } from "../lib/local-api";
import { orderCarName, ordersOfCar, ordersPerCar, severalCars, type OrderCar } from "../lib/order-cars";
import { IconSwap } from "./icons";
import { CardGrid } from "./SortableCards";
import { DashCard, RowItem, StatusPill } from "./ui";

/** 先列几笔，点一次再多列几笔 */
const PAGE = 50;

/** 一笔订单。有详情的整行都能点；按钮给键盘和读屏软件用，点它时也由这一行处理 */
function OrderRow({ order, car, open, onToggle }: {
  order: ServiceOrder;
  /** 看所有车时，是哪辆车的 */
  car?: string;
  open: boolean;
  onToggle: () => void;
}) {
  const details = orderDetailLines(order), place = orderLocation(order), more = details.length > 0;
  return <>
    <tr className={"swap-table-row" + (more ? " swap-table-row-clickable" : "")} onClick={more ? onToggle : undefined}>
      <td className="swap-table-time">{fmtSwapDate(order.createTime)}</td>
      {car !== undefined && <td className="swap-table-car">{car}</td>}
      <td className="swap-table-type"><StatusPill>{orderTypeLabel(order)}</StatusPill></td>
      <td className="swap-table-station">{more ? <button type="button" className="order-open" aria-expanded={open}>{place}</button> : place}</td>
      <td className="swap-table-status"><StatusPill tone={orderStatusTone(order)}>{fromServer(order.orderStatusName)}</StatusPill></td>
      <td className="swap-table-price">{orderAmount(order)}</td>
    </tr>
    {open && more && <tr className="swap-table-detail-row"><td colSpan={car === undefined ? 5 : 6}>
      <div className="order-detail-grid">
        {details.map(({ label, value }) => <div key={label + value} className="order-detail-item">
          <span className="order-detail-label">{label}</span><span className="order-detail-value">{value}</span>
        </div>)}
      </div>
    </td></tr>}
  </>;
}

function OrderTable({ summary: { orders, byType }, carOf }: { summary: ServiceSummary; carOf?: (order: ServiceOrder) => string }) {
  const [{ type, year, text }, setFilters] = useState({ type: "", year: 0, text: "" });
  const [limit, setLimit] = useState(PAGE);
  const [opened, setOpened] = useState("");
  const filter = (next: Partial<{ type: string; year: number; text: string }>) => { setFilters({ type, year, text, ...next }); setLimit(PAGE); };
  const years = useMemo(() => orderYears(orders), [orders]);
  const found = useMemo(() => findOrders(orders, year, text), [orders, year, text]);
  const ofType = (wanted: string) => wanted ? found.filter(order => order.orderType === wanted) : found;
  const listed = ofType(type), left = listed.length - limit;
  return <div className="order-table-section">
    <div className="order-find">
      <input type="search" value={text} placeholder={t`搜索地点或订单号`} aria-label={t`搜索地点或订单号`} onChange={event => filter({ text: event.target.value })} />
      {years.length > 1 && <select value={year} aria-label={t`年份`} onChange={event => filter({ year: Number(event.target.value) })}>
        <option value={0}>{t`全部时间`}</option>
        {years.map(each => <option key={each} value={each}>{t`${each} 年`}</option>)}
      </select>}
    </div>
    <div className="order-type-chips order-type-chips-in-card" role="group" aria-label={t`类型`}>
      {[{ type: "", label: t`全部` }, ...byType].map(({ type: id, label }) => <button key={id} type="button" aria-pressed={type === id}
        className={`order-type-chip ${type === id ? "order-type-chip-active" : ""}`} onClick={() => filter({ type: id })}>{label} {ofType(id).length}</button>)}
    </div>
    {!listed.length ? <p className="muted" role="status">{orders.length ? t`没有符合条件的订单` : t`还没有订单`}</p> : <>
      <div className="swap-table-wrap"><table className="swap-table">
        <thead><tr>
          <th>{t`时间`}</th>{carOf && <th>{t`车辆‖订单`}</th>}<th>{t`类型`}</th><th>{t`地点 / 详情`}</th><th>{t`状态`}</th><th>{t`金额`}</th>
        </tr></thead>
        <tbody>{listed.slice(0, limit).map(order => <OrderRow key={order.orderNo} order={order} car={carOf?.(order)} open={opened === order.orderNo}
          onToggle={() => setOpened(opened === order.orderNo ? "" : order.orderNo)} />)}</tbody>
      </table></div>
      {left > 0 && <button type="button" className="btn order-more" onClick={() => setLimit(limit + PAGE)}>{t`再列 ${Math.min(PAGE, left)} 笔，共 ${listed.length} 笔`}</button>}
      <p className="muted swap-table-hint">{t`点一笔订单，可以看订单号、费用明细等详情`}</p>
    </>}
  </div>;
}

/** 列出的是哪辆车的订单；选单台车时，写明账号里还有几笔不在这里 */
function whoseOrders(orders: ServiceOrder[], cars: OrderCar[], shown: number): string {
  const car = cars.find(item => item.shown);
  if (!car || !severalCars(cars) && !car.former) return t`当前账号共 ${shown} 笔订单`;
  if (everyCar()) {
    const { counts, unnamed } = ordersPerCar(orders, cars);
    return t`所有车共 ${shown} 笔订单：${counts.map(([name, count]) => t`${name} ${count} 笔`).join(t`，`)}${unnamed ? t`，${unnamed} 笔没写是哪辆车` : ""}`;
  }
  const present = new Set(cars.filter(item => !item.former).map(item => item.id));
  const others = car.former ? 0 : orders.filter(order => !present.has(order.vehicleId?.trim() ?? "")).length;
  return t`${car.name} 共 ${shown} 笔订单${others ? t`。账号里还有 ${others} 笔不属于现在的车，选「所有车」能看到` : ""}`;
}

/** 表格下面的两张卡片 */
function OrderCards({ summary }: { summary: ServiceSummary }) {
  const [layout, setLayout] = useCardLayout("orders");
  const count = (orders: number) => t`${orders} 笔`;
  const cards: Record<string, { title: string; badge: ReactNode; rows: [label: string, value: string][] }> = {
    order_overview: {
      title: t`订单概览`, badge: <StatusPill>{count(summary.total)}</StatusPill>,
      rows: [[t`最近订单`, summary.lastOrderTime ? fmtSwapDate(summary.lastOrderTime) : "—"], ...summary.byType.slice(0, 4).map(type => [type.label, count(type.count)] as [string, string])],
    },
    upgrade_stats: {
      title: t`灵活升级`, badge: <StatusPill tone="success">{t`${summary.upgradeCompleted} 次完成`}</StatusPill>,
      rows: [[t`日租`, count(summary.upgradeDayCount)], [t`月租`, count(summary.upgradeMonthCount)], [t`花费`, fmtMoney(summary.upgradeSpent)]],
    },
  };
  // 没有升级过电池的不列第二张
  return <CardGrid layout={layout} onLayout={setLayout} skip={summary.upgradeCount ? [] : ["upgrade_stats"]} className="dash-grid swap-grid">
    {(id, handle) => <DashCard icon={<IconSwap />} title={cards[id].title} badge={cards[id].badge} tools={{ handle, onHide: () => setLayout(toggleCardVisibility(layout, id)) }}>
      {cards[id].rows.map(([label, value]) => <RowItem key={label} label={label} value={value} />)}
    </DashCard>}
  </CardGrid>;
}

/** 服务订单 */
export function SwapHistory({ data, cars }: { data: ChangeResponse; cars: OrderCar[] }) {
  const several = severalCars(cars), every = everyCar(), all = data.resultData.data;
  const summary = useMemo(() => analyzeServiceOrders(several && !every ? ordersOfCar(all, cars) : all), [all, cars, several, every]);
  return <section className="swap-section swap-page"><div className="swap-section-body">
    <p className="muted swap-section-source">{whoseOrders(all, cars, summary.total)}</p>
    <OrderTable summary={summary} carOf={several && every ? order => orderCarName(order, cars) ?? "—" : undefined} />
    <OrderCards summary={summary} />
  </div></section>;
}
