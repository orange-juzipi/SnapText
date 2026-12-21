use serde::{Deserialize, Serialize};

pub mod cloud;
#[cfg(feature = "local-ocr")]
mod local;
#[cfg(feature = "local-ocr")]
pub use local::*;

/// 桌面端识别和本机重试共用的单张图片像素上限。
pub const MAX_IMAGE_PIXELS: u64 = 24_000_000;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct TextLine {
    /// 此行识别出的原文。
    pub text: String,
    /// 相对识别图片左上角的像素矩形。
    pub bbox: BBox,
    /// 识别置信度，取值 0 到 1。
    pub confidence: f32,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
pub struct BBox {
    /// 矩形左边缘的横坐标。
    pub x: u32,
    /// 矩形上边缘的纵坐标。
    pub y: u32,
    /// 矩形宽度，单位为像素。
    pub width: u32,
    /// 矩形高度，单位为像素。
    pub height: u32,
}

/// 桌面端各平台共用的识别结果。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct OcrTextResult {
    /// 可供翻译、编辑和复制的完整原文。
    pub source_text: String,
    /// 服务提供的逐行识别信息。
    pub text_lines: Vec<TextLine>,
}

/// 按视觉行和横向位置排列本地识别结果。
pub fn sort_text_lines_for_reading(lines: &mut [TextLine]) {
    // Group boxes that occupy the same visual row before sorting left-to-right. A plain
    // `(y, x)` sort interleaves columns and becomes unstable when detector boxes have
    // slightly different top edges.
    let mut pending = lines.to_vec();
    pending.sort_by_key(|line| (line.bbox.y, line.bbox.x));
    let mut rows: Vec<Vec<TextLine>> = Vec::new();
    for line in pending {
        if let Some(row) = rows
            .iter_mut()
            .find(|row| row.iter().any(|existing| same_reading_row(existing, &line)))
        {
            row.push(line);
        } else {
            rows.push(vec![line]);
        }
    }

    let ordered = rows
        .into_iter()
        .flat_map(|mut row| {
            row.sort_by_key(|line| (line.bbox.x, line.bbox.y));
            row
        })
        .collect::<Vec<_>>();
    lines.clone_from_slice(&ordered);
}

/// Removes only overlapping detector duplicates while preserving repeated text at different locations.
fn deduplicate_text_lines(lines: &mut Vec<TextLine>) {
    let mut unique = Vec::with_capacity(lines.len());
    for line in lines.drain(..) {
        let duplicate_index = unique.iter().position(|existing: &TextLine| {
            existing.text.trim() == line.text.trim()
                && bbox_overlap_ratio(&existing.bbox, &line.bbox) >= 0.5
        });
        if let Some(index) = duplicate_index {
            if line.confidence > unique[index].confidence {
                unique[index] = line;
            }
        } else {
            unique.push(line);
        }
    }
    *lines = unique;
}

/// Reports whether two OCR boxes belong to the same visual text row.
fn same_reading_row(left: &TextLine, right: &TextLine) -> bool {
    let left_top = left.bbox.y;
    let right_top = right.bbox.y;
    let left_bottom = left_top.saturating_add(left.bbox.height);
    let right_bottom = right_top.saturating_add(right.bbox.height);
    let overlap = left_bottom
        .min(right_bottom)
        .saturating_sub(left_top.max(right_top));
    let min_height = left.bbox.height.max(1).min(right.bbox.height.max(1));
    let center_left = left_top.saturating_add(left.bbox.height / 2);
    let center_right = right_top.saturating_add(right.bbox.height / 2);
    overlap.saturating_mul(3) >= min_height
        || center_left.abs_diff(center_right).saturating_mul(2) <= min_height
}

/// Returns the overlap ratio relative to the smaller OCR box.
fn bbox_overlap_ratio(left: &BBox, right: &BBox) -> f32 {
    let left_edge = left.x.max(right.x) as u64;
    let top_edge = left.y.max(right.y) as u64;
    let right_edge = left
        .x
        .saturating_add(left.width)
        .min(right.x.saturating_add(right.width)) as u64;
    let bottom_edge = left
        .y
        .saturating_add(left.height)
        .min(right.y.saturating_add(right.height)) as u64;
    let intersection = right_edge.saturating_sub(left_edge) * bottom_edge.saturating_sub(top_edge);
    let smaller =
        (left.width as u64 * left.height as u64).min(right.width as u64 * right.height as u64);
    if smaller == 0 {
        0.0
    } else {
        intersection as f32 / smaller as f32
    }
}

/// 合并本地识别框并按阅读顺序生成可翻译的原文。
pub fn aggregate_text(lines: &[TextLine]) -> String {
    let mut sorted = lines.to_vec();
    deduplicate_text_lines(&mut sorted);
    sort_text_lines_for_reading(&mut sorted);
    sorted
        .into_iter()
        .map(|line| line.text)
        .filter(|text| !text.trim().is_empty())
        .collect::<Vec<_>>()
        .join("\n")
}
