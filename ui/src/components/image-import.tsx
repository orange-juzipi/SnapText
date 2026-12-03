import { ImagePlus, Languages, Maximize2, MoreHorizontal } from "lucide-react";
import { useRef, type ChangeEvent } from "react";
import { Button } from "@/components/ui/button";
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
export function ImagePickerButton({ labels, busy, onFile }: {
  /** 当前界面语言。 */
  labels: Labels;
  /** 识别期间锁定文件操作。 */
  busy: boolean;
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
      <Button className="import-action" variant="secondary" disabled={busy} title={labels.imageImportHint} onClick={() => fileInput.current?.click()}>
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
  /** 识别期间锁定文件操作。 */
  busy: boolean;
  /** 当前平台对应的识别与翻译操作名称。 */
  processLabel: string;
  /** 图像增强对话框是否展开。 */
  settingsOpen: boolean;
  /** 打开放大预览及裁剪工具。 */
  onPreview: () => void;
  /** 识别并翻译当前选区或整图。 */
  onProcess: () => void;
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
        <Button size="sm" variant="secondary" disabled={busy} onClick={onProcess}><Languages size={15} />{processLabel}</Button>
        <Button size="icon" variant="ghost" disabled={busy} aria-label={labels.more} title={labels.more} aria-expanded={settingsOpen} aria-controls="workspace-image-preprocess" onClick={onSettings}>
          <MoreHorizontal size={18} />
        </Button>
      </div>
    </div>
  );
}
