/* 首页下拉刷新车况。只给手指用，鼠标点「刷新车况」 */

/** 圆圈拉到这么远，松手就刷新。手指走的路是它的两倍 */
const FAR = 76;
/** 手指动这么多以后才看得出方向 */
const SLOP = 8;

/**
 * 页面在最上面时往下拉 area，mark 跟着手指出来，松手后调用 refresh。
 * ready() 为假时不响应。返回的函数在刷新完时收起 mark。
 */
export function pullToRefresh(area, mark, ready, refresh) {
  let from = null;
  let pulled = 0;
  const move = distance => {
    pulled = distance;
    mark.style.setProperty('--pulled', pulled);
    mark.classList.toggle('pulling', pulled > 0);
    mark.classList.toggle('far', pulled >= FAR);
  };
  const end = event => {
    const enough = event.type === 'touchend' && pulled >= FAR;
    from = null;
    move(0);
    if (!enough) return;
    mark.classList.add('busy');
    refresh();
  };
  area.addEventListener('touchstart', ({ touches }) => {
    from = touches.length === 1 && scrollY <= 0 && ready() ? { x: touches[0].clientX, y: touches[0].clientY } : null;
    if (pulled) move(0);
  }, { passive: true });
  area.addEventListener('touchmove', ({ touches }) => {
    if (!from) return;
    const down = touches[0].clientY - from.y;
    const aside = Math.abs(touches[0].clientX - from.x);
    if (!pulled) {
      if (Math.max(aside, Math.abs(down)) < SLOP) return;
      // 横着是在划功能栏，往上是在看下面的内容
      if (aside > down || scrollY > 0) {
        from = null;
        return;
      }
    }
    move(Math.min(FAR * 1.3, Math.max(0, down / 2)));
  }, { passive: true });
  area.addEventListener('touchend', end);
  area.addEventListener('touchcancel', end);
  return () => mark.classList.remove('busy');
}
