import type { TextLine } from "@/lib/types";

/** 原生截图会话与主工作区任务代次的绑定。 */
export type OcrSession = {
  /** 截图创建时分配的唯一会话标识。 */
  sessionId: string;
  /** 接收 OCR 开始事件时取得的工作区任务代次。 */
  runId: number;
  /** 识别开始时的自动翻译开关。 */
  autoAtStart?: boolean;
  /** 本次截图的显式选择，供重试使用。 */
  mode?: boolean | null;
};

/** 仅接受仍拥有工作区的同一次截图事件，拒绝旧结果和旧失败。 */
export function isCurrentOcrSession(
  session: OcrSession | null,
  sessionId: string,
  isTranslationCurrent: (runId: number) => boolean,
) {
  return session !== null && session.sessionId === sessionId && isTranslationCurrent(session.runId);
}

/** 云端可能省略空行或整页的坐标。按阅读顺序匹配，返回文本框使用的 UTF-16 选区。 */
export function ocrLineSelectionRange(sourceText: string, lines: Pick<TextLine, "text">[], lineIndex: number) {
  if (!lines[lineIndex]?.text.trim()) return null;

  // textarea 将换行统一为 LF，保留其余所有空白和重复文本的实际位置。
  const rows = sourceText.replace(/\r\n?/g, "\n").split("\n");
  let offset = 0;
  let rowIndex = 0;
  for (let index = 0; index <= lineIndex; index++) {
    const text = lines[index].text;
    if (!text.trim()) continue;
    const normalized = text.trim().replace(/\s+/g, " ");
    while (rowIndex < rows.length) {
      const row = rows[rowIndex++];
      const start = offset;
      offset += row.length + 1;
      const column = row.indexOf(text);
      if (column < 0 && !row.replace(/\s+/g, " ").includes(normalized)) continue;
      if (index !== lineIndex) break;
      // 字间空格不同的情况下选中整行，避免将归一化的列号套到原文上。
      if (column < 0) return { start, end: start + row.length };
      return { start: start + column, end: start + column + text.length };
    }
  }
  return null;
}
