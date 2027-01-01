import { useEffect, useRef, useState } from "react";
import type * as React from "react";
import { useNavigate } from "@tanstack/react-router";
import { ChevronDown, Copy, Ellipsis, FileText, Trash2 } from "lucide-react";
import { useWorkspaceState } from "@/app/workspace-state";
import { FavoriteButton, ListenButton } from "@/components/library-actions";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { DropdownMenu, DropdownMenuContent, DropdownMenuItem, DropdownMenuSeparator, DropdownMenuTrigger } from "@/components/ui/dropdown-menu";
import { Tooltip, TooltipContent, TooltipTrigger } from "@/components/ui/tooltip";
import { errorMessage } from "@/lib/errors";
import { sourceLabel, targetLangLabel } from "@/lib/format";
import { labelsForLanguage } from "@/lib/labels";
import { resolveSourceSpeechLang } from "@/lib/language";
import { useConfigQuery } from "@/lib/queries";
import { copyText } from "@/lib/tauri";
import type { HistoryRecord } from "@/lib/types";

/** 每条记录独立展开，预览省略的内容不影响复制、打开或导出。 */
export function RecordRow({ item, selected, onRetryFavorite, deleting, onDelete }: {
  /** 完整历史或收藏快照。 */
  item: HistoryRecord;
  /** 收藏状态，由整页批量读取。 */
  selected?: boolean;
  /** 历史列表重新读取当前页的收藏状态。 */
  onRetryFavorite?: () => void;
  /** 正在删除历史时防止重复操作。 */
  deleting?: boolean;
  /** 历史页提供删除菜单，收藏页通过星标取消。 */
  onDelete?: () => void;
}) {
  const language = useConfigQuery().data?.ui.language;
  const labels = labelsForLanguage(language);
  const workspace = useWorkspaceState();
  const navigate = useNavigate();

  /** 通过统一入口恢复原文、译文、实际目标语言和有效的识别行。 */
  function onOpen() {
    workspace.setResultFromHistory(item);
    void navigate({ to: "/" });
  }

  /** 完整复制选定栏，避免使用被截断的界面预览。 */
  async function onCopy(text: string) {
    try {
      await copyText(text);
      workspace.showToast(labels.copiedText, undefined, "success");
    } catch (error) {
      workspace.showError(errorMessage(error));
    }
  }

  const columnsRef = useRef<HTMLDivElement>(null);
  const [expanded, setExpanded] = useState(false);
  const [truncated, setTruncated] = useState(false);
  const timestamp = formatHistoryDate(item.created_at, language) || labels.invalidHistoryDate;

  /** 根据两栏在实际宽度下的换行判断溢出，中英文混排也不按字数猜测。 */
  useEffect(() => {
    if (expanded || !columnsRef.current) return;
    const paragraphs = Array.from(columnsRef.current.querySelectorAll("p"));
    const observer = new ResizeObserver(() => {
      setTruncated(paragraphs.some((text) => text.scrollHeight > text.clientHeight + 1));
    });
    paragraphs.forEach((text) => observer.observe(text));
    return () => observer.disconnect();
  }, [expanded, item.source_text, item.translated_text]);

  return (
    <li className="history-record">
      <div className="history-record-header">
        <div className="history-record-meta">
          <Badge variant="primary">{sourceLabel(item.source, labels)}{item.target_lang && ` · ${targetLangLabel(item.target_lang, labels, language)}`}</Badge>
          <time dateTime={safeIsoDate(item.created_at)}>{timestamp}</time>
        </div>
        <div className="history-record-actions">
          {(truncated || expanded) && (
            <Button variant="ghost" size="sm" aria-expanded={expanded} aria-controls={`history-text-${item.id}`} onClick={() => setExpanded(!expanded)}>
              {expanded ? labels.collapse : labels.expand}<ChevronDown size={13} />
            </Button>
          )}
          <FavoriteButton item={item} selected={selected} onRetryFavorite={onRetryFavorite} />
          <Button variant="quiet" size="sm" onClick={onOpen}>{labels.open}</Button>
          {onDelete && <DropdownMenu>
            <DropdownMenuTrigger asChild>
              <Button size="icon" variant="ghost" aria-label={`${labels.more} · ${timestamp}`} title={labels.more}><Ellipsis size={16} /></Button>
            </DropdownMenuTrigger>
            <DropdownMenuContent align="end">
              <DropdownMenuItem onSelect={() => onCopy(`${item.source_text}\n\n${item.translated_text}`)}>
                <FileText size={15} />{labels.copyBoth}
              </DropdownMenuItem>
              <DropdownMenuSeparator />
              <DropdownMenuItem className="text-destructive" disabled={deleting} onSelect={onDelete}>
                <Trash2 size={15} />{labels.deleteHistoryItem}
              </DropdownMenuItem>
            </DropdownMenuContent>
          </DropdownMenu>}
        </div>
      </div>
      <div id={`history-text-${item.id}`} ref={columnsRef} className="history-record-columns" data-expanded={expanded} data-original={!item.translated_text}>
        {([
          [labels.sourceText, labels.copySource, item.source_text],
          [labels.translationText, labels.copyTranslation, item.translated_text],
        ] as const).filter(([, , text]) => text).map(([heading, action, text]) => (
          <div className="history-record-column" key={heading}>
            <div className="history-column-title">
              {heading}
              {!onDelete && (
                <ListenButton text={text} lang={heading === labels.sourceText ? resolveSourceSpeechLang(text) : item.target_lang}
                  label={heading === labels.sourceText ? labels.playSource : labels.playTranslation} />
              )}
              <HistoryIconButton label={action} disabled={!text.trim()} variant="ghost" onClick={() => onCopy(text)}>
                <Copy size={13} />
              </HistoryIconButton>
            </div>
            <p dir="auto">{text}</p>
          </div>
        ))}
      </div>
    </li>
  );
}

/** Formats persisted epoch milliseconds in a stable, local-calendar format. */
function formatHistoryDate(timestamp: number, language?: string) {
  const date = new Date(timestamp);
  if (Number.isNaN(date.getTime())) return "";
  const parts = new Intl.DateTimeFormat(language === "en" ? "en-US" : "zh-CN", {
    year: "numeric",
    month: "2-digit",
    day: "2-digit",
    hour: "2-digit",
    minute: "2-digit",
    hour12: false,
    hourCycle: "h23",
  }).formatToParts(date);
  const value = Object.fromEntries(parts.map((part) => [part.type, part.value]));
  const calendarDate = `${value.year}-${value.month}-${value.day}`;
  const clockTime = `${value.hour}:${value.minute}`;
  return language === "en" ? `${calendarDate} ${clockTime}` : `${value.year}年${value.month}月${value.day}日 ${clockTime}`;
}

/** Returns an ISO timestamp for semantic time markup without throwing on legacy data. */
function safeIsoDate(timestamp: number) {
  const date = new Date(timestamp);
  return Number.isNaN(date.getTime()) ? undefined : date.toISOString();
}

/** Wraps compact history actions with an accessible label and hover tooltip. */
export function HistoryIconButton({
  children,
  disabled,
  label,
  onClick,
  variant = "secondary",
}: {
  /** 表示历史操作的图标。 */
  children: React.ReactNode;
  /** 数据无效或操作进行中时禁用。 */
  disabled?: boolean;
  /** 辅助名称与悬停提示。 */
  label: string;
  /** 执行当前记录的操作。 */
  onClick: () => void;
  /** 复用按钮组件提供的视觉层级。 */
  variant?: React.ComponentProps<typeof Button>["variant"];
}) {
  const button = (
    <Button
      aria-label={label}
      disabled={disabled}
      size="icon"
      type="button"
      variant={variant}
      onClick={onClick}
    >
      {children}
    </Button>
  );
  return (
    <Tooltip>
      <TooltipTrigger asChild>
        {disabled ? <span className="inline-flex cursor-not-allowed">{button}</span> : button}
      </TooltipTrigger>
      <TooltipContent>{label}</TooltipContent>
    </Tooltip>
  );
}
