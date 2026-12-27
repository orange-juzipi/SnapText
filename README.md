# SnapText

SnapText 是一款桌面截图识字和翻译工具。框选屏幕、导入图片或选中一段文字，即可复制原文、翻译或朗读。下载 macOS 和 Windows 安装包请前往 [GitHub Releases](https://github.com/orange-juzipi/SnapText/releases)。Linux 支持从源码构建 deb 包。

## 使用

| 操作 | 默认方式 |
| --- | --- |
| 截图识字 | 按 `Alt+W`（macOS 为 `Option+W`），拖动框选要识别的区域 |
| 划词翻译 | 在其他应用中选中文字，按 `Alt+E`（macOS 为 `Option+E`） |
| 图片识别 | 将 PNG、JPEG 或 WebP 图片拖入或粘贴到主窗口，可先裁剪再识别 |

默认翻译服务 SnapText Cloud 无需 API Key。在主页点击当前服务可切换 Google 网页翻译、Index-Translate、DeepL 等。快捷键可在设置中修改。

### OCR 与隐私

| 平台 | 默认 OCR | 使用条件 |
| --- | --- | --- |
| macOS | Apple Vision，在本机识别 | 截图需屏幕录制权限，划词需允许 SnapText 访问文字所在的应用 |
| Windows | SnapText Cloud，联网识别 | 自动注册设备，无需安装模型或配置密钥 |
| Linux | SnapText Cloud，联网识别 | 无需安装模型或配置密钥。Wayland 截图还需桌面门户授权 |

macOS 划词授权可从 SnapText 的“设置 → 诊断 → 划词权限”打开。在“系统与 App 保护覆盖”中添加 SnapText，再选取要划词的应用（如 Safari）。如果系统显示“辅助功能”，开启 SnapText 即可。

macOS 默认只在本机识别。可在“设置 → 界面”开启“本机识别失败时使用云端”。本机识别报错或未找到文字时，SnapText 会将本次截图选区或图片裁剪区域发送至 SnapText Cloud 重试。开启后粘贴图片会先显示预览，点击识别后才可能上传。未裁剪的图片会整张上传。

Windows 和 Linux 在松开截图选区时上传所选区域。导入或粘贴的图片在点击“云端识别并翻译”后上传，未裁剪时发送整张图片。

云端 OCR 独立于翻译源。翻译时，识别出的文字会发送到所选翻译服务。历史记录和设备私钥保存在本机。

## 从源码运行

安装 Rust 1.100.1 或更高版本、Python 3、Bun、Make 和 [Tauri 系统依赖](https://v2.tauri.app/start/prerequisites/)，然后在仓库根目录运行：

```sh
make init
make dev
```

默认连接官方云服务。调试已在本机运行的云后端时使用 `make dev-local`。macOS 开发者如需切换到本地 PaddleOCR，可参考[模型说明](models/README.md)。

## 打包与发布

`make package` 生成当前平台的安装包。macOS 产物为 ad-hoc 签名的应用 ZIP，Windows 为 NSIS 安装包，Linux 为 deb 包。测试和发版步骤见[贡献指南](CONTRIBUTING.md#发布检查)。

[MIT 许可证](LICENSE-MIT)
