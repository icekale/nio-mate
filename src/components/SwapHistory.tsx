import { fromServer, t } from "../../apps/web/i18n.js";
import { everyCar, workspaceKey } from "../lib/local-api";
import { orderCarName, ordersOfCar, ordersPerCar, severalCars, type OrderCar } from "../lib/order-cars";
import { Fragment, useMemo, useState } from "react";
import { DashCard, RowItem, StatusPill } from "./ui";
import { IconSwap } from "./icons";
import {
  analyzeServiceOrders,
  fmtMoney,
  fmtSwapDate,
  orderAmount,
  orderDetailLines,
  orderLocation,
  orderStatusTone,
  orderTypeLabel,
  type ChangeResponse,
  type ServiceOrder,
} from "../lib/change";
import { ORDER_CARDS, toggleCardVisibility } from "../lib/card-layout";
import { useCardLayout } from "../hooks/useCardLayout";
import { SortableCardGrid, type CardControls } from "./SortableCardGrid";

interface Props {
  data: ChangeResponse;
  /** 旧版单页没有，那里不分车 */
  cars?: OrderCar[];
}

function OrderTableSection({
  summary,
  filteredOrders,
  typeFilter,
  setTypeFilter,
  expandedNo,
  setExpandedNo,
  nameOf,
}: {
  summary: ReturnType<typeof analyzeServiceOrders>;
  filteredOrders: ReturnType<typeof analyzeServiceOrders>["orders"];
  typeFilter: string;
  setTypeFilter: (v: string) => void;
  expandedNo: string | null;
  setExpandedNo: (v: string | null) => void;
  /** 看所有车时，一笔订单是哪辆车的 */
  nameOf?: (order: ServiceOrder) => string;
}) {
  return (
    <div className="order-table-section">
      <div className="order-type-chips order-type-chips-in-card">
        <button
          type="button"
          className={`order-type-chip ${typeFilter === "all" ? "order-type-chip-active" : ""}`}
          onClick={() => setTypeFilter("all")}
        >{t`全部 ${summary.total}`}</button>
        {summary.byType.map((t) => (
          <button
            key={t.type}
            type="button"
            className={`order-type-chip ${typeFilter === t.type ? "order-type-chip-active" : ""}`}
            onClick={() => setTypeFilter(t.type)}
          >
            {t.label} {t.count}
          </button>
        ))}
      </div>
      <div className="swap-table-wrap">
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
            {filteredOrders.map((order) => {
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
      </div>
      <p className="muted swap-table-hint">{t`点一笔订单，可以看订单号、费用明细等详情`}</p>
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
  const [typeFilter, setTypeFilter] = useState<string>("all");
  const [expandedNo, setExpandedNo] = useState<string | null>(null);
  // Mac 和网页版已有页面标题，不再套一层可以收起的外框
  const page = Boolean(window.nioAccount || workspaceKey);
  const [ordersOpen, setOrdersOpen] = useState(page);

  const filteredOrders = useMemo(() => {
    if (typeFilter === "all") return summary.orders;
    return summary.orders.filter((o) => o.orderType === typeFilter);
  }, [summary.orders, typeFilter]);

  const effectiveLayout = useMemo(() => {
    if (summary.topSwapStations.length > 0) return layout;
    const hidden = new Set(layout.hidden);
    hidden.add("top_stations");
    return { ...layout, hidden: [...hidden] };
  }, [layout, summary.topSwapStations.length]);

  const onLayoutChange = (next: typeof layout) => {
    let hidden = next.hidden;
    if (summary.topSwapStations.length === 0) {
      const userHidTopStations = layout.hidden.includes("top_stations");
      hidden = userHidTopStations ? next.hidden : next.hidden.filter((id) => id !== "top_stations");
    }
    updateLayout({ ...next, hidden });
  };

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

      case "swap_stats":
        return (
          <DashCard
            icon={<IconSwap />}
            title={t`换电统计`}
            badge={<StatusPill tone="success">{t`${summary.swapCompleted} 次完成`}</StatusPill>}
            {...chrome}
          >
            <RowItem label={t`换电花费`} value={fmtMoney(summary.swapSpent)} />
            {summary.swapSaved > 0 && <RowItem label={t`换电省下`} value={fmtMoney(summary.swapSaved)} />}
            <RowItem label={t`换电均价`} value={fmtMoney(summary.swapAvgSpent)} />
            <RowItem label={t`换电取消`} value={t`${summary.swapCancelled} 笔`} />
            {summary.upgradeCount > 0 && (
              <>
                <div className="card-section-divider swap-card-divider">
                  <span>{t`灵活升级（日租 ${summary.upgradeDayCount} 天 · 月租 ${summary.upgradeMonthCount} 天）`}</span>
                </div>
                <RowItem label={t`完成‖订单`} value={t`${summary.upgradeCompleted} 笔`} />
                <RowItem label={t`花费`} value={fmtMoney(summary.upgradeSpent)} />
              </>
            )}
          </DashCard>
        );

      case "top_stations":
        if (summary.topSwapStations.length === 0) return null;
        return (
          <DashCard
            icon={<IconSwap />}
            title={t`常用换电站`}
            headerExtra={<span className="door-summary">Top {summary.topSwapStations.length}</span>}
            {...chrome}
          >
            <div className="swap-station-list">
              {summary.topSwapStations.map((station) => (
                <div key={station.name} className="swap-station-row">
                  <div className="swap-station-meta">
                    <span className="swap-station-name">{station.name}</span>
                    <span className="swap-station-sub">{t`${station.count} 次 · ${fmtMoney(station.spent)}`}</span>
                  </div>
                  <div className="swap-station-bar">
                    <div
                      className="swap-station-fill"
                      style={{
                        width: `${Math.round((station.count / summary.topSwapStations[0].count) * 100)}%`,
                      }}
                    />
                  </div>
                </div>
              ))}
            </div>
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

          <SortableCardGrid
            layout={effectiveLayout}
            onLayoutChange={onLayoutChange}
            className="dash-grid swap-grid"
          >
            {renderCard}
          </SortableCardGrid>

          <OrderTableSection
            summary={summary}
            filteredOrders={filteredOrders}
            typeFilter={typeFilter}
            setTypeFilter={setTypeFilter}
            expandedNo={expandedNo}
            setExpandedNo={setExpandedNo}
            nameOf={apart && everyCar() ? order => orderCarName(order, cars) ?? "—" : undefined}
          />
        </div>
      )}
    </section>
  );
}
