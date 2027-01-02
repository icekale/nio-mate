import { t } from "../../apps/web/i18n.js";

/** 菜单栏图标旁边可以写的几项，`example` 用来在设置里预览 */
export const TRAY_DISPLAY_OPTIONS = [
  { id: "soc", label: t`电量`, example: "85%" },
  { id: "range", label: t`标准续航`, example: "420km" },
  { id: "actual_range", label: t`实际续航`, example: "315km" },
  { id: "vehicle_state", label: t`车辆状态`, example: t`已驻车` },
  { id: "mileage", label: t`总里程`, example: "15871km" },
  { id: "orders", label: t`订单数`, example: t`12单` },
] as const;
export type TrayDisplayField = typeof TRAY_DISPLAY_OPTIONS[number]["id"];

const optionOf = (id: string) => TRAY_DISPLAY_OPTIONS.find(option => option.id === id);

/** 存的是逗号分隔的几项，按用户选的顺序；没有选过时写电量和续航 */
export function parseTrayDisplay(saved = ""): TrayDisplayField[] {
  const chosen = saved.split(",").flatMap(id => optionOf(id.trim())?.id ?? []);
  return chosen.length ? chosen : ["soc", "range"];
}
export const serializeTrayDisplay = (fields: TrayDisplayField[]) => fields.join();

export const previewTrayTitle = (fields: TrayDisplayField[]) => fields.map(id => optionOf(id)!.example).join(" · ") || t`蔚来`;
