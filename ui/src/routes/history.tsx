import * as Popover from "@radix-ui/react-popover";
import { useEffect, useState } from "react";
import { HistoryIconButton, RecordRow } from "@/components/record-row";
import { useFavoriteStates } from "@/lib/library";
import {
  CalendarDays,
  ChevronLeft,
  ChevronRight,
  ChevronDown,
  Download,
  Ellipsis,
  RefreshCw,
  Trash2,
  X,
} from "lucide-react";
import { historyItemMeta } from "@/lib/format";
import { formatCalendarDate, historyPresetDates, type HistoryPeriod } from "@/lib/history-dates";
import { labelsForLanguage } from "@/lib/labels";
import {
  useClearHistoryMutation,
  useConfigQuery,
  useDeleteHistoryMutation,
  useSearchHistoryQuery,
} from "@/lib/queries";
import { useWorkspaceState } from "@/app/workspace-state";
import { Button } from "@/components/ui/button";
import { ListSearch, PagedList, SourceFilter, usePageFilters } from "@/components/paged-list";
import { exportHistory, searchHistory } from "@/lib/api";
import { errorMessage } from "@/lib/errors";
import { DropdownMenu, DropdownMenuContent, DropdownMenuItem, DropdownMenuSeparator, DropdownMenuTrigger } from "@/components/ui/dropdown-menu";
import { Select } from "@/components/ui/select";
import type { HistoryRecord } from "@/lib/types";

/** 独立筛选条件由主窗口保留，导出直接按点击时的条件读取最新全部结果。 */
export function HistoryPage() {
  const configQuery = useConfigQuery();
  const labels = labelsForLanguage(configQuery.data?.ui.language);
  const workspace = useWorkspaceState();
  const { filters, filter, keyword, waiting, setPage } = usePageFilters("history", {
    source: "", period: "today" as HistoryPeriod, dates: historyPresetDates("today"),
  });
  const { query: queryText, source: sourceFilter, period, dates: customDates, page } = filters;
  const [exporting, setExporting] = useState(false);
  const { from: fromDate, to: toDate } = period === "custom" ? customDates : historyPresetDates(period);
  const fromDateEpoch = dateInputToEpoch(fromDate, false);
  const toDateEpoch = dateInputToEpoch(toDate, true);
  const hasInvalidFromDate = Boolean(fromDate && fromDateEpoch === undefined);
  const hasInvalidToDate = Boolean(toDate && toDateEpoch === undefined);
  const hasInvalidDateRange = Boolean(
    fromDateEpoch !== undefined && toDateEpoch !== undefined && fromDateEpoch > toDateEpoch,
  );
  const dateFilterError = hasInvalidFromDate || hasInvalidToDate
    ? labels.invalidDate
    : hasInvalidDateRange
      ? labels.invalidDateRange
      : "";
  const historyQuery = useSearchHistoryQuery(
    keyword,
    sourceFilter,
    fromDateEpoch,
    toDateEpoch,
    page,
    !dateFilterError && !waiting,
  );
  const clearMutation = useClearHistoryMutation();
  const deleteMutation = useDeleteHistoryMutation();
  const items = historyQuery.data?.items ?? [];
  const favorites = useFavoriteStates(items);
  const isFiltered = Boolean(queryText.trim() || sourceFilter || fromDate || toDate);
  const todayOnly = period === "today" && !sourceFilter && !queryText.trim();
  const isClearDisabled = clearMutation.isPending || (!isFiltered && items.length === 0);
  /** 清除所有条件，避免空状态跳转后仍被来源或关键词限制。 */
  function showAllHistory() {
    filter({ period: "all", source: "", query: "" });
  }

  /** Deletes exactly one record and leaves the remaining filtered list intact. */
  async function handleDelete(item: HistoryRecord) {
    try {
      await deleteMutation.mutateAsync(item.id);
      workspace.setStatus(labels.historyItemDeleted);
    } catch (error) {
      workspace.showError(error instanceof Error ? error.message : String(error));
    }
  }

  /** Clears all local history only after the user confirms the destructive action. */
  async function handleClear() {
    if (isClearDisabled) return;
    if (typeof window !== "undefined" && !window.confirm(labels.confirmClearHistory)) return;
    try {
      await clearMutation.mutateAsync();
      workspace.setStatus(labels.historyCleared);
    } catch (error) {
      workspace.showError(error instanceof Error ? error.message : String(error));
    }
  }

  /** 绕过搜索防抖和当前页缓存，使用点击时的最新条件读取全部匹配历史。 */
  async function handleExport(format: "markdown" | "json") {
    if (dateFilterError || exporting) return;
    setExporting(true);
    try {
      const records = await searchHistory(
        queryText.trim() || undefined, sourceFilter || undefined, fromDateEpoch, toDateEpoch, 500,
      );
      if (!records.length) {
        workspace.showError(labels.exportHistoryEmpty);
        return;
      }
      const content = format === "markdown"
        ? formatHistoryMarkdown(records, labels)
        : JSON.stringify(records, null, 2);
      const path = await exportHistory(content, format);
      workspace.setStatus(labels.historyExported);
      workspace.showToast(labels.historyExported, path, "success");
    } catch (error) {
      workspace.showError(errorMessage(error));
    } finally {
      setExporting(false);
    }
  }

  return (
    <section className="history-card" aria-label={labels.history}>
      <div className="history-filter-stack">
        <h1 className="sr-only">{labels.history}</h1>
        <div className="history-toolbar" role="search">
          <ListSearch label={labels.searchHistory} value={queryText} onChange={(query) => filter({ query })} />
          <SourceFilter labels={labels} value={sourceFilter} onChange={(source) => filter({ source })} />
          <Select aria-label={labels.historyDateRange} className="history-period" value={period}
            onChange={(event) => filter({ period: event.target.value as HistoryPeriod })}>
            <option value="today">{labels.calendarToday}</option>
            <option value="week">{labels.historyLastWeek}</option>
            <option value="all">{labels.historyAllDates}</option>
            <option value="custom">{labels.historyCustomDates}</option>
          </Select>
          <DropdownMenu>
            <DropdownMenuTrigger asChild>
              <Button disabled={exporting || Boolean(dateFilterError)}>
                <Download size={15} />{labels.exportHistory}<ChevronDown size={13} />
              </Button>
            </DropdownMenuTrigger>
            <DropdownMenuContent align="end">
              <DropdownMenuItem onSelect={() => handleExport("markdown")}>{labels.exportMarkdown}</DropdownMenuItem>
              <DropdownMenuItem onSelect={() => handleExport("json")}>{labels.exportJson}</DropdownMenuItem>
            </DropdownMenuContent>
          </DropdownMenu>
          <DropdownMenu>
            <DropdownMenuTrigger asChild>
              <Button variant="ghost" size="icon" aria-label={`${labels.history} · ${labels.more}`} title={labels.more}><Ellipsis size={18} /></Button>
            </DropdownMenuTrigger>
            <DropdownMenuContent align="end">
              <DropdownMenuItem disabled={historyQuery.isFetching || Boolean(dateFilterError)} onSelect={() => void historyQuery.refetch()}>
                <RefreshCw size={15} />{labels.refresh}
              </DropdownMenuItem>
              <DropdownMenuSeparator />
              <DropdownMenuItem className="text-destructive" disabled={isClearDisabled} onSelect={() => void handleClear()}>
                <Trash2 size={15} />{labels.clearAllHistory}
              </DropdownMenuItem>
            </DropdownMenuContent>
          </DropdownMenu>
        </div>
        {period === "custom" && <div className="history-custom-dates">
          <span>{labels.historyFromDate}</span>
          <div className="history-date-field">
            <HistoryDatePicker
              invalid={hasInvalidFromDate || hasInvalidDateRange}
              label={labels.historyFromDate}
              labels={labels}
              uiLanguage={configQuery.data?.ui.language}
              value={fromDate}
              onChange={(from) => filter({ dates: { ...customDates, from } })}
            />
          </div>
          <span>{labels.historyToDate}</span>
          <div className="history-date-field">
            <HistoryDatePicker
              invalid={hasInvalidToDate || hasInvalidDateRange}
              label={labels.historyToDate}
              labels={labels}
              uiLanguage={configQuery.data?.ui.language}
              value={toDate}
              onChange={(to) => filter({ dates: { ...customDates, to } })}
            />
          </div>
          <HistoryIconButton label={labels.clearDateFilters} variant="ghost" onClick={() => filter({ period: "all" })}>
            <X size={15} />
          </HistoryIconButton>
        </div>}

        {dateFilterError ? (
          <div className="history-filter-error" role="alert">
            {dateFilterError}
          </div>
        ) : null}
      </div>

      {!dateFilterError && (
        <PagedList labels={labels} result={historyQuery} page={page} setPage={setPage} waiting={waiting} empty={
          <>
            <strong className="text-sm">{todayOnly ? labels.historyTodayEmpty : isFiltered ? labels.historySearchEmpty : labels.noHistoryTitle}</strong>
            {isFiltered && <Button variant="ghost" size="sm" onClick={showAllHistory}>{labels.viewAll}</Button>}
            {!isFiltered && <p className="mt-1 text-sm text-muted-foreground">{labels.noHistoryDescription}</p>}
          </>
        }>
          {items.map((item, index) => (
            <RecordRow key={item.id} item={item} selected={favorites.data?.[index]} onRetryFavorite={favorites.retry}
              deleting={deleteMutation.isPending} onDelete={() => void handleDelete(item)} />
          ))}
        </PagedList>
      )}
    </section>
  );
}

/** Describes one day cell in the history date picker's six-week grid. */
type CalendarCell = {
  /** Stable YYYY-MM-DD value passed back to the history filter. */
  value: string;
  /** Day number rendered in the cell. */
  day: number;
  /** Whether this day belongs to the visible month. */
  isCurrentMonth: boolean;
  /** Whether this day is the user's local current date. */
  isToday: boolean;
};

/** Defines the controlled API for one compact history date picker. */
type HistoryDatePickerProps = {
  /** Accessible label shared with the surrounding date field. */
  label: string;
  /** Current YYYY-MM-DD filter value, or an empty string. */
  value: string;
  /** Reports a newly selected valid local-calendar date. */
  onChange: (value: string) => void;
  /** Marks the trigger when the date or range validation fails. */
  invalid: boolean;
  /** Localized labels used by calendar controls. */
  labels: ReturnType<typeof labelsForLanguage>;
  /** UI language used for the month heading and accessible date text. */
  uiLanguage?: string;
};

/** Renders a themed calendar popover instead of the browser-specific date input. */
function HistoryDatePicker({ label, value, onChange, invalid, labels, uiLanguage }: HistoryDatePickerProps) {
  const selectedDate = parseCalendarDate(value);
  const [open, setOpen] = useState(false);
  const initialDate = selectedDate ?? todayCalendarDate();
  const [viewYear, setViewYear] = useState(initialDate.year);
  const [viewMonth, setViewMonth] = useState(initialDate.month);
  const locale = uiLanguage === "en" ? "en-US" : "zh-CN";
  const cells = buildCalendarCells(viewYear, viewMonth);
  const monthLabel = new Intl.DateTimeFormat(locale, { year: "numeric", month: "long" }).format(
    calendarNativeDate(viewYear, viewMonth, 1),
  );

  useEffect(() => {
    if (!open) return;
    const nextDate = parseCalendarDate(value) ?? todayCalendarDate();
    setViewYear(nextDate.year);
    setViewMonth(nextDate.month);
  }, [open, value]);

  /** Moves the visible month while keeping the calendar year within supported input bounds. */
  function moveMonth(delta: number) {
    const next = shiftCalendarMonth(viewYear, viewMonth, delta);
    if (next.year < 1 || next.year > 9999) return;
    setViewYear(next.year);
    setViewMonth(next.month);
  }

  /** Applies a day cell and closes the popover after a valid selection. */
  function selectCalendarDate(nextValue: string) {
    onChange(nextValue);
    setOpen(false);
  }

  /** Selects the current local date and returns the view to its month. */
  function selectToday() {
    const today = todayCalendarDate();
    setViewYear(today.year);
    setViewMonth(today.month);
    onChange(formatCalendarDate(today.year, today.month, today.day));
    setOpen(false);
  }

  /** Clears this individual date filter without affecting the other date field. */
  function clearDate() {
    onChange("");
    setOpen(false);
  }

  return (
    <Popover.Root
      open={open}
      onOpenChange={(nextOpen) => {
        setOpen(nextOpen);
        if (nextOpen) {
          const nextDate = parseCalendarDate(value) ?? todayCalendarDate();
          setViewYear(nextDate.year);
          setViewMonth(nextDate.month);
        }
      }}
    >
      <Popover.Trigger asChild>
        <button
          type="button"
          className={invalid ? "history-date-trigger is-invalid" : "history-date-trigger"}
          aria-label={label}
          aria-invalid={invalid}
          aria-haspopup="dialog"
          aria-expanded={open}
        >
          <CalendarDays size={15} aria-hidden="true" />
          <span>{formatCalendarDisplay(value) || labels.calendarSelectDate}</span>
          <ChevronDown className="history-date-trigger-chevron" size={14} aria-hidden="true" />
        </button>
      </Popover.Trigger>
      <Popover.Portal>
        <Popover.Content align="start" sideOffset={6} collisionPadding={8} className="history-calendar-popover">
          <div className="history-calendar-header">
            <button
              type="button"
              className="history-calendar-nav"
              aria-label={labels.calendarPreviousMonth}
              title={labels.calendarPreviousMonth}
              onClick={() => moveMonth(-1)}
            >
              <ChevronLeft size={16} aria-hidden="true" />
            </button>
            <strong>{monthLabel}</strong>
            <button
              type="button"
              className="history-calendar-nav"
              aria-label={labels.calendarNextMonth}
              title={labels.calendarNextMonth}
              onClick={() => moveMonth(1)}
            >
              <ChevronRight size={16} aria-hidden="true" />
            </button>
          </div>
          <div className="history-calendar-weekdays" aria-hidden="true">
            {(uiLanguage === "en" ? ["S", "M", "T", "W", "T", "F", "S"] : ["日", "一", "二", "三", "四", "五", "六"]).map(
              (weekday, index) => <span key={`${weekday}-${index}`}>{weekday}</span>,
            )}
          </div>
          <div className="history-calendar-grid" role="grid" aria-label={monthLabel}>
            {cells.map((cell) => {
              const isSelected = cell.value === value;
              const className = [
                "history-calendar-day",
                cell.isCurrentMonth ? "" : "is-outside",
                cell.isToday ? "is-today" : "",
                isSelected ? "is-selected" : "",
              ].filter(Boolean).join(" ");
              return (
                <button
                  key={cell.value}
                  type="button"
                  role="gridcell"
                  className={className}
                  aria-label={`${labels.calendarSelectDate}: ${formatCalendarDisplay(cell.value)}`}
                  aria-current={cell.isToday ? "date" : undefined}
                  aria-pressed={isSelected}
                  onClick={() => selectCalendarDate(cell.value)}
                >
                  {cell.day}
                </button>
              );
            })}
          </div>
          <div className="history-calendar-footer">
            <button type="button" className="history-calendar-footer-button" onClick={selectToday}>
              <CalendarDays size={14} aria-hidden="true" />
              {labels.calendarToday}
            </button>
            {value ? (
              <button type="button" className="history-calendar-footer-button is-muted" onClick={clearDate}>
                {labels.calendarClear}
              </button>
            ) : null}
          </div>
        </Popover.Content>
      </Popover.Portal>
    </Popover.Root>
  );
}

/** Renders a history item in a portable Markdown format while preserving line breaks. */
function formatHistoryMarkdown(items: HistoryRecord[], labels: ReturnType<typeof labelsForLanguage>) {
  return items
    .map((item) => {
      const meta = historyItemMeta(item, labels);
      return `## ${meta}\n\n**${labels.sourceText}**\n\n${item.source_text}\n\n**${labels.translationText}**\n\n${item.translated_text}`;
    })
    .join("\n\n---\n\n");
}

/** Holds a validated Gregorian calendar date without timezone information. */
type CalendarDate = {
  /** Four-digit calendar year. */
  year: number;
  /** One-based calendar month. */
  month: number;
  /** One-based day of the month. */
  day: number;
};

/** Parses the controlled date value and rejects impossible Gregorian dates. */
function parseCalendarDate(value: string): CalendarDate | undefined {
  if (!/^\d{4}-\d{2}-\d{2}$/.test(value)) return undefined;
  const [year, month, day] = value.split("-").map(Number);
  if (year < 1 || year > 9999 || month < 1 || month > 12 || day < 1 || day > daysInMonth(year, month)) {
    return undefined;
  }
  return { year, month, day };
}

/** Formats a stored date for the compact trigger display. */
function formatCalendarDisplay(value: string) {
  const parsed = parseCalendarDate(value);
  return parsed ? `${String(parsed.year).padStart(4, "0")}/${String(parsed.month).padStart(2, "0")}/${String(parsed.day).padStart(2, "0")}` : "";
}

/** Creates a local date at noon so calendar navigation is not affected by DST midnight transitions. */
function calendarNativeDate(year: number, month: number, day: number) {
  const date = new Date(0);
  date.setHours(12, 0, 0, 0);
  date.setFullYear(year, month - 1, day);
  return date;
}

/** Returns today's local calendar date for the date picker's quick action. */
function todayCalendarDate(): CalendarDate {
  const date = new Date();
  return { year: date.getFullYear(), month: date.getMonth() + 1, day: date.getDate() };
}

/** Moves a month by a signed offset while preserving a one-based month value. */
function shiftCalendarMonth(year: number, month: number, delta: number): CalendarDate {
  const totalMonths = year * 12 + month - 1 + delta;
  const nextYear = Math.floor(totalMonths / 12);
  const nextMonth = ((totalMonths % 12) + 12) % 12 + 1;
  return { year: nextYear, month: nextMonth, day: 1 };
}

/** Builds a stable six-week grid including adjacent-month days for predictable popover height. */
function buildCalendarCells(year: number, month: number): CalendarCell[] {
  const firstDayOffset = calendarNativeDate(year, month, 1).getDay();
  const today = todayCalendarDate();
  const todayValue = formatCalendarDate(today.year, today.month, today.day);
  return Array.from({ length: 42 }, (_, index) => {
    const date = calendarNativeDate(year, month, index - firstDayOffset + 1);
    const cellValue = formatCalendarDate(date.getFullYear(), date.getMonth() + 1, date.getDate());
    return {
      value: cellValue,
      day: date.getDate(),
      isCurrentMonth: date.getFullYear() === year && date.getMonth() + 1 === month,
      isToday: cellValue === todayValue,
    };
  });
}

/** Converts a validated local calendar date into an inclusive epoch-millisecond search bound. */
function dateInputToEpoch(value: string, endOfDay: boolean) {
  if (!/^\d{4}-\d{2}-\d{2}$/.test(value)) return undefined;
  const [year, month, day] = value.split("-").map(Number);
  if (year < 1 || year > 9999 || month < 1 || month > 12 || day < 1 || day > daysInMonth(year, month)) {
    return undefined;
  }
  const date = new Date(0);
  date.setHours(endOfDay ? 23 : 0, endOfDay ? 59 : 0, endOfDay ? 59 : 0, endOfDay ? 999 : 0);
  date.setFullYear(year, month - 1, day);
  return date.getFullYear() === year && date.getMonth() === month - 1 && date.getDate() === day
    ? date.getTime()
    : undefined;
}

/** Returns the number of days in a Gregorian calendar month. */
function daysInMonth(year: number, month: number) {
  return new Date(Date.UTC(year, month, 0)).getUTCDate();
}
