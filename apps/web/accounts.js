const results = {
  initial: '已登录',
  rotated: '已登录',
  extended: '已登录',
  unchanged: '已登录',
  retry: '暂时无法确认登录，稍后自动重试',
  reauth: '登录已失效',
};
const brands = { nio: '蔚来', onvo: '乐道', firefly: '萤火虫' };

/** 登录有效、能看它福利任务的账号；旧版服务器只有蔚来的 */
export const taskAccounts = accounts => accounts.filter(account =>
  (account.tasks ?? account.brand === 'nio') && account.result !== 'reauth' && account.shared !== false);

/** 一个账号的说明：登录状态，和它的车 */
export function accountLines(account, time) {
  const lines = [];
  const status = account.unbound ? '已解除绑定，停止更新，记录照常查看' : results[account.result] ?? results.unchanged;
  lines.push(status + (account.checkedAt && !account.unbound ? ' · 检查于 ' + time(account.checkedAt) : ''));
  if (account.result !== 'reauth' && account.expiresAt) lines.push('登录到期 ' + time(account.expiresAt));
  if (account.ordered?.length) lines.push(account.ordered.join('、') + '：提车后自动出现');
  else if (!account.cars && account.result !== 'reauth') lines.push('这个账号下没有可以单独显示的车');
  return lines;
}

/** 解除绑定和从列表移除之前要问的话 */
export function leaveQuestion({ title, unbound, overlaps }) {
  if (unbound) return '把「' + title + '」从列表移除？它的车和记录不再显示，但不会删除，之后可以在「以前账号的记录」里重新显示或删除。';
  return '解除绑定「' + title + '」？会删除这里保存的登录，不再读取车况和签到。车和以前的记录照常查看，重新登录同一个账号会接着记录。'
    + (overlaps ? '另一个账号里也有它的车，会改由那个账号接着读取，记录不会断开。' : '');
}

let drawn = '';
export function renderAccounts(list, accounts, busy, time) {
  const signature = JSON.stringify([accounts, busy]);
  if (drawn === signature) return;
  drawn = signature;
  const make = (tag, text, className) => {
    const node = document.createElement(tag);
    node.textContent = text;
    if (className) node.className = className;
    return node;
  };
  list.replaceChildren(...accounts.map(account => {
    const item = document.createElement('li');
    item.dataset.key = account.key;
    const head = make('h3', account.title);
    const about = [account.name ? brands[account.brand] : '', account.cars ? account.cars + ' 辆车' : ''].filter(Boolean).join(' · ');
    if (about) head.append(make('small', about));
    const buttons = document.createElement('div');
    const again = account.result === 'reauth';
    for (const [action, label] of [[again ? 'login' : 'renew', again ? '重新登录' : '检查登录'], ['rename', '改名'], account.unbound ? ['forget', '从列表移除'] : ['logout', '解除绑定']]) {
      const button = make('button', label);
      button.type = 'button';
      button.dataset.do = action;
      button.disabled = busy;
      button.setAttribute('aria-label', label + '：' + account.title);
      buttons.append(button);
    }
    const lines = accountLines(account, time).map(line => make('p', line, again && !account.unbound ? 'error' : ''));
    item.append(head, ...lines, buttons);
    return item;
  }));
}

export function accountActions(event, accounts, run) {
  const button = event.target.closest('button');
  const key = button?.closest('li')?.dataset.key;
  const account = accounts.find(item => item.key === key);
  if (!account) return;
  const action = button.dataset.do;
  if (action === 'renew') run.renew(key);
  if (action === 'login') run.login(account);
  if (action === 'rename') {
    const name = prompt('给这个账号起个名字，例如“家人”。留空则显示品牌。', account.name ?? '');
    if (name !== null) run.rename(key, name);
  }
  if ((action === 'logout' || action === 'forget') && confirm(leaveQuestion(account))) run.logout(key, action === 'forget');
}
