import { expect, test } from "bun:test";
import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { LanguageCombobox } from "../src/components/language-combobox";
import { labelsForLanguage } from "../src/lib/labels";

/** 渲染收起的源语言按钮，区分用户选择和本地识别提示。 */
function renderSourceLanguage(value: string, resolvedLanguage: string, uiLanguage = "zh") {
  const labels = labelsForLanguage(uiLanguage);
  return renderToStaticMarkup(createElement(LanguageCombobox, {
    value,
    resolvedLanguage,
    resolvedLabelFormat: labels.autoDetectedLanguage,
    labels,
    uiLanguage,
    includeAuto: true,
    ariaLabel: labels.sourceLanguage,
    /** 静态渲染不触发选择。 */
    onChange: () => {},
  }));
}

/** 只有自动模式已识别出语言时，才同时显示语言和模式。 */
test("shows the detected source alongside automatic mode in both locales", () => {
  expect(renderSourceLanguage("auto", "auto")).toContain(">自动识别<");
  expect(renderSourceLanguage("auto", "en")).toContain(">英语（自动识别）<");
  expect(renderSourceLanguage("auto", "en", "en")).toContain(">English (auto)<");
});

/** 手动选择覆盖本地推断，不能继续显示自动标记。 */
test("keeps an explicit language independent of the local hint", () => {
  const markup = renderSourceLanguage("ja", "en");
  expect(markup).toContain(">日语<");
  expect(markup).not.toContain("自动识别");
});
