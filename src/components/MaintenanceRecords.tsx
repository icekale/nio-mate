import { locale, t } from "../../apps/web/i18n.js";
import { say } from "../lib/say";
import { useState, type FormEvent } from "react";
import { may } from "../../apps/web/access.js";
import { localFetch, ofCar } from "../lib/local-api";
import { severalCars, type CarMaintenance, type OrderCar } from "../lib/order-cars";
import type { MaintenanceRecord } from "../lib/statistics";

const dayName = (day: string) => t`${day.slice(0, 4)} 年 ${Number(day.slice(5, 7))} 月 ${Number(day.slice(8))} 日`;
const title = (record: MaintenanceRecord) => record.items.join(t`、`) || t`维保`;

const money = (value: number) => `¥${value.toLocaleString(locale)}`;
/** 金额和账单不同时是车主自己填的，写明账单上是多少 */
const billNote = ({ cost, bill }: MaintenanceRecord) => !bill ? ""
  : cost !== bill.paid ? t` · 自己填写，蔚来账单 ${money(bill.paid)}`
  : bill.deducted > 0 ? t` · 权益抵扣 ${money(bill.deducted)}` : "";

/** 当前车辆的维保记录，看所有车时是每辆车的。费用从蔚来的账单读取，车主可以改，计入用车成本 */
export function MaintenanceRecords({ initial, cars = [] }: { initial: CarMaintenance[]; cars?: OrderCar[] }) {
  const [records, setRecords] = useState(initial);
  const [editing, setEditing] = useState<string | null>(null);
  const [text, setText] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");

  const edit = (record: CarMaintenance | null) => {
    setEditing(record?.orderNo ?? null);
    setText(record?.cost?.toString() ?? "");
    setError("");
  };
  const save = async (event: FormEvent) => {
    event.preventDefault();
    const cost = text.trim() === "" ? null : Number(text);
    if (cost !== null && !(cost >= 0 && cost <= 1_000_000)) return setError(t`请填写 0 到 1000000 之间的数字，留空则不填`);
    setBusy(true);
    setError("");
    const car = current?.car;
    try {
      const res = await localFetch("/api/maintenance", {
        method: "PUT", headers: { "Content-Type": "application/json", ...ofCar(car?.key)?.headers }, body: JSON.stringify({ orderNo: editing, cost }),
      });
      const body = (await res.json().catch(() => ({}))) as { records?: MaintenanceRecord[]; error?: string };
      if (!res.ok || !body.records) throw new Error(body.error || t`保存失败 (${res.status})`);
      // 服务器只回答这一辆车的
      const saved = new Map(body.records.map(record => [record.orderNo, { ...record, car }]));
      setRecords(car ? records.map(record => saved.get(record.orderNo) ?? record) : body.records);
      setEditing(null);
    } catch (err) {
      setError(err instanceof Error ? err.message : t`保存失败`);
    } finally {
      setBusy(false);
    }
  };

  const current = records.find(record => record.orderNo === editing);
  const missing = records.filter(record => record.finished && record.cost === null).length;
  const whose = records.some(record => record.car) ? t`所有车` : severalCars(cars) ? cars.find(car => car.shown)?.name : undefined;
  return <section className="stat-chart maintenance">
    <h2>{t`维保记录`}</h2>
    <p className="stat-note">{say`${whose ?? t`当前车辆`} ${records.length} 次。费用自动从蔚来读取，计入「统计 → 成本回顾」${may("operate") && t`，也可以自己修改`}。${missing ? t`还有 ${missing} 次没有读到。` : ""}`}</p>
    <ul>
      {records.map(record => <li key={record.orderNo}>
        <span><strong>{title(record)}</strong><small>{record.car ? `${record.car.name} · ` : ""}{dayName(record.day)}{record.shop ? ` · ${record.shop}` : ""}{record.finished ? "" : ` · ${record.status}`}{billNote(record)}</small></span>
        {editing === record.orderNo ? <form onSubmit={save}>
          <input type="text" inputMode="decimal" autoFocus value={text} placeholder={current?.bill ? t`账单 ${current.bill.paid}` : t`金额（元）`} disabled={busy}
            aria-label={t`${dayName(record.day)}${title(record)}的费用`} aria-invalid={!!error}
            onChange={event => setText(event.target.value)} onKeyDown={event => { if (event.key === "Escape") edit(null); }} />
          <button type="submit" className="btn primary" disabled={busy}>{t`保存`}</button>
          <button type="button" className="btn ghost" disabled={busy} onClick={() => edit(null)}>{t`取消`}</button>
          {error && <p className="problem" role="alert">{error}</p>}
        </form> : !may("operate") || record.car?.former ? <span>{record.cost === null ? "—" : money(record.cost)}</span> : <button type="button" className="btn ghost" aria-label={t`${record.cost === null ? t`填写` : t`修改`}${dayName(record.day)}${title(record)}的费用`}
          onClick={() => edit(record)}>{record.cost === null ? t`填写费用` : money(record.cost)}</button>}
      </li>)}
    </ul>
  </section>;
}
