# 速剪Rust

原版「速剪AI」（C#/WPF，81 个页面）的 **Rust 完全重写**：无授权校验、无机器码绑定、无联网激活，界面 1:1，单 exe 分发。

---

## 一、跑起来（30 秒）

```bat
:: 双击 sujian.exe  →  浏览器窗口自动打开 http://127.0.0.1:7788/
sujian.exe

:: 只起服务，不开窗口
sujian.exe serve --port 7788 --no-open

:: 环境自检（ffmpeg / 编码器 / 本机服务 / 文案模型 / 基础数据目录）
sujian.exe doctor

:: 命令行直接出片
sujian.exe task --in "D:\素材\1.mp4" --profile quchong_zhichu --jianying
```

首次运行会在 `%LOCALAPPDATA%\SujianRust\` 生成 `config.json`、`settings.json`、`logs\`、`work\`。

## 二、换到别的电脑怎么用

**结论：能直接用，但要把「基础数据」一起带走，不是只拷一个 exe 就行。**

程序本体（`sujian.exe`，约 4 MB）自带全部代码与界面，不含模型。它依赖三样外部东西：

| 依赖 | 是否必需 | 换电脑怎么办 |
|---|---|---|
| `ffmpeg.exe` / `ffprobe.exe` | **必需** | 放到 exe 同级、上级，或界面里指定目录，或设 `SUJIAN_FFMPEG_DIR` |
| `BaseData`（Whisper 识别 + CosyVoice 配音 + 模型权重） | 要本地识别/配音就必需 | 整体拷贝（几十 GB 级，按实际模型大小），然后在「系统设置 → 字幕提取配置 → 基础数据目录」指过去 |
| 文案模型（OpenAI 兼容 API） | 要 AI 改写/标题就必需 | 首页「算力AIKey」填 base + key，自建 vLLM/Ollama 也行 |

最省事的做法：**把 `sujian.exe` 直接放进原版 `运行版\` 目录**（`ffmpeg.exe`、`BaseData\` 都在那儿），双击即可，程序会自动探测同级 `BaseData`，并像原版一样在启动时把 Whisper / CosyVoice 服务拉起来。

因为没有任何机器码/授权校验，**换机器不需要重新激活，也不存在换机失效**；自定义参数在 `%LOCALAPPDATA%\SujianRust\settings.json`，可以整个拷走复用。

## 三、界面（与原版 1:1）

左侧栏 14 个入口 + 4 个配置页，布局/配色/文案对齐原版截图：

- 首页：公告条、新手教程横幅、电脑编号 / 算力AIKey、常用功能五张卡（短剧解说、二创去重剪映版/直出版、影视解说、小工具中心）、任务队列
- **任务队列（新增独立页）**：每条任务一张卡，同时给出**原视频**、**生成视频**、**横版 16:9 封面**、**竖版 9:16 封面**，外加状态徽标、进度条、耗时、阶段日志、播放成片 / 打开目录 / 打开剪映草稿 / 取消
- 内容创作：短剧解说 / 影视解说 / 二创去重·剪映版 / 二创去重·直出版
- 永久会员专区：批量二创去重[剪映版] / [直出版] / 批量生成短剧解说
- 工具：常用工具（自媒体 6 + 短剧 3 + AI 3）
- 系统设置：AI模型配置（9 个模块槽位）/ 配音管理（三栏）/ 导出剪映配置 / 字幕提取配置

### 字体：全部等宽

| 用途 | 字体 | 来源 / 存放 |
|---|---|---|
| 英数 | JetBrains Mono 400/500/700 | Google Fonts，已下载到 `apps/sj-app/ui/fonts/JetBrainsMono-*.woff2` |
| 中文 | 等距更纱黑体 SC（Sarasa Mono SC） | 97 个 unicode-range 切片，`ui/fonts/SarasaMonoCL-Regular.*.woff2` + `sarasa-mono-sc.css` |

两者都随程序内置（约 2.4 MB），**断网也能正常显示**，不依赖用户机器装字体。服务端多一个 `/fonts/:name` 静态路由（只放行 `.woff2` / `.css`，禁止子路径）。

与原版的两处**故意差异**：
1. 首页「激活卡密 / 激活 / 解绑」保留位置但置灰不可用——授权逻辑整体删除，不做假激活。
2. 原版的「演示功能」页（破解者注入的演示页）未复刻。

## 四、批量与并发（本轮新增/修正）

- **批量导入文件夹**：批量页多了「导入文件夹」，递归扫描子目录（最多 6 层、单次上限 2000 个），一次加入列表；后端 `POST /api/scan {path, recursive}`。
- **批量处理文件名真正生效**：列表里改的名字会作为成片名与剪映草稿名（`/api/task` 新增 `names[]`，与 `inputs[]` 一一对应），不再只是"看着改了"。
- **并发闸门**：本机 Whisper / CosyVoice 各只有一个实例，多视频同时跑会互相抢 CPU（实测 2 个 5s 视频并发 276s / 184s，串行各 33s）。现在默认同一时刻只跑 1 个，其余显示"排队中"，可用环境变量 `SUJIAN_MAX_CONCURRENT` 调整。
- **目录/文件名不再撞车**：工作目录、成片名、剪映草稿目录都带任务短标记（`_0` `_1` …），同一秒启动的批量任务不会覆盖彼此。
- **任务历史持久化**：启动时从 `jobs.json` 恢复历史任务（`running/queued` 会被标成"中断"），刷新/重启不会把上一个任务的记录冲掉。
- **视频可拖动进度**：`/api/file` 支持 HTTP Range（206 + `Content-Range`），队列页的 `<video>` 能正常 seek，不再整片读进内存。
- **封面固定横竖两张**：`是否生成封面` 打开时，16:9 与 9:16 一定各出一张（其余 1:1 / 4:3 / 3:4 按设置），标题过长自动缩字号，不再左右被裁。

## 五、功能实现状态（诚实标注）

### 已实现并实测跑通

| 能力 | 实测证据 |
|---|---|
| 视频探测（编码/分辨率/帧率/时长/音轨） | `test1.mp4 → 1080x1920 · 19.2s · 30fps · h264 · aac` |
| 抽音 + 本机字幕识别（faster-whisper large-v3，GPU 自动回退 CPU） | 19s 素材识别出 4 段 / 72 字，落 SRT + TXT |
| 文案改写（简单/深度/不改写，OpenAI 兼容；未配置时保留原文并 WARN） | 未配模型时 `WARN 沿用原文本`，不中断 |
| 逐句配音（火山 TTS / 本机 CosyVoice 克隆）+ 按真实句长重建时间轴 | **2026-12-21 18:03 全链路带配音跑通**：6 句逐句合成 440s，成片音轨与原声 MD5 不同（配音已替换原音） |
| ASS 字幕烧制（默认 / 关键词高亮 / 花字三样式） | 成片 `test1_20261221-180310.mp4` 抽帧肉眼确认中文字幕「当成小偷抓了起来。」正常带描边 |
| 单趟 filter_complex 合成（缩放/去重/旋转/翻转/亮度/对比度/锐化/扫光/画中画蒙版/BGM 混音） | 一次编码出片，硬件编码失败自动回退 x264 |
| 封面生成（16:9 / 9:16 / 1:1 / 4:3 / 3:4，多行标题、字体颜色描边、中文标题） | 已生成 `封面_16x9.jpg`，中文正常渲染 |
| 剪映草稿（draft_content.json / draft_meta_info.json / sujian_materials.json） | 3 轨（视频 1 / 音频 / 文字 4），时长 19.2s |
| 批量队列 + 并发 + 取消 + 分阶段耗时统计 | `/api/task` 多入参排队 |
| 本机服务自启动（Whisper :6020 / CosyVoice :6010，状态可查、可一键启动） | 启动日志 `已拉起 whisper pid=…`，端口就绪 |
| 常用工具：提取文案/字幕、三联图、画质增强、去水印、合并短剧、标题、文案改写、字幕分行 | 各接口实测 200 + 产出文件 |

### 端到端实测（19.2s / 1080x1920 素材，本机 GTX 1050 Ti，配音走本机 CosyVoice 克隆）

| 阶段 | 耗时 | 说明 |
|---|---|---|
| P0 探测 | 1.0s | 1080x1920 · 19.2s · 30fps · h264 · aac |
| P1 抽音 | 0.5s | 16k 单声道 |
| P2 字幕识别 | 64.1s | faster-whisper large-v3，CPU int8（1050Ti 无 Tensor Core，走 CPU 更快更稳） |
| P3 文案改写 | ~0s | 未配文案模型 → 沿用原文本并 WARN |
| P4 逐句配音 | 439.9s | CosyVoice2-0.5B fp16 CUDA，6 句，单句 62~91s |
| P6 合成 | 45.2s | 单趟 filter_complex + x264 CPU 编码 + 字幕烧制 |
| P7 标题封面 | 0.7s | 生成 16:9 封面 1 张 |
| P8 剪映草稿 | 0.003s | 3 轨草稿落盘 |
| **合计** | **551.5s** | 19.2s 素材 → 19.2s 成片（15.9 MB） |

结论：**瓶颈全在模型推理（配音 80%、识别 12%），Rust 侧调度/合成只占 8%**。要提速换 GPU 或换更小模型，不是换语言。

### 已实现、但依赖你的外部环境才能验证

- 火山 ASR / 火山 TTS：代码按官方协议实现（Bearer;appid/token，code==3000 校验），需要你的 AppID/Token 才能跑通真实请求。
- AI 生成封面 / 画面分析 / 匹配画面：接口与调用链在，需要文案模型（多模态）才能出结果。

### 未实现（不伪装）

| 功能 | 现状 |
|---|---|
| 批量提取无水印视频（分享链接解析） | 未实现——依赖第三方解析服务 |
| 短剧生成开头 / 短剧 AI 对话 | 未实现——需要多轮对话 + 分镜规划 |
| 对口型 / 文件魔方 | 未实现 |

## 六、架构

```
apps/sj-app        CLI + axum 本地服务 + 内嵌界面（单 exe，4 MB）
crates/sj-pipeline 流水线 P0~P8、断点、计时、剪映草稿
crates/sj-media    ffprobe/ffmpeg 封装、单趟 filter_complex、ASS/SRT、封面
crates/sj-ai       ASR / TTS（火山+本机）/ LLM 客户端、分句
crates/sj-core     配置、路径探测、日志、本机服务管理、参数模型（60+ 项，键名与原版一致）
```

设计要点：

1. **一条 filter_complex 出片**：缩放、去重、字幕、换音轨、编码一次完成，中间文件只有 `audio.wav` 和 `sub.ass`。
2. **参数模型与原版逐键对齐**：`zc_settings.txt` / `jianying_export_config.json` 可直接导入（`/api/settings/import`）。
3. **接口层键名桥**：设置文件用 PascalCase（与原版一致），界面用 snake_case，双向转换有单测保证可逆。
4. **失败要看得见**：前端全局 error / unhandledrejection 都会弹提示；后端每条失败都带「下一步怎么办」。

### 改界面不用重新编译（热加载）

```powershell
$env:SUJIAN_UI_DIR='E:\BaiduNetdiskDownload\速剪AI\速剪Rust\apps\sj-app\ui'
.\sujian.exe serve --port 7788 --no-open
```

设了 `SUJIAN_UI_DIR`（或把 `ui\` 目录放到 exe 同级），界面文件就从磁盘实时读，改完刷新浏览器即可；
没设就退回内嵌版本，单 exe 分发行为不变。跑 Rust 逻辑改动时先 `cargo check`，只改界面就别编译。

## 七、CR 记录（2026-12-21 第二/三轮，逐条可验证）

| 问题 | 影响 | 修法 | 验证 |
|---|---|---|---|
| `use_dedup` 总开关没被读 | 关掉“是否去重”仍会缩放/旋转/翻转 | 改用 `task.dedup_visual()` 与各子开关取与 | 单测 34 全绿 |
| `kw_font_name` / `kw_font_size` 没接线 | 关键词字幕字体字号调了没反应 | `SubStyle` 增加 `kw_font`/`kw_size`，写进 ASS 的 `Kw` 样式 | ASS 三样式单测 |
| 生成标题失败静默兜底 | 用户不知道标题是“前 20 字”凑的 | 失败/空结果都打 WARN 说明原因 | 日志可查 |
| `cover_ai` / `cover_title_only_ai` 静默忽略 | 勾了 AI 封面，实际没生效也不吭声 | 明确 WARN：未接入，本轮用抽帧+规则标题 | 任务日志 |
| `/api/file` 可读任意文件 | 任意网页的 `<img>` 就能读你整台机器的文件 | 扩展名白名单 + `nosniff` | `.wav` 200 / `settings.json` 403 |
| `/api/*` 无同源限制 | 恶意网页可跨站调用本地接口 | `Sec-Fetch-Site: cross-site/same-site` → 403 | 带该头请求返回 403 |
| 任务表与 cancel 表只增不减 | 长时间跑内存/`jobs.json` 无限涨 | 结束后移除 cancel 位，任务保留最近 200 条（在跑的不删） | 代码路径 |
| 点“启动配音/启动字幕识别”卡 90 秒 | 界面像死了 | 后端拉起即返回，端口就绪交给后台线程 + 前端轮询 | 接口 203ms 返回，前端 toast 自动变“已就绪” |
| 字幕分行弹窗给了“改写强度” | 字段驴唇不对马嘴，改不了每行字数 | 改成「每行字数」数字框并真正传给 `max_chars` | 实测 5 行输出 |
| 批量无并发上限 | 2 个视频同时打 Whisper/CosyVoice，越批越慢（276s vs 串行 33s） | `Semaphore` 闸门，默认同时 1 个，其余“排队中” | 批量 2 文件均产出，进度可见 |
| 批量目录/成片/草稿名只到秒 | 同秒启动的两个任务会覆盖同一工作目录与剪映草稿 | 加任务短标记 `_0`/`_1` 与自定义成片名 | 单任务成片 `…_0.mp4`，草稿名带后缀 |
| `job.profile` 从未被使用 | 短剧/影视/批量三个方案行为完全一样 | `TaskJob::style()` 把方案映射成解说风格注入文案提示词，并写进任务日志 | 单测 `profile_drives_style` |
| 批量“处理文件名”只改显示 | 改完名字，成片还是磁盘文件名 | `/api/task` 收 `names[]`，成片与草稿都用它 | 成片名 `队列验证二_第一集_….mp4` |
| 重启后任务历史全丢 | `jobs.json` 只写不读，重启即被新任务冲掉 | 启动加载历史，`running/queued` 标“中断” | 重启后 2 条历史仍在 |
| 封面标题多行重复 + 竖版被裁 | 同一句标题画三遍；1080 宽放不下长标题 | 只出一行；字号按字数自适应缩放 | 9x16 封面 15 字完整显示 |
| 任务队列无图可看 | 只能看日志，看不到成品 | 新增队列页：原视频/成片/横竖封面四宫格 + Range 播放 | 截图逐项核对 |

## 八、自检

```powershell
.\scripts\selfcheck.ps1                      # 编译 → 单测 → doctor → probe → 端到端
pwsh -File .\tools\api-selftest.ps1          # 逐个打前端用到的每个 /api 路由
pwsh -File .\tools\api-selftest.ps1 -Video <视频> -WithAsr -WithTts   # 连重接口一起测
```

`api-selftest.ps1` 会逐条打印 PASS/FAIL 与耗时，失败原样抛错误信息，退出码＝失败条数。

当前实测：**12/12 接口 PASS**（首页/样式/脚本/state/doctor/service/config/settings/browse/tool/open/probe）。

当前单测：sj-core 10、sj-media 8、sj-ai 4、sj-pipeline 7、sj-app 5，共 **34 个，全绿**。

## 九、许可

MIT。ffmpeg、faster-whisper、CosyVoice2 及其权重遵循各自许可。
