import { recordNotificationToDb } from "./analytics-store.js";

/**
 * 轻量通知：配置 NIO_NOTIFY_WEBHOOK 后，把签到结果和登录失效等事件推送到
 * 飞书 / 企业微信 / 钉钉群机器人，或任意接收 JSON POST 的地址。
 * 通知失败绝不影响主流程。
 */
export function notifyConfigured(): boolean {
  return Boolean(process.env.NIO_NOTIFY_WEBHOOK?.trim());
}

export function notificationPayload(url: string, title: string, body: string, tag: string): unknown {
  const text = body ? `${title}\n${body}` : title;
  if (/open\.(feishu|larksuite)\.cn/i.test(url)) {
    return { msg_type: "text", content: { text } };
  }
  if (/qyapi\.weixin\.qq\.com/i.test(url)) {
    return { msgtype: "text", text: { content: text } };
  }
  if (/oapi\.dingtalk\.com/i.test(url)) {
    return { msgtype: "text", text: { content: text } };
  }
  return { title, body, text, tag, at: Date.now() };
}

export async function notify(title: string, body = "", tag = "nio"): Promise<boolean> {
  const url = process.env.NIO_NOTIFY_WEBHOOK?.trim();
  if (!url) return false;
  try {
    const response = await fetch(url, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify(notificationPayload(url, title, body, tag)),
      signal: AbortSignal.timeout(8_000),
      redirect: "error",
    });
    if (response.ok) recordNotificationToDb(tag, title, body);
    return response.ok;
  } catch {
    return false;
  }
}

export function notifyInBackground(title: string, body = "", tag = "nio"): void {
  if (!notifyConfigured()) return;
  void notify(title, body, tag);
}
