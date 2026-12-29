import { expect, test } from "bun:test";
import { boxFromPoints, cropSelectionStyle, selectionToRegion } from "../src/lib/selection";

/** 反向拖动也保留最终释放坐标，并按 Retina 比例换算。 */
test("converts the final drag position into physical screenshot pixels", () => {
  const selection = boxFromPoints(100, 90, 30, 20);
  expect(selectionToRegion(selection, { width: 800, height: 600 }, 400, 300))
    .toEqual({ x: 60, y: 40, width: 140, height: 140 });
});

/** 拖动超出预览时只提交截图内的有效区域。 */
test("clips selections at the image boundary", () => {
  expect(selectionToRegion({ x: -10, y: 290, width: 40, height: 30 }, { width: 800, height: 600 }, 400, 300))
    .toEqual({ x: 0, y: 580, width: 60, height: 20 });
});

/** 无效尺寸和点击不能产生原生命令中的空选区或非有限坐标。 */
test("rejects empty and non-finite selections", () => {
  const meta = { width: 800, height: 600 };
  expect(selectionToRegion(boxFromPoints(10, 10, 10, 10), meta, 400, 300)).toBeNull();
  expect(selectionToRegion({ x: NaN, y: 0, width: 10, height: 10 }, meta, 400, 300)).toBeNull();
  expect(selectionToRegion({ x: 0, y: 0, width: 10, height: 10 }, meta, 0, 300)).toBeNull();
});

/** 竖图与超宽图都能选到最后一行，改变窗口大小后裁剪区域仍落在同一组像素。 */
test("keeps the crop aligned with portrait and ultrawide image previews after resizing", () => {
  for (const image of [{ width: 1000, height: 2000 }, { width: 8000, height: 1000 }]) {
    for (const scale of [0.1, 0.2]) {
      const width = image.width * scale;
      const height = image.height * scale;
      const selection = boxFromPoints(width, height, width / 4, height / 2);
      const crop = selectionToRegion(selection, image, width, height, 4);
      expect(crop).toEqual({
        x: image.width / 4, y: image.height / 2, width: image.width * 0.75, height: image.height / 2,
      });
      expect(cropSelectionStyle(crop!, image)).toEqual({ left: "25%", top: "50%", width: "75%", height: "50%" });
      expect(selectionToRegion(boxFromPoints(0, 0, 3, height), image, width, height, 4)).toBeNull();
    }
  }
});
