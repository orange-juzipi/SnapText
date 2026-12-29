# 参与 SnapText 开发

感谢你为 SnapText 提交问题、文档或代码。提交前请先阅读本文件。不要在公开 issue、Pull Request 或日志中粘贴密钥、设备私钥和用户数据。

## 开发环境

SnapText 是 Rust workspace、Tauri 2 和 React/Vite 应用。开始前请安装：

- Rust toolchain 1.100.1 或更高版本
- Python 3
- Bun

初始化依赖并安装本地 Tauri CLI：

```bash
make init
```

运行桌面开发模式：

```bash
make dev
```

OCR 模型不在 Git 仓库中。需要验证 Paddle OCR 时，按照 [模型说明](models/README.md) 安装模型，并显式设置 `SNAPTEXT_OCR_MODEL_DIR`。

## 提交前检查

代码变更至少运行与改动相关的检查；涉及跨平台或发布链路时运行完整发布预检：

```bash
cargo fmt --all -- --check
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo build --workspace
python3 scripts/test_build_frontend.py
python3 scripts/build_frontend.py
python3 scripts/release_preflight.py
```

真实 OCR smoke test 依赖本地模型，默认不会在普通测试中执行：

```bash
SNAPTEXT_OCR_ENGINE=paddle SNAPTEXT_OCR_MODEL_DIR="$PWD/models" cargo test -p snaptext-core --test ocr_smoke -- --ignored --nocapture
```

图片入口接受最大 25 MiB、解码后不超过 2400 万像素的图片。翻译请求上限为每批 8 条、每条 12,000 字符、总计 24,000 字符。

## 代码约定

- Rust 使用 `rustfmt`，模块、函数和变量使用 `snake_case`，类型使用 `PascalCase`。
- 与 Tauri 或浏览器无关的逻辑放在 `crates/snaptext-core`。
- 新增公开行为时补充测试；平台相关行为、OCR 假设和发布规则用简短注释说明。
- 前端保持 React/Vite 入口和现有 UI 组件约定，不要提交 `ui/dist` 或 `ui/node_modules`。
- 不要提交 API key、签名私钥、真实用户数据、OCR 模型二进制或发布证据原件。

## Pull Request

Pull Request 请说明变更目的、影响范围和已运行的验证命令。涉及界面、窗口、权限、打包或发布流程时，请附截图、复现步骤或 QA 记录。保持每个 PR 聚焦一个主题，避免把无关的格式化或生成物混入变更。

提交信息建议使用简短的 `<scope>: <summary>` 格式，例如 `文档: 更新模型说明`。提交信息使用中文；发布流程见下文。

## 发布检查

GitHub Actions 已配置 macOS、Windows、Linux 三平台基础检查矩阵。需要单独验证当前平台时，也可以直接调用 `python3 scripts/package_desktop.py`。

常用发布顺序如下：

```bash
python3 scripts/release_preflight.py
python3 scripts/verify_translator_providers.py
python3 scripts/verify_desktop_bundles.py --platform all
```

`--platform all` 只验证汇总安装包产物，默认从 `target/release/bundle/` 读取，要求按 `dmg/`、`macos/`、`msi/`、`nsis/`、`deb/`、`rpm/`、`appimage/` 子目录收集完整三平台发布产物；macOS 还需 updater 归档和签名。发布前不要在该目录混入其他版本或未知命名的 `SnapText` 安装包。此完整门禁比当前 tag 工作流发布的 macOS ZIP 与 Windows NSIS 产物集合更严格，不能仅用这两个产物通过。

三平台产物汇总后，使用与安装包一致的版本和当前提交生成 release manifest，输出到产物目录之外的 `dist/`：

```bash
release_version="$(python3 -c 'import json; print(json.load(open("crates/snaptext-tauri/tauri.conf.json"))["version"])')"
python3 scripts/generate_release_manifest.py --artifact-root target/release/bundle --manifest dist/release-manifest.json --checksums dist/SHA256SUMS --version "$release_version" --commit "$(git rev-parse HEAD)" --write
python3 scripts/generate_release_manifest.py --manifest dist/release-manifest.json --checksums dist/SHA256SUMS --require-platforms all --require-artifact-kinds all
```

实机 QA 和签名记录属于本地发布证据，不提交到 Git。首次使用时生成模板到被忽略的 `.release/` 目录，再复制为实际记录并填写：

```bash
python3 scripts/verify_desktop_qa.py --write-example
python3 scripts/verify_release_signing.py --write-example
cp .release/desktop-qa-record.example.json .release/desktop-qa-record.json
cp .release/release-signing-record.example.json .release/release-signing-record.json
```

QA 记录需要覆盖 `screen_recording_permission`、`ui_automation_selection` 和 `wayland_session` 等平台检查项；签名证据至少应记录 macOS `codesign`、`notarytool`、`spctl`，Windows `signtool`，以及 Linux `SHA256SUMS` 和 `AppImage` 校验结果。填写完成后运行：

```bash
python3 scripts/verify_desktop_qa.py .release/desktop-qa-record.json
python3 scripts/verify_release_signing.py .release/release-signing-record.json
python3 scripts/release_gate.py --release-commit "$(git rev-parse HEAD)"
```

`--release-commit` 必须等于当前 checkout 的 `git rev-parse HEAD`。`--allow-dirty-worktree` 只用于本地进度汇总；正式发布默认要求工作区干净。待维护者将发布改动提交并推送到 `main` 后，运行 `./release.sh vX.Y.Z` 创建并推送对应版本的 tag；GitHub Actions 会在 tag 构建时自动把版本注入 Tauri、Cargo 和 UI 的打包流程，无需额外运行版本脚本。包含新版 workflow 的 tag 若需重跑，流程会先替换旧的 SnapText 安装包资产。已经创建的旧 tag 若不包含这套修复，建议发布新的修正版 tag，避免修改不可变的历史 tag。
