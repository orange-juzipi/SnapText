import { expect, test } from "bun:test";
import { createElement, useRef } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { WorkspaceStateProvider, useWorkspaceController, useWorkspaceState, type DictationDraft } from "../src/app/workspace-state";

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

/** 中途停顿只更新草稿，最终结果修正临时转写，并且只排队一次。 */
test("dictation queues only the final transcript and ignores repeated completions", () => {
  let draft: DictationDraft;
  const completed = renderWorkspaceUpdates(
    (state) => state.setTextInput("first"),
    (state) => {
      draft = state.beginDictation();
      draft.update("second");
    },
    (state) => {
      expect(state.textInput).toBe("first second");
      expect(state.autoTranslationId).toBeNull();
      draft.update("second third");
    },
    (state) => {
      expect(state.textInput).toBe("first second third");
      expect(state.autoTranslationId).toBeNull();
      draft.finish("second, third.");
      draft.finish("stale");
      draft.update("late");
    },
  );
  expect(completed.textInput).toBe("first second, third.");
  expect(completed.autoTranslationId).not.toBeNull();
  expect(completed.isTranslationCurrent(completed.autoTranslationId!)).toBe(true);
});

/** 原生停止未返回文字时保留最后的草稿，并保持中文和标点的拼接方式。 */
test("empty final results keep the latest voice draft", () => {
  for (const [prefix, transcript, expected] of [["你", "好", "你好"], ["hello", "!", "hello!"], ["hello", "world", "hello world"]]) {
    const state = renderWorkspaceUpdates(
      (workspace) => workspace.setTextInput(prefix),
      (workspace) => {
        const draft = workspace.beginDictation();
        draft.update(transcript);
        draft.finish("");
      },
    );
    expect(state.textInput).toBe(expected);
    expect(state.autoTranslationId).not.toBeNull();
  }
});

/** 没有听到声音或用户拒绝授权时，恢复被打断的输入防抖，已取消的翻译保持取消。 */
test("empty or failed dictation only resumes previously queued input", () => {
  for (const transcript of ["", null]) {
    const resumed = renderWorkspaceUpdates(
      (state) => state.setTextInput("pending"),
      (state) => expect(state.beginDictation().finish(transcript)).toBe(false),
    );
    expect(resumed.textInput).toBe("pending");
    expect(resumed.autoTranslationId).not.toBeNull();
    expect(resumed.isTranslationCurrent(resumed.autoTranslationId!)).toBe(true);

    const cancelled = renderWorkspaceUpdates(
      (state) => state.setTextInput("cancelled"),
      (state) => state.cancelTranslation(),
      (state) => state.beginDictation().finish(transcript),
    );
    expect(cancelled.autoTranslationId).toBeNull();
  }
});

/** 给识别文字追加听写后仍可对照原来的行，识别报错时保留草稿供手动处理。 */
test("dictation keeps OCR provenance and leaves failed partials for review", () => {
  const lines = [{ text: "scan", confidence: 0.8, bbox: { x: 1, y: 2, width: 30, height: 8 } }];
  const result = renderWorkspaceUpdates(
    (state) => state.setOcrTextInput("scan", "image", lines, "only"),
    (state) => {
      const draft = state.beginDictation();
      draft.update("more");
      draft.finish(null);
      draft.update("late");
    },
  );
  expect(result.snapshot.sourceKind).toBe("image");
  expect(result.snapshot.sourceText).toBe("scan");
  expect(result.snapshot.textLines).toEqual(lines);
  expect(result.textInput).toBe("scan more");
  expect(result.autoTranslationId).toBeNull();
});

/** 人工编辑、清空和原生任务都可立即接管输入框，即使停止录音的响应尚未返回。 */
test("a superseded recording cannot overwrite edited, cleared or selected text", () => {
  const actions: Array<[(state: Workspace) => void, string]> = [
    [(state) => state.setTextInput("edited"), "edited"],
    [(state) => state.clearTextPanels(), ""],
    [(state) => state.setOcrTextInput("selection", "selection"), "selection"],
    [(state) => state.setOcrTextInput("recognized", "screenshot"), "recognized"],
    [(state) => state.beginDictation().update("new"), "draft new"],
  ];
  for (const [replace, expected] of actions) {
    const result = renderWorkspaceUpdates((state) => {
      const old = state.beginDictation();
      old.update("draft");
      replace(state);
      expect(old.isCurrent()).toBe(false);
      old.update("late partial");
      old.finish("late final");
    });
    expect(result.textInput).toBe(expected);
    if (expected !== "edited") expect(result.autoTranslationId).toBeNull();
  }
});

/** 历史重译始终使用记录里的目标语言，且恢复操作本身不会再提交翻译。 */
test("opening history restores the language pair without queueing another request", () => {
  for (const [stored, expected] of [["fr", "fr"], ["zh-CN", "zh_cn"], ["", "auto"]]) {
    const restored = renderWorkspaceUpdates(
      (state) => {
        state.setSourceLang("ja");
        state.setTargetLang("de");
        state.setTextInput("old input");
      },
      (state) => state.setResultFromHistory({
        id: 7, created_at: 42, source: "text", source_text: "apple", translated_text: "pomme", target_lang: stored,
      }),
      (state) => {
        // 重新选中已恢复的语言也应保留这条译文。
        state.setSourceLang("auto");
        state.setTargetLang(expected);
      },
    );
    expect(restored.sourceLang).toBe("auto");
    expect(restored.targetLang).toBe(expected);
    expect(restored.snapshot.targetLang).toBe(expected);
    expect(restored.snapshot.result).toBe("pomme");
    expect(restored.autoTranslationId).toBeNull();
  }
});

/** 切换语言保留仅识别模式，校对时保留手动翻译模式，清空原文再丢弃行坐标。 */
test("OCR review survives language changes and editing keeps line references", () => {
  const lines = [{ text: "scan", confidence: 0.5, bbox: { x: 1, y: 2, width: 30, height: 8 } }];
  const cleared = renderWorkspaceUpdates(
    (state) => state.setOcrTextInput("scan", "image", lines, "only"),
    (state) => state.setTargetLang("fr"),
    (state) => {
      expect(state.snapshot.requiresReview).toBe(true);
      state.setTextInput("corrected scan");
    },
    (state) => {
      expect(state.snapshot.requiresReview).toBe(false);
      expect(state.autoTranslationId).toBeNull();
      expect(state.translationMode).toBe("only");
      expect(state.snapshot.textLines).toEqual(lines);
      expect(state.snapshot.sourceText).toBe("scan");
      state.setTextInput("");
    },
  );
  expect(cleared.snapshot.textLines).toEqual([]);
  expect(cleared.autoTranslationId).toBeNull();
});

/** 听写、主动请求自动翻译、截图失败以及取消翻译都应保留仅识别状态。 */
test("OCR only stays manual until a successful translation or replacement", () => {
  const sent = renderWorkspaceUpdates(
    (state) => state.setOcrTextInput("scan", "screenshot", [], "only", true),
    (state) => {
      expect(state.immediateTranslationId).toBeNull();
      state.beginDictation().finish("added");
    },
    (state) => {
      expect(state.textInput).toContain("added");
      state.requestAutoTranslation();
      state.setSourceLang("fr");
    },
    (state) => {
      expect(state.autoTranslationId).toBeNull();
      state.beginOcr();
    },
    (state) => state.cancelTranslation(),
    (state) => {
      expect(state.translationMode).toBe("only");
      state.beginTranslation();
    },
    (state) => state.cancelTranslation(),
    (state) => {
      expect(state.translationMode).toBe("only");
      state.setTranslationResultOnly({
        source: "screenshot", source_text: state.textInput, translated_text: "结果", target_lang: "zh",
      });
    },
    (state) => state.setTextInput("after translation"),
  );
  expect(sent.translationMode).toBe("follow");
  expect(sent.autoTranslationId).not.toBeNull();
});

/** 旧图片任务、识别后的立即翻译和校对防抖只允许最后一个任务写入。 */
test("replacing OCR invalidates older tasks and queued translation", () => {
  const ids: number[] = [];
  const active = renderWorkspaceUpdates(
    (state) => ids.push(state.beginOcr()),
    (state) => ids.push(state.beginOcr()),
    (state) => ids.push(state.beginOcr()),
    (state) => {
      expect(ids.map(state.isTranslationCurrent)).toEqual([false, false, true]);
      state.setOcrTextInput("third", "image", [], "translate", true);
    },
    (state) => {
      expect(state.autoTranslationId).toBeNull();
      ids.push(state.immediateTranslationId!);
      state.setTextInput("third edited");
    },
  );
  expect(ids.some(active.isTranslationCurrent)).toBeFalse();
  expect(active.immediateTranslationId).toBeNull();
  expect(active.autoTranslationId).not.toBeNull();
});

/** 纯原文收藏只恢复可校对的文字，打开、输入和切换语言均不主动发起请求。 */
test("opening an original favorite returns to manual translation without stale output", () => {
  const restored = renderWorkspaceUpdates(
    (state) => state.setResultFromHistory({
      id: 5, created_at: 1, source: "image", source_text: "old", translated_text: "旧", target_lang: "zh_cn",
    }),
    (state) => state.setResultFromHistory({
      id: 6, created_at: 2, source: "screenshot", source_text: "  new\n\n", translated_text: "", target_lang: "",
    }),
    (state) => {
      expect(state.snapshot.result).toBe("");
      expect(state.textInput).toBe("  new\n\n");
      state.setTextInput("  new\n\nedited");
    },
    (state) => state.setTargetLang("ja"),
  );
  expect(restored.snapshot.sourceKind).toBe("screenshot");
  expect(restored.translationMode).toBe("only");
  expect(restored.autoTranslationId).toBeNull();
  expect(restored.immediateTranslationId).toBeNull();
});
