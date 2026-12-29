import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { useCallback } from "react";
import {
  clearHistory,
  deleteHistory,
  getConfig,
  getCloudHealth,
  getHistory,
  searchHistory,
  pinResultWindow,
  publishResultSnapshot,
  retranslateResultText,
  translateImageBase64,
  translateText,
  updateConfig,
} from "@/lib/api";
import type { HistoryRecord, ImagePreprocessOptions, Region, TextTranslationContext, ImageTranslationContext, TranslationResult } from "@/lib/types";
import { createConfigMutationOptions } from "@/lib/config-mutation";
import { errorMessage } from "@/lib/errors";

export const queryKeys = {
  config: ["config"] as const,
  cloudHealth: ["cloud-health"] as const,
  history: (limit = 50) => ["history", limit] as const,
  historySearch: (query = "", source = "", from = "", to = "", limit = 50) =>
    ["history", "search", query, source, from, to, limit] as const,
};

export function useConfigQuery() {
  return useQuery({
    queryKey: queryKeys.config,
    queryFn: getConfig,
  });
}

/** 周期性读取云服务公开健康状态。 */
export function useCloudHealthQuery(enabled = true) {
  return useQuery({
    enabled,
    queryKey: queryKeys.cloudHealth,
    queryFn: getCloudHealth,
    refetchInterval: 30_000,
    retry: 1,
  });
}

export function useHistoryQuery(limit = 50) {
  return useQuery({
    queryKey: queryKeys.history(limit),
    queryFn: () => getHistory(limit),
  });
}

/** Queries filtered local history for the history page. */
/** Queries filtered local history using text, source, and optional epoch-millisecond bounds. */
export function useSearchHistoryQuery(
  query: string,
  source: string,
  from?: number,
  to?: number,
  limit = 50,
  enabled = true,
) {
  return useQuery({
    enabled,
    queryKey: queryKeys.historySearch(query, source, from?.toString(), to?.toString(), limit),
    queryFn: () => searchHistory(query || undefined, source || undefined, from, to, limit),
  });
}

/** 设置页、快捷设置和配置迁移共享串行保存与最新草稿缓存。 */
export function useUpdateConfigMutation() {
  const queryClient = useQueryClient();
  return useMutation(createConfigMutationOptions(queryClient, updateConfig));
}

/** 只有通过任务校验的结果才提交历史和固钉窗口，提交成功后刷新所有历史查询。 */
export function useConfirmTranslation(showError: (message: string) => void) {
  const queryClient = useQueryClient();
  return useCallback((snapshot: TranslationResult | HistoryRecord, requestId: string) => {
    void publishResultSnapshot(snapshot, requestId)
      .then(() => queryClient.invalidateQueries({ queryKey: ["history"], exact: false }))
      .catch((error) => showError(errorMessage(error)));
  }, [queryClient, showError]);
}

/** 工作区请求只计算译文，无编号入口已直接保存历史。 */
export function useTranslateTextMutation() {
  const queryClient = useQueryClient();
  return useMutation({
    /** 将当前工作区的来源信息和任务身份一并送往后端。 */
    mutationFn: ({ sourceText, targetLang, sourceLang, ...context }: TextTranslationContext & {
      /** 待翻译原文。 */
      sourceText: string;
      /** 目标语言。 */
      targetLang?: string;
      /** 明确指定的源语言。 */
      sourceLang?: string;
    }) => translateText(sourceText, targetLang, sourceLang, context),
    onSuccess: (_, { requestId }) => {
      if (requestId === undefined) void queryClient.invalidateQueries({ queryKey: ["history"], exact: false });
    },
  });
}

/** 图片翻译和文字翻译共用相同的历史确认时机。 */
export function useTranslateImageMutation() {
  const queryClient = useQueryClient();
  return useMutation({
    /** 传递图片及当前语言设置。 */
    mutationFn: (input: ImageTranslationContext & {
      /** Image data URL or raw base64 payload. */
      base64Png: string;
      /** Optional crop in source-image pixels. */
      bbox?: Region;
      /** Optional OCR preprocessing profile. */
      preprocessOptions?: ImagePreprocessOptions;
    }) => translateImageBase64(input.base64Png, input.bbox, input.preprocessOptions, { targetLang: input.targetLang, sourceLang: input.sourceLang, requestId: input.requestId }),
    onSuccess: (_, { requestId }) => {
      if (requestId === undefined) void queryClient.invalidateQueries({ queryKey: ["history"], exact: false });
    },
  });
}

export function useRetranslateMutation() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: retranslateResultText,
    onSuccess: () => {
      queryClient.invalidateQueries({ queryKey: ["history"], exact: false });
    },
  });
}

export function useClearHistoryMutation() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: clearHistory,
    onSuccess: () => {
      queryClient.invalidateQueries({ queryKey: ["history"], exact: false });
    },
  });
}

/** Deletes one history item and refreshes every history query. */
export function useDeleteHistoryMutation() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: deleteHistory,
    onSuccess: () => {
      queryClient.invalidateQueries({ queryKey: ["history"], exact: false });
    },
  });
}

export function usePinResultMutation() {
  return useMutation({
    mutationFn: pinResultWindow,
  });
}
