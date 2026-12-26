//! 原版 `ToolsFrameRecognition`：把视频切成镜头、每镜头抽 4~12 帧交多模态识别，
//! 结果写 `<原名>_hua.json`（`[{id,sta,end,text}]`）；可勾选「同时识别背景与剧情」，
//! 额外写 `<原名>_background.json` 与 `<原名>_juqing.json`。
//!
//! 原版依据：
//!   * `XinRuiSuJianAI.Gongju/ToolsFrameRecognition.cs`
//!   * `XinRuiSuJianAI/Tools.cs`（`ParseSceneOutput` / `GetSegmentStartTime` / `ParseSrt` /
//!     `AutoAddPunctuation` / `GetVideoDuration`）
//!   * `XinRuiSuJianAI/Api.cs`（`GetPromptAsync` / `CreateTaskIdAsync` / `AnalyzeFramesAsync`）
//!
//! 提示词原文落盘 `prompts/huamian/*.txt`（服务端 `GetTipList` 逐字抓取）：
//! `FrameFenxiVideo`（`code=fenxi_video`）、`SearchBackground`、`FenxiJuqing1`、`FenxiJuqing2`。

use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::Arc;

// ──────────────────────────── 数据结构 ────────────────────────────

/// `_hua.json` 的一条画面段（原版 `SceneDataModel`）
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct HuaRow {
    pub id: i64,
    pub sta: f64,
    pub end: f64,
    pub text: String,
}

/// 字幕文件解析出的一句（原版 `Tools.SrtItem`）
#[derive(Debug, Clone, PartialEq)]
pub struct SrtLine {
    pub start: f64,
    pub end: f64,
    pub text: String,
}

/// 一个分段（原版 `SegmentData`）
#[derive(Debug, Clone)]
struct SegmentData {
    file: PathBuf,
    num: usize,
    offset: f64,
    scenes: Vec<(f64, f64)>,
}

/// 帧识别的可选项（原版 `AutoStoryCheckBox` + 模型槽位）
#[derive(Debug, Clone)]
pub struct FrameRecogOpts {
    /// 是否同时识别背景与剧情（原版「自动识别剧情」勾选）
    pub auto_story: bool,
    /// 厂商算力 Key（原版 `Config.GetKamiConfig().apikey`）
    pub api_key: String,
    /// 画面识别提示词（原版 `GetPromptAsync(macId, kami)` → `code=fenxi_video`）
    pub frame_prompt: String,
    /// 背景搜索提示词（原版 `code=SearchBackground`，含 `{0}` 占位）
    pub bg_prompt: String,
    /// 剧情切分提示词（原版 `code=FenxiJuqing1`）
    pub juqing1_prompt: String,
    /// 剧情补充提示词（原版 `code=FenxiJuqing2`）
    pub juqing2_prompt: String,
}

/// 单个视频的处理结果
#[derive(Debug, Clone, Serialize)]
pub struct FrameOutcome {
    pub file: String,
    pub hua: String,
    pub hua_json: String,
    pub background: Option<String>,
    pub background_json: Option<String>,
    pub juqing_json: Option<String>,
    pub note: String,
}

// ──────────────────────────── 纯函数（与原版逐条对应） ────────────────────────────

/// 原版 `Tools.TimeToSeconds`：`HH:MM:SS.mmm` 或 `HH:MM:SS,mmm` → 秒
pub fn time_to_seconds(s: &str) -> f64 {
    let parts: Vec<&str> = s.split([':', '.', ',']).collect();
    if parts.len() < 4 {
        return 0.0;
    }
    let h: f64 = parts[0].trim().parse().unwrap_or(0.0);
    let m: f64 = parts[1].trim().parse().unwrap_or(0.0);
    let sec: f64 = parts[2].trim().parse().unwrap_or(0.0);
    let ms: f64 = parts[3].trim().parse().unwrap_or(0.0);
    h * 3600.0 + m * 60.0 + sec + ms / 1000.0
}

/// 从一行里取 `kw` 之后的第一个时间串（`HH:MM:SS.mmm`）
fn grab_time(line: &str, kw: &str) -> Option<f64> {
    let i = line.find(kw)? + kw.len();
    let rest: Vec<char> = line[i..].chars().collect();
    let mut s = String::new();
    for c in rest {
        if c.is_ascii_digit() || c == ':' || c == '.' || c == ',' {
            s.push(c);
        } else if s.is_empty() {
            continue;
        } else {
            break;
        }
        if s.len() >= 12 {
            break;
        }
    }
    if s.len() < 8 {
        return None;
    }
    Some(time_to_seconds(&s))
}

/// 原版 `Tools.ParseSceneOutput`：从 `video_split.exe` 输出里解析镜头区间
/// 形如 `Scene 1: Start 00:00:00.000 / Frame 100, End 00:00:05.000`
pub fn parse_scene_output(text: &str) -> Vec<(f64, f64)> {
    let mut out = Vec::new();
    for line in text.lines() {
        if !line.contains("Scene") {
            continue;
        }
        let (Some(a), Some(b)) = (grab_time(line, "Start"), grab_time(line, "End")) else {
            continue;
        };
        out.push((a, b));
    }
    out
}

/// 原版：`frameCount = Math.Max(4, (int)Math.Ceiling(duration * 3.0))`，上限 12
pub fn frame_count(duration: f64) -> usize {
    let n = (duration * 3.0).ceil() as i64;
    n.max(4).min(12) as usize
}

/// 原版抽帧时间点：`time = start + f * step`，`step = duration / frameCount`，`step` 不小于 0.1
pub fn frame_times(start: f64, end: f64, frames: usize) -> Vec<f64> {
    let duration = (end - start).max(0.0);
    let n = frames.max(1) as f64;
    let mut step = duration / n;
    if step < 0.1 {
        step = 0.1;
    }
    (0..frames).map(|f| start + f as f64 * step).collect()
}

/// 原版分段规划：`<300s` 不切；否则 `segmentMinutes = floor(总分钟 / 5)`，
/// `segmentDuration = segmentMinutes * 60`，切点 `i*segmentDuration`（i=1..4）
pub fn segment_plan(duration: f64) -> (bool, f64, Vec<String>) {
    if duration < 300.0 {
        return (false, duration, Vec::new());
    }
    let total_minutes = duration / 60.0;
    let seg_minutes = (total_minutes / 5.0).floor().max(1.0);
    let seg_dur = seg_minutes * 60.0;
    let times: Vec<String> = (1..=4).map(|i| format!("{:.0}", i as f64 * seg_dur)).collect();
    (true, seg_dur, times)
}

/// 原版 `Tools.GetSegmentStartTime`：`seg_000` 起按 0 计、`seg_001` = 1×段长
pub fn seg_offset(seg_file: &Path, seg_dur: f64) -> f64 {
    let name = seg_file.file_stem().map(|x| x.to_string_lossy().to_lowercase()).unwrap_or_default();
    let digits: String = name.chars().skip_while(|c| c.is_ascii_alphabetic() || *c == '_').take_while(|c| c.is_ascii_digit()).collect();
    match digits.parse::<i64>() {
        Ok(n) => n as f64 * seg_dur,
        Err(_) => 0.0,
    }
}

/// 原版 `Tools.ParseSrt`：按空行分块，第 2 行取 `00:00:01,000 --> 00:00:02,000`，其余行拼正文
pub fn parse_srt_text(content: &str) -> Vec<SrtLine> {
    let norm = content.replace("\r\n", "\n");
    let mut out = Vec::new();
    for block in norm.split("\n\n") {
        let lines: Vec<&str> = block.lines().filter(|l| !l.trim().is_empty()).collect();
        if lines.len() < 3 {
            continue;
        }
        let tl = lines[1];
        let Some(arrow) = tl.find("-->") else { continue };
        let (left, right) = (tl[..arrow].trim(), tl[arrow + 3..].trim());
        if left.len() < 8 || right.len() < 8 {
            continue;
        }
        let text = lines[2..].join(" ").trim().to_string();
        if text.is_empty() {
            continue;
        }
        out.push(SrtLine {
            start: time_to_seconds(left),
            end: time_to_seconds(right),
            text,
        });
    }
    out
}

/// 原版 `Tools.HasChinesePunctuation`
pub fn has_chinese_punctuation(text: &str) -> bool {
    text.chars().any(|c| "，。！？；：、\"''【】《》（）…—".contains(c))
}

/// 原版 `Tools.AutoAddPunctuation`：无标点补一个 + 长句按连接词断开
pub fn auto_add_punctuation(text: &str) -> String {
    if text.is_empty() {
        return String::new();
    }
    if has_chinese_punctuation(text) {
        return text.to_string();
    }
    let mut s = text.trim().to_string();
    let tail_ok = s.ends_with('。') || s.ends_with('！') || s.ends_with('？') || s.ends_with('，') || s.ends_with('…');
    if !tail_ok {
        const ASK: [&str; 13] = ["吗", "呢", "吧", "什么", "怎么", "谁", "哪里", "为什么", "何时", "多少", "怎样", "啥", "哪"];
        const EXCL: [&str; 13] = ["啊", "呀", "哇", "太", "多么", "真棒", "真好", "太好了", "糟了", "天哪", "天啊", "救命", "完了"];
        if ASK.iter().any(|k| s.ends_with(k)) || s.ends_with('咋') {
            s.push('？');
        } else if EXCL.iter().any(|k| s.ends_with(k)) {
            s.push('！');
        } else {
            s.push('。');
        }
    }
    if s.chars().count() > 12 {
        const JOIN: [&str; 22] = [
            "但是", "然而", "所以", "因此", "不过", "而且", "虽然", "因为", "如果", "尽管", "可是", "然后",
            "接着", "另外", "此外", "总之", "于是", "结果", "其实", "当然", "突然", "忽然",
        ];
        let mut buf = String::new();
        let chars: Vec<char> = s.chars().collect();
        let mut i = 0;
        while i < chars.len() {
            let rest: String = chars[i..].iter().collect();
            let mut hit = false;
            for k in JOIN {
                if i > 0 && rest.starts_with(k) {
                    buf.push('，');
                    buf.push_str(k);
                    i += k.chars().count();
                    hit = true;
                    break;
                }
            }
            if !hit {
                buf.push(chars[i]);
                i += 1;
            }
        }
        s = buf;
        if !s.contains('，') {
            // 原版：`了(?=[^，。！？]{3,})` → `了，`
            let cs: Vec<char> = s.chars().collect();
            let mut out2 = String::new();
            for (idx, c) in cs.iter().enumerate() {
                out2.push(*c);
                if *c == '了' && idx > 0 {
                    let tail: String = cs[idx + 1..].iter().collect();
                    let stop = tail.find(['，', '。', '！', '？']).unwrap_or(tail.len());
                    if stop >= 3 {
                        out2.push('，');
                    }
                }
            }
            s = out2;
        }
    }
    s
}

/// 原版导入时构造的 `SrtJson`：`[{sta: 1 位小数, end: 1 位小数, text: 补标点}]`
pub fn srt_json(items: &[SrtLine]) -> String {
    let rows: Vec<serde_json::Value> = items
        .iter()
        .map(|i| {
            serde_json::json!({
                "sta": (i.start * 10.0).round() / 10.0,
                "end": (i.end * 10.0).round() / 10.0,
                "text": auto_add_punctuation(&i.text),
            })
        })
        .collect();
    serde_json::to_string_pretty(&rows).unwrap_or_else(|_| "[]".into())
}

/// 原版 `CleanJsonResponse`：去 ``` 围栏、截取最外层 `[ ... ]`
pub fn clean_json_array(content: &str) -> String {
    let mut t = content.trim().to_string();
    if t.starts_with("```json") {
        t = t[7..].to_string();
    }
    if t.ends_with("```") {
        t.truncate(t.len() - 3);
    }
    t = t.trim().to_string();
    if let (Some(a), Some(b)) = (t.find('['), t.rfind(']')) {
        if b > a {
            return t[a..=b].to_string();
        }
    }
    t
}

/// 原版 `SliceByTimeRange`：按 `[sta,end]` 与给定区间相交过滤，结果重新缩进序列化
pub fn slice_by_time_range(json: &str, start_sec: f64, end_sec: f64) -> Option<String> {
    if json.trim().is_empty() {
        return None;
    }
    let arr: Vec<serde_json::Value> = serde_json::from_str(json).ok()?;
    if arr.is_empty() {
        return None;
    }
    let f = |v: &serde_json::Value, k: &str| -> f64 {
        match v.get(k) {
            Some(serde_json::Value::Number(n)) => n.as_f64().unwrap_or(0.0),
            Some(serde_json::Value::String(s)) => s.parse().unwrap_or(0.0),
            _ => 0.0,
        }
    };
    let kept: Vec<serde_json::Value> = arr
        .into_iter()
        .filter(|v| {
            let sta = f(v, "sta");
            let end = if v.get("end").is_some() { f(v, "end") } else { sta };
            end >= start_sec && sta <= end_sec
        })
        .collect();
    if kept.is_empty() {
        return None;
    }
    serde_json::to_string_pretty(&kept).ok()
}

/// 原版结果收尾：按 `(sta, id)` 升序后 id 重排为 1..n
pub fn sort_renumber(rows: &mut Vec<HuaRow>) {
    rows.sort_by(|a, b| a.sta.partial_cmp(&b.sta).unwrap_or(std::cmp::Ordering::Equal).then(a.id.cmp(&b.id)));
    for (i, r) in rows.iter_mut().enumerate() {
        r.id = i as i64 + 1;
    }
}

/// 原版 `WriteHuaFile`：`<目录>/<原名>_hua.json`（UTF-8 无 BOM）
pub fn write_hua(video: &Path, json: &str) -> Result<PathBuf> {
    let dir = video.parent().unwrap_or(Path::new("."));
    let stem = video.file_stem().map(|x| x.to_string_lossy().to_string()).unwrap_or_else(|| "video".into());
    let p = dir.join(format!("{stem}_hua.json"));
    std::fs::write(&p, json).with_context(|| format!("写入 {} 失败", p.display()))?;
    Ok(p)
}

/// 原版 `WriteSideFile`：`<目录>/<原名><后缀>`
pub fn write_side(video: &Path, suffix: &str, content: &str) -> Result<PathBuf> {
    let dir = video.parent().unwrap_or(Path::new("."));
    let stem = video.file_stem().map(|x| x.to_string_lossy().to_string()).unwrap_or_else(|| "video".into());
    let p = dir.join(format!("{stem}{suffix}"));
    std::fs::write(&p, content).with_context(|| format!("写入 {} 失败", p.display()))?;
    Ok(p)
}

/// 原版 `VideoDatabase.GetFrameAnalysis/SaveFrameAnalysis` 的文件缓存：
/// `%LOCALAPPDATA%\SujianRust\frame_cache\<文件名>-<大小>-<mtime>.json`
pub fn cache_path(video: &Path) -> PathBuf {
    let meta = std::fs::metadata(video).ok();
    let size = meta.as_ref().map(|m| m.len()).unwrap_or(0);
    let mtime = meta
        .and_then(|m| m.modified().ok())
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let stem = video.file_stem().map(|x| x.to_string_lossy().to_string()).unwrap_or_else(|| "video".into());
    sj_core::data_dir()
        .join("frame_cache")
        .join(format!("{}-{size}-{mtime}.json", sj_core::safe_name(&stem)))
}

fn b64(bytes: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut s = String::with_capacity((bytes.len() + 2) / 3 * 4);
    for chunk in bytes.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = *chunk.get(1).unwrap_or(&0) as u32;
        let b2 = *chunk.get(2).unwrap_or(&0) as u32;
        let n = (b0 << 16) | (b1 << 8) | b2;
        s.push(T[(n >> 18) as usize & 63] as char);
        s.push(T[(n >> 12) as usize & 63] as char);
        s.push(if chunk.len() > 1 { T[(n >> 6) as usize & 63] as char } else { '=' });
        s.push(if chunk.len() > 2 { T[n as usize & 63] as char } else { '=' });
    }
    s
}

// ──────────────────────────── 进程调用 ────────────────────────────

async fn run_ff(ffmpeg: &Path, args: &[String]) -> Result<()> {
    let out = tokio::process::Command::new(ffmpeg)
        .args(args)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::piped())
        .output()
        .await
        .with_context(|| format!("启动 {} 失败", ffmpeg.display()))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        let tail: String = err.lines().rev().take(4).collect::<Vec<_>>().into_iter().rev().collect::<Vec<_>>().join(" | ");
        bail!("ffmpeg 退出码 {:?}：{tail}", out.status.code());
    }
    Ok(())
}

/// 原版 `Tools.RunSplitCommand`：跑 `video_split.exe`，成功时返回 stdout
async fn run_split(split_exe: &Path, seg: &Path) -> Result<String> {
    if !split_exe.is_file() {
        bail!("video_split.exe 不存在：{}", split_exe.display());
    }
    let out = tokio::process::Command::new(split_exe)
        .arg("-i")
        .arg(seg)
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .output()
        .await
        .with_context(|| format!("启动 {} 失败", split_exe.display()))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        bail!("镜头识别失败，退出码 {:?}。错误信息：{err}", out.status.code());
    }
    Ok(String::from_utf8_lossy(&out.stdout).to_string())
}

// ──────────────────────────── 主流程 ────────────────────────────

/// 原版 `ProcessVideoFramesAsync`：分段 → 镜头检测 → 抽帧 → 多模态识别 → `_hua.json` 内容
pub async fn build_hua(
    ffmpeg: &Path,
    ffprobe: &Path,
    split_exe: &Path,
    video: &Path,
    opt: &FrameRecogOpts,
    work: &Path,
    on: Option<Arc<dyn Fn(f64, String) + Send + Sync>>,
) -> Result<String> {
    if opt.api_key.trim().is_empty() {
        bail!("请先配置 AI Key。");
    }
    let info = sj_media::probe(ffprobe, video).with_context(|| "无法获取视频时长，请检查 ffprobe.exe 是否存在。")?;
    let total_duration = info.duration;
    if total_duration <= 0.0 {
        bail!("无法获取视频时长，请检查 ffprobe.exe 是否存在。");
    }
    let report = |p: f64, s: &str| {
        if let Some(f) = on.as_ref() {
            f(p, s.to_string());
        }
    };
    std::fs::create_dir_all(work)?;
    let seg_dir = work.join("segments");
    std::fs::create_dir_all(&seg_dir)?;

    // 1) 分段
    let (split, seg_dur, times) = segment_plan(total_duration);
    if !split {
        report(4.0, "视频时长不足5分钟，无需分割");
        let seg = seg_dir.join("seg_000.mp4");
        run_ff(
            ffmpeg,
            &[
                "-hide_banner".into(),
                "-loglevel".into(),
                "error".into(),
                "-y".into(),
                "-i".into(),
                video.to_string_lossy().to_string(),
                "-c".into(),
                "copy".into(),
                "-map".into(),
                "0:v".into(),
                "-an".into(),
                seg.to_string_lossy().to_string(),
            ],
        )
        .await
        .context("视频复制失败")?;
    } else {
        report(4.0, "正在切割视频...");
        let pattern = seg_dir.join("seg_%03d.mp4");
        run_ff(
            ffmpeg,
            &[
                "-hide_banner".into(),
                "-loglevel".into(),
                "error".into(),
                "-y".into(),
                "-i".into(),
                video.to_string_lossy().to_string(),
                "-c".into(),
                "copy".into(),
                "-map".into(),
                "0:v".into(),
                "-segment_times".into(),
                times.join(","),
                "-f".into(),
                "segment".into(),
                "-reset_timestamps".into(),
                "1".into(),
                "-an".into(),
                pattern.to_string_lossy().to_string(),
            ],
        )
        .await
        .context("视频切割失败")?;
        std::fs::write(seg_dir.join("segment_duration.txt"), format!("{seg_dur:.1}"))?;
    }

    let mut segs: Vec<PathBuf> = std::fs::read_dir(&seg_dir)?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| {
            p.file_name()
                .map(|n| {
                    let n = n.to_string_lossy();
                    n.starts_with("seg_") && n.ends_with(".mp4")
                })
                .unwrap_or(false)
        })
        .collect();
    segs.sort();
    if segs.is_empty() {
        bail!("视频切割失败，未生成任何片段。");
    }

    // 2) 逐段镜头检测
    let mut data: Vec<SegmentData> = Vec::new();
    for (i, seg) in segs.iter().enumerate() {
        let outs = run_split(split_exe, seg).await?;
        let scenes = parse_scene_output(&outs);
        data.push(SegmentData {
            file: seg.clone(),
            num: i + 1,
            offset: seg_offset(seg, if split { seg_dur } else { 1200.0 }),
            scenes,
        });
        report(4.0 + 4.0 * (i + 1) as f64 / segs.len() as f64, &format!("检测镜头 ({}/{})", i + 1, segs.len()));
    }
    let total_scenes: usize = data.iter().map(|d| d.scenes.len()).sum();
    if total_scenes == 0 {
        bail!("视频编码格式不兼容，无法完成画面识别，请尝试转码后重试。");
    }

    // 3) 任务号
    let task_id = sj_ai::create_task_id(&opt.api_key, total_scenes).await?;

    // 4) 抽帧 + 识别（每段并发、段内顺序）
    let frames_root = work.join("frames");
    std::fs::create_dir_all(&frames_root)?;
    let mut handles = Vec::new();
    for d in data {
        let ff = ffmpeg.to_path_buf();
        let key = opt.api_key.clone();
        let prompt = opt.frame_prompt.clone();
        let tid = task_id.clone();
        let root = frames_root.clone();
        let offset = d.offset;
        handles.push((
            offset,
            tokio::spawn(async move {
                let mut rows: Vec<HuaRow> = Vec::new();
            for (si, (start, end)) in d.scenes.iter().enumerate() {
                let dur = (end - start).max(0.0);
                let n = frame_count(dur);
                let scene_dir = root.join(format!("seg{}_scene_{:03}", d.num, si + 1));
                std::fs::create_dir_all(&scene_dir).ok();
                let mut imgs: Vec<String> = Vec::new();
                for (fi, t) in frame_times(*start, *end, n).into_iter().enumerate() {
                    let f = scene_dir.join(format!("frame_{fi:02}.jpg"));
                    let args: Vec<String> = vec![
                        "-hide_banner".into(),
                        "-loglevel".into(),
                        "error".into(),
                        "-y".into(),
                        "-ss".into(),
                        format!("{t:.3}"),
                        "-i".into(),
                        d.file.to_string_lossy().to_string(),
                        "-vf".into(),
                        "scale=480:-2".into(),
                        "-vframes".into(),
                        "1".into(),
                        "-q:v".into(),
                        "8".into(),
                        f.to_string_lossy().to_string(),
                    ];
                    run_ff(&ff, &args).await?;
                    let bytes = std::fs::read(&f)?;
                    imgs.push(b64(&bytes));
                }
                let content = match sj_ai::analyze_frames(&key, &imgs, &prompt, &tid).await {
                    Ok(c) if !c.trim().is_empty() => c,
                    Ok(_) => "未识别到内容".to_string(),
                    Err(e) => format!("识别失败: {e}"),
                };
                rows.push(HuaRow {
                    id: 0,
                    sta: ((start + d.offset) * 10.0).round() / 10.0,
                    end: ((end + d.offset) * 10.0).round() / 10.0,
                    text: content,
                });
            }
            Ok::<Vec<HuaRow>, anyhow::Error>(rows)
            })
        ));
    }
    let mut all: Vec<HuaRow> = Vec::new();
    for (off, h) in handles {
        match h.await {
            Ok(Ok(mut rows)) => all.append(&mut rows),
            Ok(Err(e)) => all.push(HuaRow {
                id: 0,
                sta: off,
                end: off + 1200.0,
                text: format!("分段处理异常: {e:#}"),
            }),
            Err(e) => all.push(HuaRow {
                id: 0,
                sta: off,
                end: off + 1200.0,
                text: format!("分段处理异常: {e}"),
            }),
        }
    }
    sort_renumber(&mut all);
    report(96.0, "写入画面数据...");
    Ok(serde_json::to_string_pretty(&all)?)
}

/// 从缓存读 `_hua.json` 内容（没有则跑一遍并落缓存）
pub async fn load_or_build(
    ffmpeg: &Path,
    ffprobe: &Path,
    split_exe: &Path,
    video: &Path,
    opt: &FrameRecogOpts,
    work: &Path,
    on: Option<Arc<dyn Fn(f64, String) + Send + Sync>>,
) -> Result<String> {
    let cp = cache_path(video);
    if let Ok(txt) = std::fs::read_to_string(&cp) {
        if serde_json::from_str::<Vec<HuaRow>>(&txt).is_ok() {
            return Ok(txt);
        }
    }
    let txt = build_hua(ffmpeg, ffprobe, split_exe, video, opt, work, on).await?;
    if let Some(dir) = cp.parent() {
        std::fs::create_dir_all(dir).ok();
    }
    let _ = std::fs::write(&cp, &txt);
    Ok(txt)
}

/// 原版 `ProcessStoryAsync`：背景 → `_background.json`；无字幕跳过剧情；否则 `_juqing.json`
pub async fn build_story(
    cfg: &sj_core::Config,
    model: &str,
    video: &Path,
    srt_json: Option<&str>,
    hua_json: &str,
    opt: &FrameRecogOpts,
) -> Result<(String, Option<String>, Option<String>)> {
    let movie = video.file_stem().map(|x| x.to_string_lossy().to_string()).unwrap_or_default();
    let bg_prompt = opt.bg_prompt.replace("{0}", &movie);
    let background = chat(cfg, model, &bg_prompt, "请输出影片背景信息。").await?;
    let bg_path = write_side(video, "_background.json", &background)?;
    let bg_path_s = bg_path.to_string_lossy().to_string();
    let Some(srt) = srt_json else {
        return Ok(("（未找到字幕，跳过剧情识别）".to_string(), Some(bg_path_s), None));
    };
    let step1 = format!("【视频背景信息】\n{background}\n\n【对话数据】\n{srt}");
    let content1 = chat(cfg, model, &opt.juqing1_prompt, &step1).await.map_err(|e| anyhow::anyhow!("场景切分失败：{e}"))?;
    let cleaned = clean_json_array(&content1);
    let scenes: Vec<serde_json::Value> =
        serde_json::from_str(&cleaned).map_err(|_| anyhow::anyhow!("场景切分结果无效，未能解析出场景列表。"))?;
    if scenes.is_empty() {
        bail!("场景切分结果无效，未能解析出场景列表。");
    }
    let num = |v: &serde_json::Value, k: &str| -> f64 {
        match v.get(k) {
            Some(serde_json::Value::Number(n)) => n.as_f64().unwrap_or(0.0),
            Some(serde_json::Value::String(s)) => s.parse().unwrap_or(0.0),
            _ => 0.0,
        }
    };
    let mut plot_start = f64::MAX;
    let mut plot_end = f64::MIN;
    for s in &scenes {
        let sta = if s.get("sta").is_some() { num(s, "sta") } else { 0.0 };
        let end = if s.get("end").is_some() { num(s, "end") } else { sta };
        plot_start = plot_start.min(sta);
        plot_end = plot_end.max(end);
    }
    let can_split = scenes.len() >= 30 && plot_start < plot_end;
    let batches = if can_split { 3 } else { 1 };
    let mut final_list: Vec<serde_json::Value> = Vec::new();
    for i in 0..batches {
        let (batch_scenes, batch_srt, batch_hua) = if !can_split {
            (scenes.clone(), srt.to_string(), hua_json.to_string())
        } else {
            let seg_start = plot_start + (plot_end - plot_start) * i as f64 / batches as f64;
            let seg_end = plot_start + (plot_end - plot_start) * (i + 1) as f64 / batches as f64;
            let last = i == batches - 1;
            let picked: Vec<serde_json::Value> = scenes
                .iter()
                .filter(|s| {
                    let sta = if s.get("sta").is_some() { num(s, "sta") } else { 0.0 };
                    sta >= seg_start && (last || sta < seg_end)
                })
                .cloned()
                .collect();
            if picked.is_empty() {
                continue;
            }
            let mut bs = f64::MAX;
            let mut be = f64::MIN;
            for s in &picked {
                let sta = if s.get("sta").is_some() { num(s, "sta") } else { 0.0 };
                let end = if s.get("end").is_some() { num(s, "end") } else { sta };
                bs = bs.min(sta);
                be = be.max(end);
            }
            (
                picked,
                slice_by_time_range(srt, bs - 5.0, be + 5.0).unwrap_or_default(),
                slice_by_time_range(hua_json, bs - 5.0, be + 5.0).unwrap_or_default(),
            )
        };
        let scene_json = serde_json::to_string_pretty(&batch_scenes)?;
        let step2 = format!(
            "【用户输入数据】\n视频背景信息：\n{background}\n\n对话字幕数据：\n{batch_srt}\n\n场景切分列表：\n{scene_json}\n\n画面描述数据：\n{batch_hua}"
        );
        let content2 = chat(cfg, model, &opt.juqing2_prompt, &step2)
            .await
            .map_err(|e| anyhow::anyhow!("剧情补充失败（第 {} 段）：{e}", i + 1))?;
        let cleaned2 = clean_json_array(&content2);
        let list: Vec<serde_json::Value> = serde_json::from_str(&cleaned2)
            .map_err(|_| anyhow::anyhow!("第 {} 段剧情补充结果无效", i + 1))?;
        if list.is_empty() {
            bail!("第 {} 段剧情补充结果无效", i + 1);
        }
        final_list.extend(list);
    }
    if final_list.is_empty() {
        bail!("剧情补充结果无效，未能解析出完整剧情列表。");
    }
    let juqing = serde_json::to_string_pretty(&final_list)?;
    let p = write_side(video, "_juqing.json", &juqing)?;
    Ok((String::new(), Some(bg_path_s), Some(p.to_string_lossy().to_string())))
}

async fn chat(cfg: &sj_core::Config, model: &str, system: &str, user: &str) -> Result<String> {
    let o = sj_ai::ChatOpts {
        base: cfg.llm_base.clone(),
        key: cfg.llm_key.clone(),
        model: if model.trim().is_empty() { cfg.llm_model.clone() } else { model.to_string() },
        system: system.to_string(),
        user: user.to_string(),
        temperature: 0.6,
    };
    sj_ai::chat(&o).await.map_err(|e| anyhow::anyhow!("{e:#}"))
}

/// 单文件全流程：缓存/识别 → 写 `_hua.json` →（可选）背景与剧情
pub async fn run_file(
    cfg: &sj_core::Config,
    model: &str,
    ffmpeg: &Path,
    ffprobe: &Path,
    split_exe: &Path,
    video: &Path,
    opt: &FrameRecogOpts,
    work: &Path,
    on: Option<Arc<dyn Fn(f64, String) + Send + Sync>>,
) -> Result<FrameOutcome> {
    let hua = load_or_build(ffmpeg, ffprobe, split_exe, video, opt, work, on).await?;
    let hua_path = write_hua(video, &hua)?;
    let srt_json = {
        let p = video.with_extension("srt");
        std::fs::read_to_string(&p).ok().map(|c| srt_json(&parse_srt_text(&c)))
    };
    let mut outcome = FrameOutcome {
        file: video.to_string_lossy().to_string(),
        hua: hua_path.to_string_lossy().to_string(),
        hua_json: hua.clone(),
        background: None,
        background_json: None,
        juqing_json: None,
        note: String::new(),
    };
    if opt.auto_story {
        let (note, bg, jq) = build_story(cfg, model, video, srt_json.as_deref(), &hua, opt).await?;
        outcome.note = note;
        outcome.background_json = bg;
        outcome.juqing_json = jq;
    }
    Ok(outcome)
}

// ──────────────────────────── 测试 ────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scene_output_and_time() {
        let out = "Scene 1: Start 00:00:00.000 / Frame 100, End 00:00:05.120\nScene 2: Start 00:00:05.120 / Frame 200, End 00:00:09.500";
        let v = parse_scene_output(out);
        assert_eq!(v.len(), 2);
        assert!((v[0].0 - 0.0).abs() < 1e-9);
        assert!((v[0].1 - 5.12).abs() < 1e-6);
        assert!((v[1].1 - 9.5).abs() < 1e-6);
        assert!((time_to_seconds("01:02:03,500") - 3723.5).abs() < 1e-6);
    }

    #[test]
    fn frame_count_and_times() {
        assert_eq!(frame_count(0.5), 4); // max(4, ceil(1.5)=2)
        assert_eq!(frame_count(2.0), 6);
        assert_eq!(frame_count(10.0), 12); // 上限 12
        let t = frame_times(10.0, 12.0, 4);
        assert_eq!(t.len(), 4);
        assert!((t[1] - 10.5).abs() < 1e-9);
        // step 下限 0.1
        let t2 = frame_times(0.0, 0.05, 4);
        assert!((t2[1] - 0.1).abs() < 1e-9);
    }

    #[test]
    fn segment_plan_and_offset() {
        let (split, dur, times) = segment_plan(120.0);
        assert!(!split);
        assert_eq!(times.len(), 0);
        assert!((dur - 120.0).abs() < 1e-9);
        let (split2, dur2, times2) = segment_plan(1860.0);
        assert!(split2);
        assert!((dur2 - 360.0).abs() < 1e-9); // floor(31/5)=6 → 6*60=360
        assert_eq!(times2.len(), 4);
        assert!((seg_offset(Path::new("seg_000.mp4"), dur2) - 0.0).abs() < 1e-9);
        assert!((seg_offset(Path::new("seg_002.mp4"), dur2) - dur2 * 2.0).abs() < 1e-9);
    }

    #[test]
    fn srt_parse_and_punctuation() {
        let srt = "1\r\n00:00:01,000 --> 00:00:02,500\r\n你好啊\r\n\r\n2\r\n00:00:03,000 --> 00:00:04,000\r\n我们走吧\r\n";
        let v = parse_srt_text(srt);
        assert_eq!(v.len(), 2);
        assert!((v[0].start - 1.0).abs() < 1e-9);
        assert_eq!(v[0].text, "你好啊");
        assert_eq!(auto_add_punctuation("你好"), "你好。");
        assert_eq!(auto_add_punctuation("你好吗"), "你好吗？");
        assert_eq!(auto_add_punctuation("天哪"), "天哪？"); // 原版先判「问句」词表（含「哪」）
        assert_eq!(auto_add_punctuation("天啊"), "天啊！");
        assert_eq!(auto_add_punctuation("已经有标点了。"), "已经有标点了。");
        let j = srt_json(&v);
        assert!(j.contains("\"sta\": 1.0"));
        assert!(j.contains("\"end\": 2.5"));
    }

    #[test]
    fn clean_and_slice() {
        let c = "```json\n[{\"sta\":1.0,\"end\":2.0,\"text\":\"a\"},{\"sta\":100,\"end\":101,\"text\":\"b\"}]\n```";
        let arr = clean_json_array(c);
        assert!(arr.starts_with('['));
        let s = slice_by_time_range(&arr, 0.0, 5.0).unwrap();
        assert!(s.contains("\"a\""));
        assert!(!s.contains("\"b\""));
        assert!(slice_by_time_range(&arr, 5000.0, 5100.0).is_none());
    }

    #[test]
    fn sort_and_renumber_rows() {
        let mut rows = vec![
            HuaRow { id: 5, sta: 20.0, end: 22.0, text: "b".into() },
            HuaRow { id: 2, sta: 10.0, end: 12.0, text: "a".into() },
        ];
        sort_renumber(&mut rows);
        assert_eq!(rows[0].id, 1);
        assert_eq!(rows[0].text, "a");
        assert_eq!(rows[1].id, 2);
    }

    #[test]
    fn base64_encode() {
        assert_eq!(b64(b"abc"), "YWJj");
        assert_eq!(b64(b"ab"), "YWI=");
        assert_eq!(b64(b"a"), "YQ==");
    }
}
