import assert from "node:assert/strict";
import test from "node:test";
import { showPage } from "../apps/web/frames.js";

test("切换页面不多记历史，换到另一套页面时载入好才替换", () => {
  const replaced: string[] = [];
  const children: any[] = [];
  const container = {
    children,
    get firstElementChild() { return children[0]; },
    append: (frame: any) => children.push(frame),
  } as unknown as HTMLElement;
  const document = { createElement: () => {
    const frame: any = { dataset: {}, contentWindow: { location: { replace: (url: string) => replaced.push(url) } } };
    frame.remove = () => children.splice(children.indexOf(frame), 1);
    return frame;
  } };
  Object.assign(globalThis, { document });
  try {
    showPage(container, "car", "checkin");
    const react = children[0];
    react.onload();
    showPage(container, "car", "tasks");
    assert.deepEqual(replaced, ["/react/index.html?vehicle=car#tasks"]);
    assert.deepEqual(children, [react]);

    showPage(container, "car", "drives");
    assert.equal(children[0], react, "载入期间继续显示原来的页面");
    assert.equal(children.length, 2);
    children[1].onload();
    assert.deepEqual(children.map(frame => frame.src), ["/modules/index.html?vehicle=car#drives"]);
  } finally {
    delete (globalThis as any).document;
  }
});
