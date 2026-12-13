/** 历史列表按本地自然日筛选，自定义区间可保留任意一侧为空。 */
export type HistoryPeriod = "today" | "week" | "all" | "custom";

/** 与日历控件共用本地日期格式，不经 UTC 转换。 */
export function formatCalendarDate(year: number, month: number, day: number) {
  return `${String(year).padStart(4, "0")}-${String(month).padStart(2, "0")}-${String(day).padStart(2, "0")}`;
}

/** 近七天包含今天，按日历回退六天以适配夏令时切换。 */
export function historyPresetDates(period: Exclude<HistoryPeriod, "custom">, now = new Date()) {
  if (period === "all") return { from: "", to: "" };
  const start = new Date(now);
  if (period === "week") start.setDate(start.getDate() - 6);
  return {
    from: formatCalendarDate(start.getFullYear(), start.getMonth() + 1, start.getDate()),
    to: formatCalendarDate(now.getFullYear(), now.getMonth() + 1, now.getDate()),
  };
}
