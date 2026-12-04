<div align="center">

# YunYun Chart Bridge

[![English](https://img.shields.io/badge/Read%20the%20docs-English-644CA1?style=for-the-badge)](README.md)

**将 osu!mania 4K 谱面转换为 YunYun 自制谱。**

![平台：Windows](https://img.shields.io/badge/%E5%B9%B3%E5%8F%B0-Windows-2864B4?style=flat-square)
![使用 Rust 构建](https://img.shields.io/badge/%E6%9E%84%E5%BB%BA%E8%AF%AD%E8%A8%80-Rust-B7410E?style=flat-square)
![输入：OSZ 和 OSU](https://img.shields.io/badge/%E8%BE%93%E5%85%A5-.osz%20%2F%20.osu-644CA1?style=flat-square)

</div>

## 功能

- 导入独立的 `.osu` 谱面，或从 `.osz` 谱包中选择多张谱面批量导出。
- 保留同时按下的音符、BPM 变化、拍号变化，以及跨越 BPM 变化的长按音符。
- 每张谱面可使用建议的难度槽位和显示星级，也可分别手动设置。正数时间偏移会让音符更晚出现。
- 将谱面、Ogg Vorbis 音频和可用的封面打包，供 YunYunLoader 加载。
- 启动时使用系统显示语言，未提供对应译文时使用英文。也可通过窗口顶部的语言菜单手动切换。

## 快速开始

1. 启动 `yunyun-chart-bridge.exe`。如果需要从仓库构建，请参阅[构建与测试](#构建与测试)。
2. 将 `.osz` 或 `.osu` 文件拖入窗口，点击「选择文件」，或按 <kbd>Ctrl</kbd> + <kbd>O</kbd>。导入独立 `.osu` 文件时，请按谱面记录的相对路径放置音频和引用的封面。
3. 勾选要导出的谱面，并按需调整导出设置。
4. 点击「导出所选谱面」，完成后可在应用中打开输出目录。

> **音频要求**
>
> Ogg Vorbis 音频会直接复制。MP3 和其他需要转码的音频需要支持 `libvorbis` 的 FFmpeg。可将 FFmpeg 加入 `PATH`，或在导出设置中选择 `ffmpeg.exe`。[下载 FFmpeg](https://ffmpeg.org/download.html)

### 转换保护与限制

- 谱包中无法读取的谱面会单独显示错误，其余有效的 4K 谱面仍可导出。压缩包结构错误或存在无法区分的重复资源路径时，会拒绝导入整个谱包。
- 多歌曲合集仍会自动使用 `Version` 作为歌曲标题；带有 `1.2x`、`1.2×`、`DT` 等明显变速标记的版本不会触发该判断。该判断是启发式的，不能保证识别所有命名习惯。
- 转码前会检查资源路径和大小。同一批导出共享音频处理结果，磁盘缓存最多保存 8 项、共 512 MiB；完成后清理。缓存和打包临时目录都位于工作区内的输出目录。
- 单次 FFmpeg 转码最多运行 10 分钟，超时会终止并回收进程。仅保留最近 64 KiB 的错误日志，失败时清理未完成的包。
- 已有歌曲包和用户目录不会被覆盖。调整设置后需要重新导出时，请选择另一个工作区内的输出目录，或自行备份并移走原歌曲包。

为避免异常谱包耗尽内存或磁盘，当前限制如下：

| 项目 | 上限 |
| --- | --- |
| 压缩包条目数 / 谱面数 | 10,000 / 1,024 |
| 压缩包声明的解压总大小 | 4 GiB |
| 单张 `.osu` / 可解析谱面累计大小 | 16 MiB / 128 MiB |
| 单个源音频或转换后的音频 / 封面 | 512 MiB / 32 MiB |

资源读取还会执行实际字节数限制，不仅检查文件或 ZIP 元数据。超大的单张谱面会被跳过；超过谱包总量限制则拒绝导入。

## 导出文件

导出内容默认保存到工作区的 `output` 目录，也可选择工作区内的其他目录。工作区通常是可执行文件所在的目录。从 `target/release` 运行构建产物时，工作区为仓库根目录。

```text
output/
└── 歌曲标题/
    ├── song.json       # YunYunLoader 清单
    ├── 歌曲标题.json   # 清单引用的谱面文件
    ├── music.ogg       # Ogg Vorbis 音频
    └── cover.jpg       # 可选封面
```

目录名会去除或替换不适合文件名的字符，发生重名时可能添加后缀。使用时请保留整个导出歌曲目录及其中的清单和资源文件。

## 构建与测试

在 Windows 上安装当前稳定版 Rust 工具链和 MSVC C++ 构建工具，然后在 PowerShell 中进入仓库根目录执行以下命令。[安装 Rust](https://rustup.rs/)

| 操作 | 命令 |
| --- | --- |
| 构建并启动图形界面 | `powershell -NoProfile -ExecutionPolicy Bypass -File .\run.ps1` |
| 构建 Release 可执行文件 | `powershell -NoProfile -ExecutionPolicy Bypass -File .\run.ps1 -BuildOnly` |
| 运行默认测试套件 | `powershell -NoProfile -ExecutionPolicy Bypass -File .\run.ps1 -Test` |

Release 可执行文件位于 `target/release/yunyun-chart-bridge.exe`。可将谱面路径作为第一个参数直接打开谱面。

```powershell
.\target\release\yunyun-chart-bridge.exe "C:\Maps\Example.osz"
```

构建时会将所有 JSON 语言文件嵌入可执行文件，EXE 可以单独运行。要新增内置语言，请在仓库的 `locales` 目录中将 `en.json` 复制为 `<语言标签>.json`，翻译各项内容，设置 `language.name`，然后重新构建。[语言文件](locales/)

也可在 EXE 同级的可选 `locales` 目录中放入 JSON 文件，重启后即可新增语言或覆盖译文。请保留 `{count}` 等占位符。缺失的译文会先使用该语言的内置文本，再回退到英文。

默认测试套件会跳过真实 MP3 转码。将支持 `libvorbis` 的 FFmpeg 加入 `PATH` 后，可以单独运行转码测试。也可以将 `YUNYUN_TEST_FFMPEG` 设为 FFmpeg 可执行文件的完整路径。

```powershell
$env:CARGO_HOME = Join-Path $PWD '.cargo-home'
$env:CARGO_TARGET_DIR = Join-Path $PWD 'target'
cargo test --locked --release converts_mp3_with_external_ffmpeg -- --ignored
```

默认测试使用仓库内合成的真实 Ogg 和 JPEG 样例，不需要 FFmpeg。专项测试还会验证 MP3 转码、共享音频复用以及导出 Ogg 的解码。[测试样例说明](tests/fixtures/README.md)

GitHub Actions 的 Windows 检查会执行格式检查、Clippy、默认测试和专项转码测试。CI 会下载固定版本的外部 FFmpeg 到工作区的 `.ci-tools`，校验 SHA-256 并确认 `libvorbis` 编码器可用，再通过 `YUNYUN_TEST_FFMPEG` 指定其完整路径，不依赖运行器预装 FFmpeg，也不会将它打包进应用。[CI 准备脚本](.github/scripts/setup-ffmpeg.ps1)

## 项目结构

| 层 | 职责 |
| --- | --- |
| View（视图） | egui 布局、对话框和用户输入。[源码](src/ui.rs) |
| ViewModel（视图模型） | 谱面选择、导出设置和后台任务状态。[源码](src/view_model.rs) |
| Model（模型） | 谱面解析、资源查找和 YunYun 打包导出。[源码](src/converter/) |

转换器中的 `audio.rs` 管理 FFmpeg 和批次音频缓存，`resource.rs` 统一资源上限，`schema.rs` 定义导出 JSON 的强类型结构。

## 许可证

YunYun Chart Bridge 采用知识共享署名-非商业性使用-相同方式共享 4.0 国际许可协议（CC BY-NC-SA 4.0）。[许可全文](LICENSE)

## 致谢

感谢 EBro912 制作自制谱模组，让玩家能在 YunYun 中游玩自制谱。[YunYunLoader](https://github.com/EBro912/YunYunLoader)
