import { expect, test } from "bun:test";
import { createElement, useRef } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { WorkspaceStateProvider, useWorkspaceController, useWorkspaceState } from "../src/app/workspace-state";

type Workspace = ReturnType<typeof useWorkspaceController>;

/** 每次渲染执行一个操作，检查同一工作区在后续渲染中实际公开的状态。 */
function renderWorkspaceUpdates(...updates: Array<(workspace: Workspace) => void>) {
  let current: Workspace;
  /** 让 React 合并每个操作的状态变更，再执行下一项。 */
  function Probe() {
    current = useWorkspaceController();
    const step = useRef(0);
    const update = updates[step.current++];
    update?.(current);
    return null;
  }
  renderToStaticMarkup(createElement(Probe));
  return current!;
}

/** 取得真实 Provider 的同步请求所有权 API，无需伪造 React hook。 */
function createWorkspace() {
  let workspace: ReturnType<typeof useWorkspaceState> | undefined;
  /** 在 Provider 内捕获上下文，用于校验不依赖 DOM 的请求代次。 */
  function Probe() {
    workspace = useWorkspaceState();
    return null;
  }
  renderToStaticMarkup(createElement(WorkspaceStateProvider, { children: createElement(Probe) }));
  return workspace!;
}

/** 手动翻译和原生划词请求必须共享所有权，旧请求完成不能废弃新请求。 */
test("only the latest translation owns the workspace", () => {
  const workspace = createWorkspace();
  const manual = workspace.beginTranslation();
  const native = workspace.beginTranslation();
  expect(workspace.isTranslationCurrent(manual)).toBe(false);
  workspace.finishTranslation(manual);
  expect(workspace.isTranslationCurrent(native)).toBe(true);
  workspace.cancelTranslation();
  expect(workspace.isTranslationCurrent(native)).toBe(false);
});

/** 输入、语言、OCR、历史和清空操作都必须同步阻止旧响应写回。 */
test("content changes invalidate requests before the next render", () => {
  const workspace = createWorkspace();
  const result = { source: "text", source_text: "current", translated_text: "当前", target_lang: "zh_cn" };
  const mutations = [
    () => workspace.setTextInput("new input"),
    () => workspace.setSourceLang("ja"),
    () => workspace.setTargetLang("en"),
    () => workspace.setOcrTextInput("recognized", "screenshot"),
    () => workspace.setResultSnapshot(result),
    () => workspace.setTranslationResultOnly(result),
    () => workspace.swapTextPanels({ sourceText: "当前", translatedText: "current", targetLang: "en" }),
    () => workspace.clearTranslation(),
    () => workspace.clearTextPanels(),
    () => workspace.clearResult(),
  ];
  for (const mutate of mutations) {
    const pending = workspace.beginTranslation();
    mutate();
    expect(workspace.isTranslationCurrent(pending)).toBe(false);
  }
});

/** 重选当前选项或重复提交同样输入时，没有新渲染可重启请求，因此应保留当前所有权。 */
test("unchanged input and language selections preserve the pending request", () => {
  const workspace = createWorkspace();
  const initial = workspace.beginTranslation();
  workspace.setTextInput("");
  workspace.setSourceLang("auto");
  workspace.setTargetLang("auto");
  expect(workspace.isTranslationCurrent(initial)).toBe(true);

  workspace.setOcrTextInput("recognized", "screenshot");
  workspace.setSourceLang("ja");
  workspace.setTargetLang("zh_cn");
  const changed = workspace.beginTranslation();
  workspace.setTextInput("recognized");
  workspace.setSourceLang("ja");
  workspace.setTargetLang("zh-CN");
  expect(workspace.isTranslationCurrent(changed)).toBe(true);

  workspace.setTextInput("edited");
  expect(workspace.isTranslationCurrent(changed)).toBe(false);
  const edited = workspace.beginTranslation();
  workspace.setTextInput("edited");
  expect(workspace.isTranslationCurrent(edited)).toBe(true);
});

/** 原文或语言变更后，即使新请求失败或取消，也不能再复制、交换或固钉上一条译文。 */
test("edited input and language changes retire the result, dictionary and actions", () => {
  const previous = {
    source: "text", source_text: "apple", translated_text: "苹果", target_lang: "zh_cn",
    dictionary_entries: [{ headword: "apple", part_of_speech: "n.", translations: ["苹果"], source: "test" }],
  };
  const edits: Array<(workspace: Workspace) => void> = [
    (workspace) => workspace.setTextInput("banana"),
    (workspace) => workspace.setTargetLang("fr"),
    (workspace) => workspace.setSourceLang("en"),
  ];
  for (const edit of edits) {
    const workspace = renderWorkspaceUpdates(
      (state) => state.setResultSnapshot(previous),
      edit,
      (state) => {
        expect(state.snapshot.result).toBe("");
        expect(state.autoTranslationId).not.toBeNull();
        state.beginTranslation();
      },
      (state) => state.cancelTranslation(),
    );
    expect(workspace.translating).toBe(false);
    expect(workspace.snapshot.result).toBe("");
    expect(workspace.snapshot.dictionaryEntries).toEqual([]);
    expect(workspace.snapshot.targetLang).toBe("");
    expect(workspace.lastRequest).toBeNull();
    expect(workspace.autoTranslationId).toBeNull();
  }
});

/** 切页只读取保留的状态，已取消的输入必须等到下一次显式操作才能再次排队。 */
test("cancelled input stays unqueued across page mounts until a new intent", () => {
  const paused = renderWorkspaceUpdates(
    (state) => state.setTextInput("same input"),
    (state) => state.beginTranslation(),
    (state) => state.cancelTranslation(),
  );
  expect(paused.textInput).toBe("same input");
  expect(paused.autoTranslationId).toBeNull();
  const resumed = renderWorkspaceUpdates(
    (state) => state.setTextInput("same input"),
    (state) => state.beginTranslation(),
    (state) => state.cancelTranslation(),
    (state) => state.requestAutoTranslation(),
  );
  expect(resumed.autoTranslationId).not.toBeNull();
  expect(resumed.isTranslationCurrent(resumed.autoTranslationId!)).toBe(true);
});

/** 切换语言保留仅识别模式，第一次校对会排队，清空原文再丢弃行坐标。 */
test("OCR review survives language changes and editing keeps line references", () => {
  const lines = [{ text: "scan", confidence: 0.5, bbox: { x: 1, y: 2, width: 30, height: 8 } }];
  const cleared = renderWorkspaceUpdates(
    (state) => state.setOcrTextInput("scan", "image", lines, true),
    (state) => state.setTargetLang("fr"),
    (state) => {
      expect(state.snapshot.requiresReview).toBe(true);
      state.setTextInput("corrected scan");
    },
    (state) => {
      expect(state.snapshot.requiresReview).toBe(false);
      expect(state.autoTranslationId).not.toBeNull();
      expect(state.snapshot.textLines).toEqual(lines);
      expect(state.snapshot.sourceText).toBe("scan");
      state.setTextInput("");
    },
  );
  expect(cleared.snapshot.textLines).toEqual([]);
  expect(cleared.autoTranslationId).toBeNull();
});
