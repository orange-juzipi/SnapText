import { QueryClient, QueryClientProvider, QueryObserver } from "@tanstack/react-query";
import { expect, test } from "bun:test";
import { createElement, useRef } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { usePageFilters, visiblePages } from "../src/components/paged-list";
import { favoriteSnapshot, refreshLibrary, workspaceResult } from "../src/lib/library";
import type { DictionaryEntry, WorkspaceSnapshot } from "../src/lib/types";
import { dictionaryLanguage, meanings, selectedLanguage, specificLanguage, wordDraft } from "../src/lib/vocabulary";

const entries: DictionaryEntry[] = [
  { headword: "Light", part_of_speech: "noun", source: "A", definitions: ["光", "光线"], translations: ["光"] },
  { headword: "ＬＩＧＨＴ", part_of_speech: "adj", source: "B", translations: ["轻的"] },
  { headword: "lights", part_of_speech: "verb", source: "C", definitions: ["点亮"] },
];

/** 工作台、固钉和历史共用版本键，校对后的文字继续保留来源。 */
test("favorite snapshots distinguish originals, translations and corrected OCR", () => {
  const snapshot: WorkspaceSnapshot = {
    sourceKind: "image", sourceText: "  light\n\n", result: "光", targetLang: "zh-CN",
    dictionaryEntries: entries, requiresReview: false,
    textLines: [{ text: "light", confidence: 0.9, bbox: { x: 1, y: 2, width: 36, height: 22 } }],
  };
  const current = workspaceResult(snapshot, snapshot.sourceText);
  expect(favoriteSnapshot({ ...current, target_lang: "auto" })).toEqual({
    ...current, target_lang: "zh_cn", dictionary_entries: entries, text_lines: snapshot.textLines,
  });
  const original = favoriteSnapshot(current, true);
  expect(original).toEqual({
    source: "image", source_text: snapshot.sourceText, translated_text: "", target_lang: "",
    dictionary_entries: [], text_lines: snapshot.textLines,
  });
  expect(favoriteSnapshot({ ...original, target_lang: "en", text_lines: undefined })).toEqual({ ...original, text_lines: [] });
  expect(workspaceResult(snapshot, "light")).toEqual({ ...original, source_text: "light", text_lines: [] });
});

/** 日语和韩语中的汉字使用句子语境，来源明确时始终尊重用户的选择。 */
test("vocabulary language follows selections and the actual dictionary headword", () => {
  expect(selectedLanguage("日本語", "日本語の新聞", "auto")).toBe("ja");
  expect(selectedLanguage("學校", "學校에서", "auto")).toBe("ko");
  expect(selectedLanguage("学校", "学校へ行く", "zh-TW")).toBe("zh_tw");
  expect(selectedLanguage("light", "the light", "auto")).toBe("en");
  expect(selectedLanguage("light", "选择 light", "auto")).toBe("");
  expect(dictionaryLanguage("学校", "学校へ行く", "auto", "去学校", "zh_cn")).toBe("ja");
  expect(dictionaryLanguage("light", "光", "zh_cn", "Light", "en")).toBe("en");
  expect(dictionaryLanguage("light", "光", "zh_cn", "A light!", "en")).toBe("en");
  expect(dictionaryLanguage("light", "light", "auto", "光", "zh_cn")).toBe("");
  expect(specificLanguage("  AUTO ")).toBe("");
  expect(specificLanguage("UND")).toBe("");
});

/** 一个词头保留不同来源和词性，释义展示每项只出现一次。 */
test("word drafts include all senses of the selected spelling only", () => {
  expect(wordDraft("  Light  ", "en", entries)).toEqual({
    word: "Light", language: "en", definition: "", notes: "", dictionary_entries: entries.slice(0, 2),
  });
  expect(meanings(entries[0])).toEqual(["光", "光线"]);
  expect(wordDraft("phrase", "auto")).toMatchObject({ language: "", dictionary_entries: [] });
});

/** 验证首尾页始终可达，长期积累的数据只展示当前页附近的有限页码。 */
test("pagination keeps current page, neighbors and endpoints", () => {
  expect(visiblePages(1, 1)).toEqual([1]);
  expect(visiblePages(3, 3)).toEqual([1, 2, 3]);
  expect(visiblePages(10, 10)).toEqual([1, 6, 7, 8, 9, 10]);
  expect(visiblePages(500, 999)).toEqual([1, 498, 499, 500, 501, 502, 999]);
});

/** 恢复分页后连续输入，导出应立即获取完整关键词，查询仍使用防抖前的关键词。 */
test("rapid typing keeps the full export query and resets the restored page", () => {
  const client = new QueryClient();
  const saved = { query: "a", page: 3, source: "image" };
  client.setQueryData(["list-view", "history"], saved);
  const keyword = "a long phrase";
  let latest: ReturnType<typeof usePageFilters<{ source: string }>>;

  /** 每次渲染以输入框当前受控值为起点再输入一个字符。 */
  function Probe() {
    latest = usePageFilters("history", { source: "" });
    const step = useRef(1);
    if (step.current === 1) expect(latest.filters).toEqual(saved);
    if (step.current < keyword.length) latest.filter({ query: latest.filters.query + keyword[step.current++] });
    return null;
  }

  renderToStaticMarkup(createElement(QueryClientProvider, { client }, createElement(Probe)));
  expect(latest!.filters).toEqual({ query: keyword, page: 1, source: "image" });
  expect(latest!.waiting).toBeTrue();
  expect(latest!.keyword).toBe("a");
  client.clear();
});

/** 另一个窗口在首次查询期间提交变更，较晚返回的旧值不能重新覆盖当前状态。 */
test("a cross-window refresh supersedes stale initial queries", async () => {
  const client = new QueryClient();
  for (const collection of ["history", "favorites", "vocabulary"] as const) {
    let complete!: (result: boolean) => void;
    const stale = new Promise<boolean>((resolve) => { complete = resolve; });
    let reads = 0;
    const observer = new QueryObserver(client, {
      queryKey: [collection, "current"],
      queryFn: async () => ++reads === 1 ? stale : true,
    });
    const stop = observer.subscribe(() => {});
    try {
      await refreshLibrary(client, collection);
      complete(false);
      await stale;
      expect(reads).toBe(2);
      expect(observer.getCurrentResult().data).toBeTrue();
    } finally {
      stop();
    }
  }
  client.clear();
});
