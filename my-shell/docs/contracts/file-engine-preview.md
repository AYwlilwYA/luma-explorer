# 空格预览 · 文件底座 v0.5.0

产品宿主将 `LocationRef` 和目录条目生成 `Target` 后，调用 `Browser::preview(target, PreviewOptions)`。调用方保留 `Request`，切换选中项时取消旧请求。底座用专用有界队列生成数据，源文件路径及内容不进入诊断日志。宿主负责空格、弹层、翻页、播放和动效。正式入口不调用 Windows `IPreviewHandler`，也无需系统注册预览插件。

## 调度与数据契约

| 扩展名 | 返回形态 | 接入方式 |
|---|---|---|
| `pdf` | 单页 PNG、总页数 | PDFium，无 V8 和 XFA。`pdf_page` 从 0 开始。 |
| `svg` | 静态 PNG | resvg。外部图片地址禁用。 |
| `png jpg jpeg jpe webp gif ico bmp tif tiff` | 静态 PNG | image-rs。动画只显示静态图。 |
| `docx docm pptx pptm odt odp ods` | 文本摘要 | quick-xml 读取文档内 XML，最多 16 个部分。宿主按纯文本渲染。 |
| `xlsx xlsm xlsb` | 第一张工作表的预览表格 | Calamine 流式读取单元格，最多 100 行、40 列。 |
| `txt log md csv tsv json xml html htm css rs toml yaml yml ini js ts py ps1` | 文本 | UTF-8 或带 BOM 的 UTF-16，最多 256 KiB 输入。HTML 返回源码文本。 |
| `zip cbz jar` | 归档条目及总数 | ZIP 目录，最多返回 256 个条目，无需解压到磁盘。 |
| `mp4 m4v webm ogv mov mkv avi mp3 m4a aac wav flac ogg oga opus` | 媒体 MIME、大小、受控区间读取 | `preview_media_range` 每次最多 4 MiB。宿主按当前选中条目建立私有媒体源，播放取决于目标解码器。 |

`max_edge` 支持 1～2048。PDF、图片和容器预览默认限制输入 32 MiB，SVG 限制 2 MiB。打开时复核条目身份，跳过重解析点和离线占位文件。取消在任务前后生效，已经进入第三方渲染调用的任务仍可能运行至返回。预览线程与目录浏览分离，解析器当前仍运行在宿主进程内。Office 摘要不保留排版、样式、图表和幻灯片画面。旧式 `doc xls ppt`、HEIC、相机 RAW、7z、RAR、影音统一转码及动画播放均未覆盖。

## 部署

源码位于 `my-shell/crates/file-engine`。Windows x64 产品打包时，将 `my-shell/runtime/preview/win-x64/` 中的 `pdfium.dll` 及其许可文件部署到宿主 exe 同级的 `preview-runtime/`。由进程绝对路径加载，并与产品程序集一起放在受保护的安装目录。缺少 DLL 时 PDF 预览返回 `PreviewUnavailable`。x86 和 ARM64 需换用相同版本、同架构的上游运行库。

PDFium 上游版本为 `158.0.8125.0`，原始 GitHub 发行包 SHA-256 为 `9a964261760cff52570aabf038ab346d3a5034dd8b30d0d5fe8861235d356b8b`。x64 DLL SHA-256 为 `4b0dec92555d69437bef0df37be630181ab3e83a6823ca264ede355a4f2ef994`。v0.4.0 的源码 ZIP 可回退，v1.0.0 契约按原字节随新包发布。

参考项目：[PDFium 发行包](https://github.com/bblanchon/pdfium-binaries/releases/tag/chromium%2F8125) · [pdfium-render](https://github.com/ajrcarey/pdfium-render) · [resvg](https://github.com/linebender/resvg) · [image-rs](https://github.com/image-rs/image) · [Calamine](https://github.com/tafia/calamine) · [quick-xml](https://github.com/tafia/quick-xml)。

## Windows 验证

```powershell
cargo test --offline --release --locked --manifest-path file-engine/Cargo.toml --all-targets
cargo clippy --offline --locked --manifest-path file-engine/Cargo.toml --all-targets -- -D warnings
cargo run --offline --release --locked --manifest-path file-engine/Cargo.toml --example preview_probe -- F:/path/to/preview-fixtures
```

验收探针在示例 exe 同级的 `preview-runtime/` 加载 PDFium。夹具包含 `sample.png`、`sample.svg`、`sample.pdf`、`sample.txt`、`sample.docx`、`sample.pptx`、`sample.xlsx`、`sample.zip` 和 `sample.wav`。图片与 PDF 首页包含红色像素，PDF 有两页。文本与文档含 `key-shell & preview`。工作表首行是 `key-shell` 和 `42`。ZIP 含单个 `hello.txt`。WAV 使用 RIFF/WAVE 容器。

Windows x64 探针通过上述九种格式，核对了 PNG 像素及尺寸、PDF 页数及无效页拒绝、文本实体、表格单元格、ZIP 条目和 WAV 字节区间。Release 回归 11 项通过。网页弹层、影音解码及表中其余扩展名尚未逐一实测。
