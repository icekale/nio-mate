import assert from "node:assert/strict";
import test from "node:test";
import { captureKind, captureSummary, parseCapture } from "./capture-request";

test("请求头写在一行或者分成两行都能读", () => {
  const oneLine = parseCapture("GET https://icar.nio.com/api/2/rvs/vehicle/v1/status?sign=secret HTTP/1.1\r\nAuthorization: Bearer abc\r\nUser-Agent: NIO/5\r\nCookie: a=1; SZCRtoken=tok");
  assert.deepEqual([oneLine.method, oneLine.token, oneLine.headerToken, oneLine.userAgent, oneLine.body], ["GET", "abc", "tok", "NIO/5", ""]);
  const twoLines = parseCapture("https://example.com/a\n:method\nPOST\nauthorization\nBearer abc def\nmobileinfo\nios|17\n\n{\"a\":1}");
  assert.deepEqual([twoLines.method, twoLines.token, twoLines.mobileinfo, twoLines.body], ["POST", "abc def", "ios|17", '{"a":1}']);
  assert.equal(parseCapture("POST https://example.com/a").body, "{}");
  assert.throws(() => parseCapture("没有地址"), /没有找到 http 开头的请求地址/);
});

test("给用户核对的那句话里没有签名和登录信息", () => {
  const text = captureSummary(parseCapture("GET https://icar.nio.com/api/2/rvs/vehicle/v1/status?sign=secret\nAuthorization: Bearer abc"));
  assert.equal(text, "GET icar.nio.com/api/2/rvs/vehicle/v1/status · 已读取 Token");
  assert.deepEqual(["https://icar.nio.com/x", "https://h5.vtravel.link2shops.com/x", "https://example.com/serviceOrder", "https://example.com"].map(captureKind), ["vehicle", "stock", "change", "unknown"]);
});
