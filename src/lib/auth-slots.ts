import { t } from "../../apps/web/i18n.js";

/**
 * 可以分别更新登录的几个接口，读到服务器的状态之前先显示这些。
 * `address` 给用户对照抓包，不含签名和车辆编号；`needsUrl` 表示签名和地址绑在一起，失效后要贴回完整的地址。
 */
export const AUTH_SLOTS: { id: string; label: string; method: "GET" | "POST"; needsUrl: boolean; address: string }[] = [
  { id: "widget", label: t`车况 widget`, method: "GET", needsUrl: true, address: "https://app.nio.com/app/api/icar/v2/widget/info" },
  { id: "status", label: t`车况整包`, method: "GET", needsUrl: true, address: "https://icar.nio.com/api/2/rvs/vehicle/{vehicle_id}/status" },
  { id: "journey", label: t`最近行程`, method: "GET", needsUrl: true, address: "https://icar.nio.com/api/1/vehicle/journey_merge/status" },
  { id: "daily", label: t`当日里程`, method: "GET", needsUrl: true, address: "https://icar.nio.com/api/1/vehicle/journeys/daily_data" },
  { id: "change", label: t`换电订单`, method: "POST", needsUrl: false, address: "https://gateway-front-external.nio.com/moat/1100367/api/v1/otd/car/ext/general/serviceOrder/getTabOrder" },
  { id: "checkin", label: t`签到`, method: "GET", needsUrl: false, address: "https://gateway-front-external.nio.com/moat/10086/n/c/award/square" },
];
