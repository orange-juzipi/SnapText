import { refreshLibrary } from "@/lib/library";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import {
  clearHistory,
  deleteHistory,
  getConfig,
  getCloudHealth,
  getHistory,
  searchHistoryPage,
  pinResultWindow,
  retranslateResultText,
  translateText,
  updateConfig,
} from "@/lib/api";
import type { TextTranslationContext } from "@/lib/types";
import { createConfigMutationOptions } from "@/lib/config-mutation";

/** 三个本地列表统一每页 50 条，与后端 PAGE_SIZE 一致。 */
export const PAGE_SIZE = 50;

export const queryKeys = {
  config: ["config"] as const,
  cloudHealth: ["cloud-health"] as const,
  history: (limit = 50) => ["history", limit] as const,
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

/** 全部筛选条件和页码都参与缓存标识，避免跨页串用数据。 */
export function useSearchHistoryQuery(
  query: string,
  source: string,
  from: number | undefined,
  to: number | undefined,
  page: number,
  enabled: boolean,
) {
  return useQuery({
    enabled,
    queryKey: ["history", "search", query, source, from, to, page, PAGE_SIZE],
    queryFn: () => searchHistoryPage(page, query || undefined, source || undefined, from, to),
  });
}

/** 设置页、快捷设置和配置迁移共享串行保存与最新草稿缓存。 */
export function useUpdateConfigMutation() {
  const queryClient = useQueryClient();
  return useMutation(createConfigMutationOptions(queryClient, updateConfig));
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
      if (requestId === undefined) void refreshLibrary(queryClient, "history");
    },
  });
}

export function useRetranslateMutation() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: retranslateResultText,
    onSuccess: () => {
      void refreshLibrary(queryClient, "history");
    },
  });
}

export function useClearHistoryMutation() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: clearHistory,
    onSuccess: () => {
      void refreshLibrary(queryClient, "history");
    },
  });
}

/** Deletes one history item and refreshes every history query. */
export function useDeleteHistoryMutation() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: deleteHistory,
    onSuccess: () => {
      void refreshLibrary(queryClient, "history");
    },
  });
}

export function usePinResultMutation() {
  return useMutation({
    mutationFn: pinResultWindow,
  });
}
