# 速剪Rust

用 Rust 重写的中文短视频批量处理工具。**无授权、无机器码绑定、无联网激活**，任何电脑解压即用。

## 现状（诚实标注）

| 模块 | 状态 |
|---|---|
| 五段流水线（探测→抽音识别→文案→配音→单趟合成→出口） | ✅ 可用 |
| 二创去重 · 直出版 | ✅ 可用 |
| 二创去重 · 剪映版（导 draft_content.json） | ✅ 可用 |
| 短剧 / 影视解说（识别 + AI 改写 + 配音） | ✅ 可用（需配置 ASR/TTS/LLM） |
| 批量（整目录进队列） | ✅ 可用 |
| 常用工具：视频信息 / 提取字幕 / 转码 / 去重出片 / 导草稿 | ✅ 可用 |
| 配音管理、AI 模型配置、字幕配置、系统设置 | ✅ 可用 |
| 无水印下载 / 去水印 / 画质修复 / 对口型 / 三联图 / 视频魔方 / 带货 14 页 / 画面匹配 6 页 | ⬜ 未实现 |

未实现的页面**不会假装存在**——界面上明确列在「规划中」。

## 快速开始

```bat
:: 1. 直接双击（自动开窗口）
sujian.exe

:: 2. 只启服务
sujian.exe serve --port 7788 --no-open

:: 3. 环境自检
sujian.exe doctor

:: 4. 命令行跑一条
sujian.exe run --in "D:\素材\1.mp4" --profile zhichu --rewrite --voiceover
```

首次运行会在 `%LOCALAPPDATA%\SujianRust\` 生成 `config.json`，直接编辑或界面里改。

## 依赖

| 组件 | 是否必需 | 说明 |
|---|---|---|
| ffmpeg / ffprobe | **必需** | 界面里指定目录，或放进程序目录/上级目录，或设 `SUJIAN_FFMPEG_DIR` |
| 字幕识别服务（默认 `127.0.0.1:6020`） | 可选 | 不可用时跳过字幕，任务照常出片 |
| 配音服务（默认 `127.0.0.1:6010`） | 可选 | 需填参考音 wav（3~10 秒人声）+ 参考音台词 |
| 文案模型（OpenAI 兼容） | 可选 | 只在「AI 改写文案」打开时使用 |

## 架构

```
apps/sj-app        入口：CLI + axum HTTP + 内嵌界面（单 exe）
crates/sj-pipeline 五段流水线、断点与计时、剪映草稿
crates/sj-media    ffprobe/ffmpeg 封装、单趟 filter_complex、ASS/SRT、进度解析
crates/sj-ai       ASR / TTS / LLM 三个客户端 + 本地分句
crates/sj-core     配置、路径探测、日志、工具函数
```

设计要点：

1. **一条 filter_complex 成片**：缩放、去重微调、烧字幕、换音轨、编码一次完成，中间文件只有 audio.wav 和 sub.ass（原版是 17 次落盘）。
2. **编码自动回退**：NVENC 失败自动重试 x264，不中断任务。
3. **无授权**：`sj-auth` 不存在，任何机器都能跑。
4. **界面用系统 WebView2**：不打包浏览器内核，单 exe 约 10 MB。

## 自检

```powershell
.\scripts\selfcheck.ps1
```

依次执行：编译 → 单元测试 → doctor → probe 真实视频 → 端到端跑一条 → 校验输出文件存在且可解码。

## 许可

MIT。ffmpeg 与模型权重遵循其各自许可。
