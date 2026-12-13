import { expect, test } from "bun:test";
import { historyPresetDates } from "../src/lib/history-dates";

/** 本地零点前后不能按 UTC 误取昨天或明天。 */
test("今天的两个边界均使用本地日期", () => {
  for (const hour of [0, 23]) {
    expect(historyPresetDates("today", new Date(2026, 11, 13, hour, 30))).toEqual({
      from: "2026-12-13", to: "2026-12-13",
    });
  }
});

/** 跨年和闰日也只查询包含当天的七个自然日。 */
test("近七天按日历回退且不修改传入日期", () => {
  const now = new Date(2026, 0, 3);
  expect(historyPresetDates("week", now)).toEqual({ from: "2025-12-28", to: "2026-01-03" });
  expect(now.getDate()).toBe(3);
  expect(historyPresetDates("week", new Date(2024, 2, 6))).toEqual({ from: "2024-02-29", to: "2024-03-06" });
});

/** 查看全部必须移除查询上下界。 */
test("全部日期不设置筛选边界", () => {
  expect(historyPresetDates("all")).toEqual({ from: "", to: "" });
});
