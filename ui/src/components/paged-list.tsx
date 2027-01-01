import { useQueryClient, type UseQueryResult } from "@tanstack/react-query";
import { ChevronLeft, ChevronRight, FileText, RefreshCw, Search, type LucideIcon } from "lucide-react";
import { useCallback, useEffect, useState, type ReactNode } from "react";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Select } from "@/components/ui/select";
import { errorMessage } from "@/lib/errors";
import { sourceLabel } from "@/lib/format";
import type { Labels } from "@/lib/labels";
import type { Page } from "@/lib/types";

type PageFilters<T> = T & {
  /** 正在输入的完整关键词，导出时立即使用。 */
  query: string;
  /** 从 1 开始的当前页。 */
  page: number;
};

/** 输入立即反映在受控控件上，仅延迟数据库查询。路由离开后从窗口缓存恢复筛选。 */
export function usePageFilters<T extends object>(scope: string, defaults: T) {
  const client = useQueryClient();
  const [filters, setFilters] = useState<PageFilters<T>>(() =>
    client.getQueryData<PageFilters<T>>(["list-view", scope]) ?? { ...defaults, query: "", page: 1 },
  );
  const [keyword, setKeyword] = useState(filters.query.trim());

  useEffect(() => {
    client.setQueryData(["list-view", scope], filters);
  }, [client, scope, filters]);

  useEffect(() => {
    const timer = window.setTimeout(() => setKeyword(filters.query.trim()), 220);
    return () => window.clearTimeout(timer);
  }, [filters.query]);

  /** 筛选与回到首页作为一次更新，连续输入时也保留其他最新条件。 */
  function filter(patch: Partial<Omit<PageFilters<T>, "page">>) {
    setFilters((current) => ({ ...current, ...patch, page: 1 }));
  }

  /** 校正末页和主动翻页均沿用当前筛选。 */
  const setPage = useCallback((page: number) => {
    setFilters((current) => current.page === page ? current : { ...current, page });
  }, []);

  return { filters, filter, keyword, waiting: keyword !== filters.query.trim(), setPage };
}

/** 可访问的通用文字筛选，保留原始输入以便立即导出。 */
export function ListSearch({ label, value, onChange }: {
  /** 搜索范围提示。 */
  label: string;
  /** 输入的关键字。 */
  value: string;
  /** 输入事件立即更新视图条件。 */
  onChange: (value: string) => void;
}) {
  return (
    <label className="history-search">
      <Search size={15} aria-hidden="true" />
      <Input type="search" aria-label={label} placeholder={label} value={value} onChange={(event) => onChange(event.target.value)} />
    </label>
  );
}

/** 历史和收藏使用相同的四种原文来源。 */
export function SourceFilter({ labels, value, onChange }: {
  /** 当前界面语言。 */
  labels: Labels;
  /** 来源代码，空字符串代表全部。 */
  value: string;
  /** 回传选择的来源代码。 */
  onChange: (value: string) => void;
}) {
  return (
    <Select aria-label={labels.sourceType} className="history-source-select" value={value} onChange={(event) => onChange(event.target.value)}>
      {["", "text", "screenshot", "selection", "image"].map((source) => (
        <option key={source} value={source}>{source ? sourceLabel(source, labels) : labels.allSources}</option>
      ))}
    </Select>
  );
}

/** 长期积累的收藏和生词只渲染当前页附近的按钮。 */
export function visiblePages(page: number, pages: number) {
  const first = Math.max(1, Math.min(page - 2, pages - 4));
  const visible = [1, ...Array.from({ length: Math.min(pages, 5) }, (_, index) => first + index), pages];
  return [...new Set(visible)];
}

/** 统一分页、空列表、加载和失败反馈，翻页后从列表顶端开始阅读。 */
export function PagedList<T>({ labels, result, page, setPage, waiting, empty, icon: Icon = FileText, children }: {
  /** 分页操作和提示的界面文案。 */
  labels: Labels;
  /** 仅包含当前页记录的数据库查询。 */
  result: UseQueryResult<Page<T>>;
  /** 筛选条件请求的页码。 */
  page: number;
  /** 主动翻页或自动校正末页。 */
  setPage: (page: number) => void;
  /** 输入防抖期间避免误操作旧列表。 */
  waiting: boolean;
  /** 由具体页面提供的空列表提示和重置入口。 */
  empty: ReactNode;
  /** 空列表图标。 */
  icon?: LucideIcon;
  /** 当前页各行。 */
  children: ReactNode;
}) {
  const { data, error, isFetching } = result;
  useEffect(() => {
    if (!waiting && !isFetching && data && page !== data.page) setPage(data.page);
  }, [data, page, isFetching, waiting, setPage]);

  if (!waiting && error) {
    return (
      <div className="history-empty-state" role="alert">
        <strong>{labels.operationFailed}</strong>
        <p className="mt-1 text-sm text-muted-foreground">{errorMessage(error)}</p>
        <Button variant="ghost" size="sm" onClick={() => void result.refetch()}>{labels.tryAgain}</Button>
      </div>
    );
  }
  if (waiting || !data) {
    return (
      <div className="history-empty-state" role="status">
        <RefreshCw className="mx-auto mb-3 history-refresh-spinning text-muted-foreground" size={24} />
        {labels.listLoading}
      </div>
    );
  }
  if (!data.total) {
    return (
      <div className="history-empty-state" role="status">
        <Icon className="mx-auto mb-3 text-muted-foreground" size={28} />
        {empty}
      </div>
    );
  }
  const pages = Math.ceil(data.total / data.page_size);
  return (
    <>
      <ol className="history-record-list" key={data.page} aria-busy={isFetching}>{children}</ol>
      <nav className="list-pages" aria-label={labels.pageNavigation}>
        <span aria-live="polite">{labels.pageTotal.replace("{count}", String(data.total))}</span>
        <Button size="icon" variant="ghost" disabled={data.page <= 1} aria-label={labels.pagePrevious} title={labels.pagePrevious}
          onClick={() => setPage(data.page - 1)}><ChevronLeft size={15} /></Button>
        {visiblePages(data.page, pages).map((number, index, numbers) => (
          <span className="list-page-entry" key={number}>
            {index > 0 && numbers[index - 1] + 1 < number && <span aria-hidden="true">…</span>}
            <Button size="sm" variant={data.page === number ? "primary" : "ghost"}
              aria-label={labels.pageNumber.replace("{page}", String(number))}
              aria-current={data.page === number ? "page" : undefined} onClick={() => setPage(number)}>
              {number}
            </Button>
          </span>
        ))}
        <Button size="icon" variant="ghost" disabled={data.page >= pages} aria-label={labels.pageNext} title={labels.pageNext}
          onClick={() => setPage(data.page + 1)}><ChevronRight size={15} /></Button>
      </nav>
    </>
  );
}
