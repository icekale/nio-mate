import assert from "node:assert/strict";
import test from "node:test";
import { showPage } from "../apps/web/frames.js";

test("切换页面不多记历史，换到另一套页面时载入好才替换，每套页面加一次页脚", () => {
  const replaced: string[] = [];
  const children: any[] = [];
  const footers: unknown[] = [];
  const addFooter = (page: unknown) => footers.push(page);
  const container = {
    children,
    get firstElementChild() { return children[0]; },
    append: (frame: any) => children.push(frame),
  } as unknown as HTMLElement;
  const document = { createElement: () => {
    const frame: any = { dataset: {}, contentDocument: {}, contentWindow: { location: { replace: (url: string) => replaced.push(url) } } };
    frame.remove = () => children.splice(children.indexOf(frame), 1);
    return frame;
  } };
  Object.assign(globalThis, { document });
  try {
    showPage(container, "car", "checkin", addFooter);
    const react = children[0];
    react.onload();
    showPage(container, "car", "tasks", addFooter);
    assert.deepEqual(replaced, ["/react/index.html?vehicle=car#tasks"]);
    assert.deepEqual(children, [react]);
    assert.deepEqual(footers, [react.contentDocument]);

    showPage(container, "car", "sync", addFooter, undefined, false, "alerts");
    assert.equal(replaced.at(-1), "/react/index.html?vehicle=car#sync/alerts", "直接打开设置里的一项");

    showPage(container, "car", "drives", addFooter);
    assert.equal(children[0], react, "载入期间继续显示原来的页面");
    assert.equal(children.length, 2);
    const next = children[1];
    next.onload();
    assert.equal(footers.length, 2);
    assert.equal(footers[1], next.contentDocument);
    assert.deepEqual(children.map(frame => frame.src), ["/modules/index.html?vehicle=car#drives"]);

    showPage(container, "car", "orders", addFooter, undefined, true);
    children[1].onload();
    assert.deepEqual(children.map(frame => frame.src), ["/react/index.html?vehicle=car&cars=all#orders"], "看所有车时另外载入一份");
  } finally {
    delete (globalThis as any).document;
  }
});
