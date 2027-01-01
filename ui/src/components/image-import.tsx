import { ChevronDown, ImagePlus, Languages, Maximize2, MoreHorizontal, ScanLine, ScanText, Settings2 } from "lucide-react";
import { useRef, type ChangeEvent } from "react";
import { Button } from "@/components/ui/button";
import { DropdownMenu, DropdownMenuContent, DropdownMenuItem, DropdownMenuTrigger } from "@/components/ui/dropdown-menu";
import type { OcrMode } from "@/lib/types";
import type { Labels } from "@/lib/labels";

/** 保存 OCR 原图及其像素尺寸，用于预览和选区坐标换算。 */
export type ImageInput = {
  /** 供预览与原生 OCR 共用的数据地址。 */
  dataUrl: string;
  /** 原图宽度，单位为像素。 */
  width: number;
  /** 原图高度，单位为像素。 */
  height: number;
  /** 导入栏中显示的文件名。 */
  name: string;
};

/** 从标题栏导入或替换图片，再交给工作台统一验证。 */
export function ImagePickerButton({ labels, onFile }: {
  /** 当前界面语言。 */
  labels: Labels;
  /** 接收用户选中的文件。 */
  onFile: (file: File) => void;
}) {
  const fileInput = useRef<HTMLInputElement>(null);

  /** 重置文件选择框，使同一张图片也可以再次导入。 */
  function chooseFile(event: ChangeEvent<HTMLInputElement>) {
    const file = event.target.files?.[0];
    if (file) onFile(file);
    event.target.value = "";
  }

  return (
    <>
      <input ref={fileInput} type="file" accept="image/png,image/jpeg,image/webp" hidden onChange={chooseFile} />
      <Button className="import-action" variant="secondary" title={labels.imageImportHint} onClick={() => fileInput.current?.click()}>
        <ImagePlus size={16} aria-hidden="true" />{labels.selectImage}
      </Button>
    </>
  );
}

/** 仅在已有原图时提供文件预览、识别和增强操作。 */
export function ImageAttachment({ image, labels, previewFilter, busy, processLabel, settingsOpen, onPreview, onProcess, onSettings }: {
  /** 已导入的图片。 */
  image: ImageInput;
  /** 当前界面语言。 */
  labels: Labels;
  /** 与图像增强设置同步的缩略图滤镜。 */
  previewFilter: string;
  /** 当前识别尚未结束，禁止对同一份未修改图片重复发起识别。 */
  busy: boolean;
  /** 当前平台对应的识别与翻译操作名称。 */
  processLabel: string;
  /** 图像增强对话框是否展开。 */
  settingsOpen: boolean;
  /** 打开放大预览及裁剪工具。 */
  onPreview: () => void;
  /** 本次识别模式适用于当前选区或整图。 */
  onProcess: (mode: OcrMode) => void;
  /** 打开识别增强与其余图片操作。 */
  onSettings: () => void;
}) {
  return (
    <div className="import-preview" aria-busy={busy}>
      <button className="workspace-image-thumbnail-button" type="button" aria-label={labels.viewImage} onClick={onPreview}>
        <img className="workspace-image-preview" src={image.dataUrl} alt={labels.imagePreviewAlt} draggable={false} style={{ filter: previewFilter }} />
        <span className="workspace-image-zoom-hint" aria-hidden="true"><Maximize2 size={14} /></span>
      </button>
      <div className="import-file">
        <strong title={image.name}>{image.name}</strong>
        <span>{image.width} × {image.height} px</span>
      </div>
      <div className="import-actions">
        <OcrAction labels={labels} label={processLabel} disabled={busy} onRun={onProcess} />
        <Button size="icon" variant="ghost" aria-label={labels.more} title={labels.more} aria-expanded={settingsOpen} aria-controls="workspace-image-preprocess" onClick={onSettings}>
          <MoreHorizontal size={18} />
        </Button>
      </div>
    </div>
  );
}

/** 主操作跟随全局设置，菜单只为当前一次识别覆盖偏好。 */
export function OcrAction({ labels, label, disabled, screenshot, onRun }: {
  /** 当前界面语言。 */
  labels: Labels;
  /** 主按钮展示的平台操作名称。 */
  label: string;
  /** 当前输入是否正在识别。 */
  disabled?: boolean;
  /** 截图入口使用主色按钮。 */
  screenshot?: boolean;
  /** 传给截图会话或图片识别的一次性操作。 */
  onRun: (mode: OcrMode) => void;
}) {
  const variant = screenshot ? "primary" : "secondary";
  const Icon = screenshot ? ScanLine : ScanText;
  return (
    <div className="ocr-action">
      <Button type="button" size="sm" variant={variant} disabled={disabled} onClick={() => onRun("follow")}>
        <Icon size={16} aria-hidden="true" />{label}
      </Button>
      <DropdownMenu>
        <DropdownMenuTrigger asChild>
          <Button type="button" size="icon" variant={variant} disabled={disabled} aria-label={label + " · " + labels.chooseOcrMode} title={labels.chooseOcrMode}>
            <ChevronDown size={14} aria-hidden="true" />
          </Button>
        </DropdownMenuTrigger>
        <DropdownMenuContent align="end">
          <DropdownMenuItem onSelect={() => onRun("follow")}><Settings2 size={15} />{labels.followAuto}</DropdownMenuItem>
          <DropdownMenuItem onSelect={() => onRun("only")}><ScanText size={15} />{labels.imageOcrOnly}</DropdownMenuItem>
          <DropdownMenuItem onSelect={() => onRun("translate")}><Languages size={15} />{labels.ocrAndTranslate}</DropdownMenuItem>
        </DropdownMenuContent>
      </DropdownMenu>
    </div>
  );
}
