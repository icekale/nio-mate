import { t } from './i18n.js';
const results = {
  initial: t`已登录`,
  rotated: t`已登录`,
  extended: t`已登录`,
  unchanged: t`已登录`,
  retry: t`暂时无法确认登录，稍后自动重试`,
  reauth: t`登录已失效`,
};

/** 登录有效、能看它福利任务的账号；旧版服务器只有蔚来的 */
export const taskAccounts = accounts => accounts.filter(account =>
  (account.tasks ?? account.brand === 'nio') && account.result !== 'reauth' && account.shared !== false);

/** 一个账号的说明：登录状态，和它的车 */
export function accountLines(account, time) {
  const lines = [];
  const status = account.unbound ? t`已解除绑定，停止更新，记录照常查看` : results[account.result] ?? results.unchanged;
  lines.push(status + (account.checkedAt && !account.unbound ? t` · 检查于 ${time(account.checkedAt)}` : ''));
  if (account.result !== 'reauth' && account.expiresAt) lines.push(t`登录到期 ${time(account.expiresAt)}`);
  if (account.ordered?.length) lines.push(t`${account.ordered.join(t`、`)}：提车后自动出现`);
  else if (!account.cars && account.result !== 'reauth') lines.push(t`这个账号下没有可以单独显示的车`);
  return lines;
}

/** 解除绑定和从列表移除之前要问的话 */
export function leaveQuestion({ title, unbound, overlaps }) {
  if (unbound) return t`把「${title}」从列表移除？它的车和记录不再显示，但不会删除，之后可以在「以前账号的记录」里重新显示或删除。`;
  return t`解除绑定「${title}」？会删除这里保存的登录，不再读取车况和签到。车和以前的记录照常查看，重新登录同一个账号会接着记录。${(overlaps ? t`另一个账号里也有它的车，会改由那个账号接着读取，记录不会断开。` : '')}`;
}
