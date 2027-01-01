import { expect, test } from "bun:test";
import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { WorkspaceStateProvider, useWorkspaceState } from "../src/app/workspace-state";
import { isCurrentOcrSession, ocrLineSelectionRange } from "../src/lib/ocr-session";

/** 通过真实工作区取得同步代次 API，以覆盖 OCR 和新输入之间的竞争。 */
function createWorkspace() {
  let workspace: ReturnType<typeof useWorkspaceState> | undefined;
  /** 在 Provider 中取得待验证的上下文。 */
  function Probe() {
    workspace = useWorkspaceState();
    return null;
  }
  renderToStaticMarkup(createElement(WorkspaceStateProvider, { children: createElement(Probe) }));
  return workspace!;
}

/** 新划词、手动编辑或语言更改必须同时废弃旧 OCR 的成功和失败事件。 */
test("new workspace work invalidates pending OCR events", () => {
  const workspace = createWorkspace();
  const mutations = [
    () => workspace.setOcrTextInput("new selected text", "selection"),
    () => workspace.setTextInput("edited text"),
    () => workspace.setTargetLang("fr"),
    () => workspace.beginTranslation(),
  ];
  for (const mutate of mutations) {
    const session = { sessionId: "capture", runId: workspace.beginTranslation() };
    expect(isCurrentOcrSession(session, "capture", workspace.isTranslationCurrent)).toBe(true);
    mutate();
    expect(isCurrentOcrSession(session, "capture", workspace.isTranslationCurrent)).toBe(false);
  }
});

/** 新截图开始后，旧会话事件不能消费或结束新截图的等待状态。 */
test("only the matching screenshot session may complete the current OCR", () => {
  const workspace = createWorkspace();
  const oldSession = { sessionId: "old", runId: workspace.beginTranslation() };
  const newSession = { sessionId: "new", runId: workspace.beginTranslation() };
  expect(isCurrentOcrSession(oldSession, "old", workspace.isTranslationCurrent)).toBe(false);
  expect(isCurrentOcrSession(newSession, "old", workspace.isTranslationCurrent)).toBe(false);
  expect(isCurrentOcrSession(newSession, "new", workspace.isTranslationCurrent)).toBe(true);
});

/** 已消费或卸载的截图会话不能接受重复完成通知。 */
test("completed or disposed OCR sessions reject duplicate events", () => {
  const workspace = createWorkspace();
  expect(isCurrentOcrSession(null, "capture", workspace.isTranslationCurrent)).toBe(false);
});

/** 坐标数组可比原文短，第二次出现的同一行必须选中正确位置。 */
test("OCR review accounts for missing rows, repeated text and textarea line endings", () => {
  const source = "首屏 📄\r\n  test\r\n\r\n\r\n    test";
  const displayed = source.replace(/\r\n/g, "\n");
  const lines = [{ text: "test" }, { text: "test" }];
  expect(ocrLineSelectionRange(source, lines, 0)).toEqual({ start: 8, end: 12 });
  const start = displayed.lastIndexOf("test");
  expect(ocrLineSelectionRange(source, lines, 1)).toEqual({ start, end: start + 4 });
  expect(ocrLineSelectionRange(source, lines, 2)).toBeNull();
});

/** 本地空行可含坐标，文本间距被引擎改变时只定位原文对应行。 */
test("OCR review preserves offsets around blank metadata and collapsed whitespace", () => {
  const lines = [{ text: "a" }, { text: "" }, { text: "b c" }];
  const source = "a\n\n  b    c";
  expect(ocrLineSelectionRange(source, lines, 1)).toBeNull();
  expect(ocrLineSelectionRange(source, lines, 2)).toEqual({ start: 3, end: source.length });
  expect(ocrLineSelectionRange("a\n\nd", lines, 2)).toBeNull();
});
