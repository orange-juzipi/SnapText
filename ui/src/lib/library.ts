import { useQuery, type QueryClient } from "@tanstack/react-query";
import { getFavoriteStates } from "@/lib/api";
import { AUTO_TARGET_LANG, resolveTargetLang } from "@/lib/language";
import { translationContext } from "@/lib/translation-task";
import type { PinnedResultPayload, WorkspaceSnapshot } from "@/lib/types";

/** 变更提交后先丢弃较早的查询，防止初次加载的慢响应覆盖最新列表或按钮状态。 */
export async function refreshLibrary(client: QueryClient, collection: "history" | "favorites" | "vocabulary") {
  const filter = { queryKey: [collection] };
  await client.cancelQueries(filter);
  await client.invalidateQueries(filter);
}

/** 从工作台当前原文生成固钉和收藏共用的快照，排除校对前的坐标和过期译文。 */
export function workspaceResult(snapshot: WorkspaceSnapshot, text: string): PinnedResultPayload {
  const context = translationContext(snapshot, text);
  const translated = snapshot.sourceText === text && Boolean(snapshot.result.trim());
  return {
    source: context.source,
    source_text: text,
    translated_text: translated ? snapshot.result : "",
    target_lang: translated ? snapshot.targetLang : "",
    dictionary_entries: translated ? snapshot.dictionaryEntries : [],
    text_lines: context.textLines,
  };
}

/** 工作台、历史和固钉窗口保存相同的版本字段，剥离历史编号和时间。 */
export function favoriteSnapshot(item: PinnedResultPayload, original = false): PinnedResultPayload {
  const translated = !original && Boolean(item.translated_text.trim());
  return {
    source: item.source || "text",
    source_text: item.source_text,
    translated_text: translated ? item.translated_text : "",
    target_lang: translated ? resolveTargetLang(item.source_text, item.target_lang?.trim() || AUTO_TARGET_LANG) : "",
    dictionary_entries: translated ? item.dictionary_entries ?? [] : [],
    text_lines: item.text_lines ?? [],
  };
}

/** 整页只读一次收藏状态，输入变化时及时释放旧原文。 */
export function useFavoriteStates(items: PinnedResultPayload[]) {
  const keys = items.map((item) => {
    const { source_text, translated_text, target_lang } = favoriteSnapshot(item);
    return { source_text, translated_text, target_lang };
  });
  const states = useQuery({
    queryKey: ["favorites", "states", keys],
    queryFn: () => getFavoriteStates(keys),
    enabled: keys.length > 0,
    gcTime: 0,
  });
  // 同一批星标只需重试一次读取。失败时不能把未知状态当成未收藏。
  return {
    data: states.data,
    retry: states.isError ? states.refetch : undefined,
  };
}
