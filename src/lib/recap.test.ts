import assert from "node:assert/strict";
import test from "node:test";
import { reviewedYear } from "./recap";

test("一月打开年度回顾时先看去年，之后看今年", () => {
  assert.equal(reviewedYear(["2027", "2026", "2025"], "2027-01-31"), "2026");
  assert.equal(reviewedYear(["2027", "2026"], "2027-02-01"), "2027");
  assert.equal(reviewedYear(["2026", "2025"], "2027-01-02"), "2026", "今年还没有记录");
  assert.equal(reviewedYear(["2027"], "2027-01-02"), "2027", "去年没有记录");
  assert.equal(reviewedYear(["2027", "2025"], "2027-01-02"), "2027", "去年没有记录");
  assert.equal(reviewedYear([], "2027-01-02"), "");
});
