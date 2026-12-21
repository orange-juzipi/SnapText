#![cfg(target_os = "macos")]

use std::{io::Cursor, process::Stdio, time::Duration};

use image::{DynamicImage, ImageFormat, Rgb, RgbImage};
use snaptext_core::ocr::TextLine;
use tokio::{io::AsyncWriteExt, process::Command, time::timeout};

/// 用真实桌面程序验证重试入口。空白选区也必须正常返回，不能进入窗口或开发服务器启动流程。
#[tokio::test]
async fn vision_worker_returns_empty_lines_and_exits() {
    let mut png = Vec::new();
    DynamicImage::ImageRgb8(RgbImage::from_pixel(400, 74, Rgb([255; 3])))
        .write_to(&mut Cursor::new(&mut png), ImageFormat::Png)
        .expect("encode blank selection");

    let mut child = Command::new(env!("CARGO_BIN_EXE_snaptext-tauri"))
        .arg("--snaptext-vision-worker")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .expect("start worker");
    let mut input = child.stdin.take().expect("worker stdin");
    input.write_all(&png).await.expect("send selection");
    drop(input);

    let output = timeout(Duration::from_secs(60), child.wait_with_output())
        .await
        .expect("worker timed out")
        .expect("wait for worker");
    assert!(output.status.success());
    let lines = serde_json::from_slice::<Result<Vec<TextLine>, serde_json::Value>>(&output.stdout)
        .expect("worker must only print a JSON result")
        .expect("recognize blank selection");
    assert!(lines.is_empty());
}
