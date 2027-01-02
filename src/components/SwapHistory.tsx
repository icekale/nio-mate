import { fromServer, t } from "../../apps/web/i18n.js";
import { everyCar, workspaceKey } from "../lib/local-api";
import { orderCarName, ordersOfCar, ordersPerCar, severalCars, type OrderCar } from "../lib/order-cars";
import { Fragment, useMemo, useState } from "react";
import { DashCard, RowItem, StatusPill } from "./ui";
import { IconSwap } from "./icons";
import {
  analyzeServiceOrders,
  findOrders,
  fmtMoney,
  fmtSwapDate,
  orderAmount,
  orderDetailLines,
  orderLocation,
  orderStatusTone,
  orderTypeLabel,
  orderYears,
  type ChangeResponse,
  type ServiceOrder,
  type ServiceSummary,
} from "../lib/change";
import { ORDER_CARDS, toggleCardVisibility } from "../lib/card-layout";
import { useCardLayout } from "../hooks/useCardLayout";
import { SortableCardGrid, type CardControls } from "./SortableCardGrid";

interface Props {
  data: ChangeResponse;
  /** 旧版单页没有，那里不分车 */
  cars?: OrderCar[];
}

const NO_UPGRADES = ["upgrade_stats"];
/** 先列几笔，点一次再多列几笔 */
const SHOWN = 50;

function OrderTable({ summary, nameOf }: {
  summary: ServiceSummary;
  /** 看所有车时，一笔订单是哪辆车的 */
  nameOf?: (order: ServiceOrder) => string;
}) {
  const [filters, setFilters] = useState({ type: "all", year: 0, text: "" });
  const [shown, setShown] = useState(SHOWN);
  const [expandedNo, setExpandedNo] = useState<string | null>(null);
  const change = (next: Partial<typeof filters>) => { setFilters({ ...filters, ...next }); setShown(SHOWN); };
  const found = useMemo(() => findOrders(summary.orders, filters.year, filters.text), [summary.orders, filters.year, filters.text]);
  const filteredOrders = filters.type === "all" ? found : found.filter(order => order.orderType === filters.type);
  const types = [{ type: "all", label: t`全部`, count: found.length },
    ...summary.byType.map(({ type, label }) => ({ type, label, count: found.filter(order => order.orderType === type).length }))];
  const years = orderYears(summary.orders);
  return (
    <div className="order-table-section">
      <div className="order-find">
        <input type="search" value={filters.text} placeholder={t`搜索地点或订单号`} aria-label={t`搜索地点或订单号`} onChange={event => change({ text: event.target.value })} />
        {years.length > 1 && <select value={filters.year} aria-label={t`年份`} onChange={event => change({ year: Number(event.target.value) })}>
          <option value={0}>{t`全部时间`}</option>
          {years.map(year => <option key={year} value={year}>{t`${year} 年`}</option>)}
        </select>}
      </div>
      <div className="order-type-chips order-type-chips-in-card" role="group" aria-label={t`类型`}>
        {types.map(({ type, label, count }) => (
          <button
            key={type}
            type="button"
            aria-pressed={filters.type === type}
            className={`order-type-chip ${filters.type === type ? "order-type-chip-active" : ""}`}
            onClick={() => change({ type })}
          >
            {label} {count}
          </button>
        ))}
      </div>
      {!filteredOrders.length && <p className="muted" role="status">{summary.orders.length ? t`没有符合条件的订单` : t`还没有订单`}</p>}
      {filteredOrders.length > 0 && <div className="swap-table-wrap">
        <table className="swap-table">
          <thead>
            <tr>
              <th>{t`时间`}</th>
              {nameOf && <th>{t`车辆‖订单`}</th>}
              <th>{t`类型`}</th>
              <th>{t`地点 / 详情`}</th>
              <th>{t`状态`}</th>
              <th>{t`金额`}</th>
            </tr>
          </thead>
          <tbody>
            {filteredOrders.slice(0, shown).map((order) => {
              const expanded = expandedNo === order.orderNo;
              const details = orderDetailLines(order);
              return (
                <Fragment key={order.orderNo}>
                  <tr
                    className={details.length > 0 ? "swap-table-row swap-table-row-clickable" : "swap-table-row"}
                    onClick={details.length > 0 ? () => setExpandedNo(expanded ? null : order.orderNo) : undefined}
                  >
                    <td className="swap-table-time">{fmtSwapDate(order.createTime)}</td>
                    {nameOf && <td className="swap-table-car">{nameOf(order)}</td>}
                    <td className="swap-table-type">
                      <StatusPill tone="neutral">{orderTypeLabel(order)}</StatusPill>
                    </td>
                    <td className="swap-table-station">
                      {/* 整行都能点；按钮给键盘和读屏软件用，点它时由这一行处理 */}
                      {details.length > 0
                        ? <button type="button" className="order-open" aria-expanded={expanded}>{orderLocation(order)}</button>
                        : orderLocation(order)}
                    </td>
                    <td className="swap-table-status">
                      <StatusPill tone={orderStatusTone(order)}>{fromServer(order.orderStatusName)}</StatusPill>
                    </td>
                    <td className="swap-table-price">{orderAmount(order)}</td>
                  </tr>
                  {expanded && details.length > 0 && (
                    <tr className="swap-table-detail-row">
                      <td colSpan={nameOf ? 6 : 5}>
                        <div className="order-detail-grid">
                          {details.map((d) => (
                            <div key={`${order.orderNo}-${d.label}-${d.value}`} className="order-detail-item">
                              <span className="order-detail-label">{d.label}</span>
                              <span className="order-detail-value">{d.value}</span>
                            </div>
                          ))}
                        </div>
                      </td>
                    </tr>
                  )}
                </Fragment>
              );
            })}
          </tbody>
        </table>
      </div>}
      {filteredOrders.length > shown && <button type="button" className="btn order-more" onClick={() => setShown(shown + SHOWN)}>{t`再列 ${Math.min(SHOWN, filteredOrders.length - shown)} 笔，共 ${filteredOrders.length} 笔`}</button>}
      {filteredOrders.length > 0 && <p className="muted swap-table-hint">{t`点一笔订单，可以看订单号、费用明细等详情`}</p>}
    </div>
  );
}

/** 列出的是哪辆车的订单；选单台车时，写明账号里还有几笔不在这里 */
function whoseOrders(data: ChangeResponse, cars: OrderCar[], shown: number): string {
  const orders = data.resultData.data, car = cars.find(item => item.shown);
  if (!car || !severalCars(cars) && !car.former) return t`当前账号共 ${shown} 笔订单`;
  if (everyCar()) {
    const { counts, unnamed } = ordersPerCar(orders, cars);
    return t`所有车共 ${shown} 笔订单：${counts.map(([name, count]) => t`${name} ${count} 笔`).join(t`，`)}${unnamed ? t`，${unnamed} 笔没写是哪辆车` : ""}`;
  }
  const listed = new Set(cars.filter(item => !item.former).map(item => item.id));
  const others = car.former ? 0 : orders.filter(order => !listed.has(order.vehicleId?.trim() ?? "")).length;
  return t`${car.name} 共 ${shown} 笔订单${others ? t`。账号里还有 ${others} 笔不属于现在的车，选「所有车」能看到` : ""}`;
}

export function SwapHistory({ data, cars = [] }: Props) {
  const [layout, updateLayout] = useCardLayout("orders", ORDER_CARDS);
  const apart = severalCars(cars);
  const summary = useMemo(() => analyzeServiceOrders(apart && !everyCar()
    ? { ...data, resultData: { ...data.resultData, data: ordersOfCar(data.resultData.data, cars) } } : data), [data, cars, apart]);
  // Mac 和网页版已有页面标题，不再套一层可以收起的外框
  const page = Boolean(window.nioAccount || workspaceKey);
  const [ordersOpen, setOrdersOpen] = useState(page);

  const hideCard = (id: string) => updateLayout(toggleCardVisibility(layout, id));

  const renderCard = (id: string, controls: CardControls) => {
    const chrome = {
      dragHandleProps: controls.dragHandleProps,
      dragListeners: controls.dragListeners,
      onHide: () => hideCard(id),
    };

    switch (id) {
      case "order_overview":
        return (
          <DashCard
            icon={<IconSwap />}
            title={t`订单概览`}
            badge={<StatusPill tone="neutral">{t`${summary.total} 笔`}</StatusPill>}
            {...chrome}
          >
            <RowItem label={t`最近订单`} value={summary.lastOrderTime ? fmtSwapDate(summary.lastOrderTime) : "—"} />
            {summary.byType.slice(0, 4).map((type) => (
              <RowItem key={type.type} label={type.label} value={t`${type.count} 笔`} />
            ))}
          </DashCard>
        );

      case "upgrade_stats":
        return (
          <DashCard
            icon={<IconSwap />}
            title={t`灵活升级`}
            badge={<StatusPill tone="success">{t`${summary.upgradeCompleted} 次完成`}</StatusPill>}
            {...chrome}
          >
            <RowItem label={t`日租`} value={t`${summary.upgradeDayCount} 笔`} />
            <RowItem label={t`月租`} value={t`${summary.upgradeMonthCount} 笔`} />
            <RowItem label={t`花费`} value={fmtMoney(summary.upgradeSpent)} />
          </DashCard>
        );

      default:
        return null;
    }
  };

  const typeSummary =
    summary.byType.length > 0 ? summary.byType.map((t) => `${t.label} ${t.count}`).join(" · ") : "";

  return (
    <section className={page ? "swap-section swap-page" : "swap-section"}>
      {!page && <button
        type="button"
        className={`swap-section-toggle${ordersOpen ? " open" : ""}`}
        aria-expanded={ordersOpen}
        onClick={() => setOrdersOpen((v) => !v)}
      >
        <span className="swap-section-toggle-main">
          <h2>{t`服务订单`}</h2>
          <span className="muted">{t`共 ${summary.total} 笔${typeSummary ? ` · ${typeSummary}` : ""}`}</span>
        </span>
        <span className="drawer-summary-meta">{ordersOpen ? t`收起` : t`全部订单`}</span>
      </button>}

      {ordersOpen && (
        <div className="swap-section-body">
          <p className="muted swap-section-source">{page ? whoseOrders(data, cars, summary.total) : t`当前账号的订单记录`}</p>

          <OrderTable summary={summary} nameOf={apart && everyCar() ? order => orderCarName(order, cars) ?? "—" : undefined} />

          <SortableCardGrid
            layout={layout}
            collapsed={summary.upgradeCount > 0 ? undefined : NO_UPGRADES}
            onLayoutChange={updateLayout}
            className="dash-grid swap-grid"
          >
            {renderCard}
          </SortableCardGrid>
        </div>
      )}
    </section>
  );
}
