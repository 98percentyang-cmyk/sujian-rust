//! 工具页剩余能力（对齐原版 `XinRuiSuJianAI.Gongju`）：
//! - `ToolsVideoInfo`：已识别缓存随视频一起提取（视频本体 + _srt/_hua/_juqing）
//! - `ToolsFileRename`：按「去话题串/去空格/只留汉字字母数字-_」规则批量重命名，可选 AI 改标题
//! - `ToolsVideoCompress`：480p 压缩（硬编优先，失败回退 libx264）
//! - `ToolsTranscode`：H.264 转码（硬编优先，音频直接 copy）
//! - `ToolsVideoMergeBatch`：按文件夹批量合并，每个文件夹一部剧，文件按「第N集」排序

use anyhow::{bail, Context, Result};
use sj_media::Encoder;
use std::collections::HashSet;
use std::path::{Path, PathBuf};

// ---------------------------------------------------------------- 命名规则

/// 原版 `ComputeNewName`：文件名（不含扩展名）去 `#话题`、去空白、只留汉字/字母/数字/`-`/`_`
pub fn compute_new_name(file_name: &str) -> String {
    let p = Path::new(file_name);
    let stem = p.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    let ext = p.extension().map(|s| format!(".{}", s.to_string_lossy())).unwrap_or_default();
    let cleaned = clean_stem(&stem);
    let out = if cleaned.trim().is_empty() { stem } else { cleaned };
    format!("{out}{ext}")
}

fn clean_stem(stem: &str) -> String {
    // 1) 去掉 #话题串（原版正则 `#[^\s#]*`）
    let mut no_topic = String::with_capacity(stem.len());
    let mut skipping = false;
    for c in stem.chars() {
        if c == '#' {
            skipping = true;
            continue;
        }
        if skipping {
            if c.is_whitespace() {
                skipping = false;
            } else {
                continue;
            }
        }
        no_topic.push(c);
    }
    // 2) 去空白（含全角空格）；3) 只留汉字、字母数字、-、_
    no_topic
        .chars()
        .filter(|c| !c.is_whitespace() && *c != '\u{3000}')
        .filter(|c| is_cjk(*c) || c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .collect()
}

fn is_cjk(c: char) -> bool {
    matches!(c, '\u{4e00}'..='\u{9fa5}')
}

/// 原版 `SanitizeTitle`：保留汉字、字母数字与中英文标点
pub fn sanitize_title(title: &str) -> String {
    title
        .chars()
        .filter(|c| {
            is_cjk(*c)
                || c.is_ascii_alphanumeric()
                || matches!(c, '，' | '。' | '！' | '？' | ',' | '.' | '!' | '?')
        })
        .collect()
}

/// 原版 `GetUniqueTargetPath`：目标已存在或本批次已占用时追加 `_1`、`_2`…
pub fn unique_target(dir: &Path, name: &str, occupied: &HashSet<String>) -> PathBuf {
    let p = Path::new(name);
    let stem = p.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    let ext = p.extension().map(|s| format!(".{}", s.to_string_lossy())).unwrap_or_default();
    let mut cand = dir.join(name);
    let mut n = 1;
    while cand.exists() || occupied.contains(&cand.to_string_lossy().to_lowercase()) {
        cand = dir.join(format!("{stem}_{n}{ext}"));
        n += 1;
    }
    cand
}

// ---------------------------------------------------------------- 集数排序

/// 原版 `GetEpisodeSortKey`：优先「第X集/话/回」（支持中文数字），其次开头数字，再次任意数字
pub fn episode_sort_key(file_name: &str) -> u64 {
    let stem = Path::new(file_name)
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_default();
    if let Some(n) = find_episode_number(&stem) {
        if n > 0 {
            return n;
        }
    }
    let chars: Vec<char> = stem.chars().collect();
    // ^(\d+)
    let lead: String = chars.iter().take_while(|c| c.is_ascii_digit()).collect();
    if let Ok(n) = lead.parse::<u64>() {
        if n > 0 {
            return n;
        }
    }
    // 首个连续数字
    let mut run = String::new();
    for c in &chars {
        if c.is_ascii_digit() {
            run.push(*c);
        } else if !run.is_empty() {
            break;
        }
    }
    if let Ok(n) = run.parse::<u64>() {
        if n > 0 {
            return n;
        }
    }
    u64::MAX
}

/// 找「第 1 集 / 第十二话 / 第三回」中的数字
fn find_episode_number(stem: &str) -> Option<u64> {
    let chars: Vec<char> = stem.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '第' {
            let mut j = i + 1;
            let mut digits = String::new();
            while j < chars.len() && (chars[j].is_whitespace() || is_cn_num(chars[j])) {
                if !chars[j].is_whitespace() {
                    digits.push(chars[j]);
                }
                j += 1;
            }
            if !digits.is_empty()
                && j < chars.len()
                && matches!(chars[j], '集' | '话' | '回')
            {
                if let Some(n) = parse_cn_number(&digits) {
                    return Some(n);
                }
            }
            i = j.max(i + 1);
        } else {
            i += 1;
        }
    }
    None
}

fn is_cn_num(c: char) -> bool {
    matches!(
        c,
        '零' | '〇' | '一' | '二' | '两' | '三' | '四' | '五' | '六' | '七' | '八' | '九' | '十' | '百' | '千' | '万'
    ) || c.is_ascii_digit()
}

fn cn_digit(c: char) -> Option<u64> {
    Some(match c {
        '零' | '〇' => 0,
        '一' => 1,
        '二' | '两' => 2,
        '三' => 3,
        '四' => 4,
        '五' => 5,
        '六' => 6,
        '七' => 7,
        '八' => 8,
        '九' => 9,
        _ => return None,
    })
}

/// 中文数字 → 数值（原版 `ParseNumber` 的算法：累加 + 单位乘法）
pub fn parse_cn_number(s: &str) -> Option<u64> {
    if let Ok(n) = s.parse::<u64>() {
        return Some(n);
    }
    let mut total: u64 = 0;
    let mut cur: u64 = 0;
    for c in s.chars() {
        if let Some(d) = cn_digit(c) {
            cur = d;
            continue;
        }
        let unit = match c {
            '十' => 10u64,
            '百' => 100,
            '千' => 1000,
            '万' => 10_000,
            _ => continue,
        };
        if cur == 0 {
            cur = 1;
        }
        total += cur * unit;
        cur = 0;
    }
    total += cur;
    if total > 0 {
        Some(total)
    } else {
        None
    }
}

const VIDEO_EXTS: [&str; 9] = ["mp4", "mkv", "avi", "mov", "flv", "wmv", "ts", "m4v", "webm"];

/// 原版 `GetVideoFiles`：按扩展名收集 + 集数排序
pub fn video_files_sorted(dir: &Path) -> Vec<PathBuf> {
    let mut list: Vec<PathBuf> = Vec::new();
    if let Ok(rd) = std::fs::read_dir(dir) {
        for e in rd.flatten() {
            let p = e.path();
            if !p.is_file() {
                continue;
            }
            let ext = p
                .extension()
                .map(|x| x.to_string_lossy().to_lowercase())
                .unwrap_or_default();
            if VIDEO_EXTS.contains(&ext.as_str()) {
                list.push(p);
            }
        }
    }
    list.sort_by(|a, b| {
        let an = a.file_name().map(|x| x.to_string_lossy().to_string()).unwrap_or_default();
        let bn = b.file_name().map(|x| x.to_string_lossy().to_string()).unwrap_or_default();
        episode_sort_key(&an)
            .cmp(&episode_sort_key(&bn))
            .then_with(|| an.to_lowercase().cmp(&bn.to_lowercase()))
    });
    list
}

// ---------------------------------------------------------------- 压缩 / 转码

/// 原版 `Tools.DetectHardwareAccel` 的候选编码参数：硬编优先，最后兜底 libx264
fn compress_candidates(enc: Encoder) -> Vec<(String, Vec<String>)> {
    let mut v: Vec<(String, Vec<String>)> = Vec::new();
    match enc {
        Encoder::Nvenc => v.push((
            "NVENC 显卡编码".into(),
            vec![
                "-c:v".into(), "h264_nvenc".into(),
                "-preset".into(), "p4".into(),
                "-rc".into(), "vbr".into(),
                "-cq".into(), "30".into(),
            ],
        )),
        Encoder::Qsv => v.push((
            "QSV 核显编码".into(),
            vec![
                "-c:v".into(), "h264_qsv".into(),
                "-preset".into(), "veryfast".into(),
                "-global_quality".into(), "30".into(),
            ],
        )),
        _ => {}
    }
    v.push((
        "CPU软编码".into(),
        vec![
            "-c:v".into(), "libx264".into(),
            "-preset".into(), "veryfast".into(),
            "-crf".into(), "30".into(),
        ],
    ));
    v
}

/// 压缩：短边压到 480，AAC 96k，`-vsync cfr` + faststart（原版参数原样）
/// 返回实际使用的编码方案名
pub async fn compress(
    ffmpeg: &Path,
    input: &Path,
    out: &Path,
    duration: f64,
    enc: Encoder,
) -> Result<String> {
    let mut last: Option<anyhow::Error> = None;
    for (label, codec) in compress_candidates(enc) {
        if out.exists() {
            let _ = std::fs::remove_file(out);
        }
        let mut args: Vec<String> = vec!["-y".into(), "-i".into(), input.to_string_lossy().to_string()];
        args.extend(codec);
        args.extend([
            // 原版写的是 `-vsync cfr`，ffmpeg 8 已移除该选项，等价改为 -fps_mode cfr
            "-fps_mode".into(),
            "cfr".into(),
            "-vf".into(),
            "scale='if(gt(iw,ih),-2,480)':'if(gt(iw,ih),480,-2)'".into(),
            "-c:a".into(),
            "aac".into(),
            "-b:a".into(),
            "96k".into(),
            "-af".into(),
            "aresample=async=1".into(),
            "-movflags".into(),
            "+faststart".into(),
            out.to_string_lossy().to_string(),
        ]);
        match sj_media::run_ffmpeg(ffmpeg, &args, duration, |_| {}).await {
            Ok(()) if out.exists() => return Ok(label),
            Ok(()) => last = Some(anyhow::anyhow!("未生成输出文件")),
            Err(e) => last = Some(e),
        }
    }
    Err(match last {
        Some(e) => anyhow::anyhow!("压缩视频失败（已尝试硬件与软件编码）：{e:#}"),
        None => anyhow::anyhow!("压缩视频失败：没有可用的编码方案"),
    })
}

/// 转码：H.264（硬编优先，CPU 为 libx264 crf23 medium），音频 copy；返回编码方案名
pub async fn transcode(
    ffmpeg: &Path,
    input: &Path,
    out: &Path,
    duration: f64,
    enc: Encoder,
) -> Result<String> {
    let (label, codec): (&str, Vec<&str>) = match enc {
        Encoder::Nvenc => ("NVENC 显卡编码", vec!["-c:v", "h264_nvenc", "-preset", "p1"]),
        Encoder::Qsv => ("QSV 核显编码", vec!["-c:v", "h264_qsv"]),
        _ => ("CPU软编码", vec!["-c:v", "libx264", "-preset", "medium", "-crf", "23"]),
    };
    let mut args: Vec<String> = vec![
        "-y".into(),
        "-i".into(),
        input.to_string_lossy().to_string(),
    ];
    args.extend(codec.iter().map(|s| s.to_string()));
    args.extend([
        "-c:a".into(),
        "copy".into(),
        out.to_string_lossy().to_string(),
    ]);
    sj_media::run_ffmpeg(ffmpeg, &args, duration, |_| {}).await?;
    if !out.exists() {
        bail!("未生成输出文件");
    }
    Ok(label.to_string())
}

/// 原版 `ToolsVideoMergeBatch` 的 concat：`-c copy -bsf:a aac_adtstoasc -movflags +faststart`。
/// 返回 (成功输出, 失败列表)
pub async fn merge_batch(
    ffmpeg: &Path,
    dirs: &[PathBuf],
    out_dir: &Path,
    work: &Path,
) -> Result<(Vec<PathBuf>, Vec<(String, String)>)> {
    std::fs::create_dir_all(out_dir).ok();
    std::fs::create_dir_all(work).ok();
    let mut done = Vec::new();
    let mut failed: Vec<(String, String)> = Vec::new();
    for (idx, dir) in dirs.iter().enumerate() {
        let files = video_files_sorted(dir);
        let folder_name = dir
            .file_name()
            .map(|x| x.to_string_lossy().to_string())
            .unwrap_or_else(|| format!("合并{}", idx + 1));
        if files.is_empty() {
            failed.push((folder_name, "文件夹里没有可合并的视频".into()));
            continue;
        }
        if files.len() == 1 {
            failed.push((folder_name, "只有 1 个视频，无需合并".into()));
            continue;
        }
        let list_file = work.join(format!("merge_{idx}.txt"));
        // concat 列表必须用 `file 'C:/...'`：不能带 filter_path 的 `\:` 转义，
        // 也不用双引号包裹（否则含空格的路径会被截断）
        let body: String = files
            .iter()
            .map(|p| {
                let s = p.to_string_lossy().replace('\\', "/").replace('\'', "");
                format!("file '{s}'\n")
            })
            .collect();
        if let Err(e) = std::fs::write(&list_file, body) {
            failed.push((folder_name, format!("写列表文件失败：{e}")));
            continue;
        }
        let out = out_dir.join(format!("{}.mp4", sj_core::safe_name(&folder_name)));
        if out.exists() {
            let _ = std::fs::remove_file(&out);
        }
        let args: Vec<String> = vec![
            "-y".into(),
            "-f".into(),
            "concat".into(),
            "-safe".into(),
            "0".into(),
            "-i".into(),
            list_file.to_string_lossy().to_string(),
            "-c".into(),
            "copy".into(),
            "-bsf:a".into(),
            "aac_adtstoasc".into(),
            "-movflags".into(),
            "+faststart".into(),
            out.to_string_lossy().to_string(),
        ];
        match sj_media::run_ffmpeg(ffmpeg, &args, 0.0, |_| {}).await {
            Ok(()) if out.exists() => done.push(out),
            Ok(()) => failed.push((folder_name, "未生成输出文件".into())),
            Err(e) => failed.push((folder_name, format!("{e:#}"))),
        }
        let _ = std::fs::remove_file(&list_file);
    }
    Ok((done, failed))
}

// ---------------------------------------------------------------- 视频信息（缓存提取）

/// 原版 `SanitizeFileName`：只留字母数字（含汉字），截断 120
pub fn sanitize_file_name(name: &str) -> String {
    let s: String = name
        .chars()
        .filter(|c| c.is_alphanumeric())
        .collect();
    s.chars().take(120).collect()
}

/// 已缓存的识别结果：字幕（ASR）、画面片段（分镜改写）、剧情（影视解析）
pub struct CacheBundle {
    pub subtitle: Option<String>,
    pub hua: Option<String>,
    pub juqing: Option<String>,
}

impl CacheBundle {
    pub fn has_subtitle(&self) -> bool {
        self.subtitle.is_some()
    }
    pub fn has_hua(&self) -> bool {
        self.hua.is_some()
    }
    pub fn has_juqing(&self) -> bool {
        self.juqing.is_some()
    }
}

/// 读本机已有的识别缓存。
/// 说明：Rust 版没有 per-video 的剧情缓存（影视解析结果落在 work 目录，不按视频索引），
/// 所以「剧情」一律按未识别处理，与原版「未识别就跳过」的行为一致。
pub fn read_caches(video: &Path) -> CacheBundle {
    let subtitle = super::asr_rec::read_cache(video)
        .filter(|v| !v.is_empty())
        .and_then(|v| serde_json::to_string_pretty(&v).ok());
    let hua = super::asr_rec::read_gaixie_cache(video)
        .filter(|v| !v.is_empty())
        .and_then(|v| serde_json::to_string_pretty(&v).ok());
    CacheBundle { subtitle, hua, juqing: None }
}

/// 原版「提取」：视频本体 + 已有的 `_srt.json` / `_hua.json` / `_juqing.json` 写入 `dir/name/`
/// 返回 (子目录, 复制文件数, 未识别跳过的项)
pub fn extract_bundle(
    video: &Path,
    dir: &Path,
    name: &str,
) -> Result<(PathBuf, usize, Vec<String>)> {
    if !video.is_file() {
        bail!("视频文件不存在：{}", video.display());
    }
    let clean = sanitize_file_name(name);
    if clean.is_empty() {
        bail!("请输入文件名");
    }
    let sub = dir.join(&clean);
    std::fs::create_dir_all(&sub)
        .with_context(|| format!("无法创建子文件夹：{}", sub.display()))?;
    let caches = read_caches(video);
    let ext = video
        .extension()
        .map(|e| format!(".{}", e.to_string_lossy()))
        .unwrap_or_default();
    let vpath = sub.join(format!("{clean}{ext}"));
    std::fs::copy(video, &vpath)
        .with_context(|| format!("复制视频失败：{}", vpath.display()))?;
    let mut n = 1usize;
    let mut skipped: Vec<String> = Vec::new();
    match &caches.subtitle {
        Some(j) => {
            std::fs::write(sub.join(format!("{clean}_srt.json")), j)?;
            n += 1;
        }
        None => skipped.push("字幕".into()),
    }
    match &caches.hua {
        Some(j) => {
            std::fs::write(sub.join(format!("{clean}_hua.json")), j)?;
            n += 1;
        }
        None => skipped.push("画面".into()),
    }
    match &caches.juqing {
        Some(j) => {
            std::fs::write(sub.join(format!("{clean}_juqing.json")), j)?;
            n += 1;
        }
        None => skipped.push("剧情".into()),
    }
    Ok((sub, n, skipped))
}

/// AI 改标题（原版 `GenerateTitleAsync` 的 prompt，逐字对齐）
pub async fn ai_title(
    cfg: &sj_core::Config,
    model: &str,
    current: &str,
    max_len: usize,
) -> Result<String> {
    let prompt = format!(
        "你是一名爆款短剧标题优化师。请把给定的视频文件名（即当前标题）改写成一个更有吸引力、更能引发好奇心的短剧标题。\n\
要求：\n\
1. 标题口语化、有悬念、有冲突，符合爆款短剧标题风格。\n\
2. 不出现人物姓名，用泛化称呼（男人、女人、小女孩、婆婆、总裁等）。\n\
3. 标题总长度不能超过 {max_len} 个字。\n\
4. 标题里不要有空格和特殊符号，只保留汉字、字母、数字，以及逗号、句号、感叹号、问号。\n\
5. 只输出标题本身，不要任何解释、引号、序号或 Markdown 标记。\n\n\
当前标题：{current}"
    );
    let o = sj_ai::ChatOpts {
        base: cfg.llm_base.clone(),
        key: cfg.llm_key.clone(),
        model: model.to_string(),
        system: String::new(),
        user: prompt,
        temperature: 0.9,
    };
    let raw = sj_ai::chat(&o).await?;
    let t = sanitize_title(raw.trim());
    if t.trim().is_empty() {
        bail!("标题生成结果为空");
    }
    let chars: Vec<char> = t.chars().collect();
    let t = if chars.len() > max_len {
        chars[..max_len].iter().collect()
    } else {
        t
    };
    Ok(t)
}

// ---------------------------------------------------------------- 消重专家（ToolsVideoDedupExpert）

/// 极简 xorshift 随机源（原版用 System.Random；这里不引三方依赖）
pub(crate) struct Rng(u64);

impl Rng {
    pub(crate) fn new(seed: u64) -> Self {
        let mut s = seed;
        if s == 0 {
            s = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos() as u64)
                .unwrap_or(0x9E37_79B9_7F4A_7C15);
        }
        Rng(s | 1)
    }
    pub(crate) fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }
    /// [0,1)
    pub(crate) fn unit(&mut self) -> f64 {
        (self.next() >> 11) as f64 / (1u64 << 53) as f64
    }
    pub(crate) fn range(&mut self, lo: f64, hi: f64) -> f64 {
        lo + self.unit() * (hi - lo)
    }
}

/// 一次消重处理实际用的随机参数（回给界面展示）
#[derive(Debug, Clone, serde::Serialize)]
pub struct DedupParams {
    pub scale: f64,
    pub speed: f64,
    pub hue: f64,
    pub fps: f64,
    pub width: u32,
    pub height: u32,
    pub bitrate_kbps: u32,
    pub has_audio: bool,
}

fn make_even(v: f64) -> u32 {
    let n = v.round().max(2.0) as u32;
    (n / 2) * 2
}

/// 原版 `ToolsVideoDedupExpert.RunWithEncoder`：随机缩放/变速/色相/帧率 + 同码率量级重编码
pub async fn dedup_expert(
    ffmpeg: &Path,
    ffprobe: &Path,
    input: &Path,
    out: &Path,
    enc: Encoder,
    seed: u64,
) -> Result<DedupParams> {
    let info = sj_media::probe(ffprobe, input)?;
    let mut rng = Rng::new(seed ^ (input.to_string_lossy().len() as u64) << 17);
    let scale_factor = rng.range(0.9, 1.0);
    let speed = rng.range(0.95, 1.05);
    let hue = rng.range(-6.0, 6.0);
    let fps = rng.range(24.0, 30.0);
    let target_w = make_even(info.width as f64 * scale_factor);
    let target_h = make_even(info.height as f64 * scale_factor);
    // 码率：原文件码率 × (0.95~1.15)，读不到就用 3000k（原版兜底）
    let src_kbps = if info.duration > 0.0 && info.size_bytes > 0 {
        (info.size_bytes as f64 * 8.0 / info.duration / 1000.0) as u32
    } else {
        0
    };
    let base = if src_kbps > 0 { src_kbps } else { 3000 };
    let bitrate = (base as f64 * rng.range(0.95, 1.15)).round().max(200.0) as u32;

    let mut vf = vec![format!(
        "scale={w}:{h}:force_original_aspect_ratio=decrease,pad={w}:{h}:(ow-iw)/2:(oh-ih)/2",
        w = target_w,
        h = target_h
    )];
    if (speed - 1.0).abs() > 0.005 {
        vf.push(format!("setpts=PTS/{speed:.4}"));
    }
    vf.push(format!("hue=h={hue:.4}"));
    vf.push(format!("fps={fps:.3}"));
    vf.push("format=yuv420p".into());
    let vf_str = vf.join(",");
    let af = if info.has_audio && (speed - 1.0).abs() > 0.005 {
        Some(format!("atempo={speed:.4}"))
    } else {
        None
    };

    let enc_args: Vec<&str> = match enc {
        Encoder::Nvenc => vec!["h264_nvenc", "-preset", "p1"],
        Encoder::Qsv => vec!["h264_qsv"],
        _ => vec!["libx264", "-preset", "medium"],
    };
    let build = |codec: &[&str]| -> Vec<String> {
        let mut a: Vec<String> = vec!["-y".into(), "-i".into(), input.to_string_lossy().to_string()];
        a.push("-vf".into());
        a.push(vf_str.clone());
        if let Some(f) = &af {
            a.push("-af".into());
            a.push(f.clone());
        }
        a.push("-c:v".into());
        a.extend(codec.iter().map(|s| s.to_string()));
        a.push("-b:v".into());
        a.push(format!("{bitrate}k"));
        a.push("-pix_fmt".into());
        a.push("yuv420p".into());
        if info.has_audio {
            a.push("-c:a".into());
            a.push("aac".into());
            a.push("-b:a".into());
            a.push("128k".into());
        } else {
            a.push("-an".into());
        }
        a.push("-movflags".into());
        a.push("+faststart".into());
        a.push(out.to_string_lossy().to_string());
        a
    };

    let params = DedupParams {
        scale: scale_factor,
        speed,
        hue,
        fps,
        width: target_w,
        height: target_h,
        bitrate_kbps: bitrate,
        has_audio: info.has_audio,
    };

    // 硬编优先，失败回退 CPU（原版同一策略）
    let hw_try = matches!(enc, Encoder::Nvenc | Encoder::Qsv);
    if hw_try {
        if out.exists() {
            let _ = std::fs::remove_file(out);
        }
        if sj_media::run_ffmpeg(ffmpeg, &build(&enc_args), info.duration, |_| {})
            .await
            .is_ok()
            && out.exists()
        {
            return Ok(params);
        }
    }
    if out.exists() {
        let _ = std::fs::remove_file(out);
    }
    sj_media::run_ffmpeg(ffmpeg, &build(&["libx264", "-preset", "medium"]), info.duration, |_| {}).await?;
    if !out.exists() {
        bail!("消重处理未生成输出文件");
    }
    Ok(params)
}

// ---------------------------------------------------------------- 视频去重（ToolsVideoDedup）

/// 原版 `ToolsVideoDedup` 的参数区间（默认值逐项对齐 DedupConfig）
#[derive(Debug, Clone, serde::Deserialize)]
#[serde(default)]
pub struct DedupCfg {
    pub brightness_min: f64,
    pub brightness_max: f64,
    pub contrast_min: f64,
    pub contrast_max: f64,
    pub saturation_min: f64,
    pub saturation_max: f64,
    pub sharpen_min: f64,
    pub sharpen_max: f64,
    pub zoom_min: f64,
    pub zoom_max: f64,
    pub rotate_min: f64,
    pub rotate_max: f64,
    pub flip_enabled: bool,
    pub fps_min: f64,
    pub fps_max: f64,
    /// 1 = 码率倍率模式，2 = 固定码率
    pub bitrate_mode: u8,
    pub bitrate_mult_min: f64,
    pub bitrate_mult_max: f64,
    pub bitrate_fixed: u32,
    /// 2 = 按镜头分段处理（原版依赖外部 video_split.exe）
    pub split_mode: u8,
}

impl Default for DedupCfg {
    fn default() -> Self {
        DedupCfg {
            brightness_min: -0.05,
            brightness_max: 0.05,
            contrast_min: 0.95,
            contrast_max: 1.05,
            saturation_min: 0.95,
            saturation_max: 1.05,
            sharpen_min: 1.0,
            sharpen_max: 1.2,
            zoom_min: 0.02,
            zoom_max: 0.15,
            rotate_min: -1.5,
            rotate_max: 1.5,
            flip_enabled: false,
            fps_min: 24.0,
            fps_max: 30.0,
            bitrate_mode: 1,
            bitrate_mult_min: 1.05,
            bitrate_mult_max: 1.95,
            bitrate_fixed: 3000,
            split_mode: 1,
        }
    }
}

/// 单次处理滚动出来的具体参数
#[derive(Debug, Clone, serde::Serialize)]
pub struct DedupRolled {
    pub brightness: f64,
    pub contrast: f64,
    pub saturation: f64,
    pub sharpen: f64,
    pub zoom: f64,
    pub rotate: f64,
    pub flip: bool,
    pub fps: f64,
    pub bitrate_kbps: u32,
    pub width: u32,
    pub height: u32,
}

fn range(rng: &mut Rng, min: f64, max: f64) -> f64 {
    if max <= min {
        min
    } else {
        min + rng.unit() * (max - min)
    }
}

/// 原版 `BuildVideoFilter`：eq → unsharp → crop+scale(zoom) → hflip → scale+rotate+crop → fps → yuv420p
fn dedup_filter(p: &DedupRolled) -> String {
    let mut v: Vec<String> = Vec::new();
    v.push(format!(
        "eq=brightness={:.4}:contrast={:.4}:saturation={:.4}",
        p.brightness, p.contrast, p.saturation
    ));
    let amt = (0.2 + (p.sharpen - 0.5) * 0.8).max(0.0);
    v.push(format!("unsharp=5:5:{amt:.4}"));
    if p.zoom > 0.0001 && p.width > 0 && p.height > 0 {
        let z = 1.0 - p.zoom;
        v.push(format!("crop=trunc(iw*{z:.4}/2)*2:trunc(ih*{z:.4}/2)*2"));
        v.push(format!("scale={}:{}", p.width, p.height));
    }
    if p.flip {
        v.push("hflip".into());
    }
    if p.rotate.abs() > 0.001 && p.width > 0 && p.height > 0 {
        let rad = p.rotate.abs() * std::f64::consts::PI / 180.0;
        let (co, si) = (rad.cos(), rad.sin());
        let (w, h) = (p.width as f64, p.height as f64);
        let s1 = w / (w * co + h * si);
        let s2 = h / (h * co + w * si);
        let s = s1.max(s2) * 1.02;
        let mut sw = (w * s).ceil() as u32;
        let mut sh = (h * s).ceil() as u32;
        if sw % 2 != 0 {
            sw += 1;
        }
        if sh % 2 != 0 {
            sh += 1;
        }
        let r = p.rotate * std::f64::consts::PI / 180.0;
        v.push(format!(
            "scale={sw}:{sh},rotate={r:.6}:fillcolor=black,crop={}:{}:(iw-{})/2:(ih-{})/2",
            p.width, p.height, p.width, p.height
        ));
    }
    v.push(format!("fps={:.3}", p.fps));
    v.push("format=yuv420p".into());
    v.join(",")
}

/// 原版 `ToolsVideoDedup.ProcessOneFile` 的非分段分支：
/// 逐文件参数随机 + `-c:a copy` + 固定/倍率码率，输出 `<原名>_去重.mp4`
pub async fn dedup_video(
    ffmpeg: &Path,
    ffprobe: &Path,
    input: &Path,
    out: &Path,
    enc: Encoder,
    cfg: &DedupCfg,
    seed: u64,
) -> Result<DedupRolled> {
    if cfg.split_mode == 2 {
        // 原版用外部 video_split.exe 做镜头检测；本机与运行版都没有该程序，行为保持一致：直接报错
        bail!("按镜头分段需要 video_split.exe（原版外部工具），当前环境未提供，请改用不分段模式");
    }
    let info = sj_media::probe(ffprobe, input)?;
    let mut rng = Rng::new(seed);
    let src_kbps = if info.duration > 0.0 && info.size_bytes > 0 {
        (info.size_bytes as f64 * 8.0 / info.duration / 1000.0) as f64
    } else {
        0.0
    };
    let bitrate = if cfg.bitrate_mode == 2 {
        cfg.bitrate_fixed
    } else if src_kbps > 0.0 {
        (src_kbps * range(&mut rng, cfg.bitrate_mult_min, cfg.bitrate_mult_max)).round() as u32
    } else {
        3000
    };
    let p = DedupRolled {
        brightness: range(&mut rng, cfg.brightness_min, cfg.brightness_max),
        contrast: range(&mut rng, cfg.contrast_min, cfg.contrast_max),
        saturation: range(&mut rng, cfg.saturation_min, cfg.saturation_max),
        sharpen: range(&mut rng, cfg.sharpen_min, cfg.sharpen_max),
        zoom: range(&mut rng, cfg.zoom_min, cfg.zoom_max),
        rotate: range(&mut rng, cfg.rotate_min, cfg.rotate_max),
        flip: cfg.flip_enabled && (rng.next() % 2 == 0),
        fps: range(&mut rng, cfg.fps_min, cfg.fps_max),
        bitrate_kbps: bitrate.max(100),
        width: info.width,
        height: info.height,
    };
    let vf = dedup_filter(&p);
    let enc_args: Vec<&str> = match enc {
        Encoder::Nvenc => vec!["h264_nvenc", "-preset", "p1"],
        Encoder::Qsv => vec!["h264_qsv"],
        _ => vec!["libx264", "-preset", "medium"],
    };
    let mut args: Vec<String> = vec!["-y".into(), "-i".into(), input.to_string_lossy().to_string()];
    args.push("-vf".into());
    args.push(vf);
    args.push("-c:v".into());
    args.extend(enc_args.iter().map(|s| s.to_string()));
    args.push("-b:v".into());
    args.push(format!("{}k", p.bitrate_kbps));
    args.push("-pix_fmt".into());
    args.push("yuv420p".into());
    if info.has_audio {
        args.push("-c:a".into());
        args.push("copy".into());
    } else {
        args.push("-an".into());
    }
    args.push("-movflags".into());
    args.push("+faststart".into());
    args.push(out.to_string_lossy().to_string());
    sj_media::run_ffmpeg(ffmpeg, &args, info.duration, |_| {}).await?;
    if !out.exists() {
        bail!("视频去重未生成输出文件");
    }
    Ok(p)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_name_rule() {
        assert_eq!(compute_new_name("#热播剧 第一集 01 高清!.mp4"), "第一集01高清.mp4");
        assert_eq!(compute_new_name("a b\u{3000}c.MP4"), "abc.MP4");
        assert_eq!(compute_new_name("第1集【完】.mp4"), "第1集完.mp4");
        // 全是非法字符时回退原名
        assert_eq!(compute_new_name("【】.mp4"), "【】.mp4");
    }

    #[test]
    fn title_rule() {
        assert_eq!(sanitize_title("他 早知结局！（炸裂）"), "他早知结局！炸裂");
    }

    #[test]
    fn episode_key() {
        assert_eq!(episode_sort_key("剧名 第十二集.mp4"), 12);
        assert_eq!(episode_sort_key("第3话 反转.mp4"), 3);
        assert_eq!(episode_sort_key("07_x.mp4"), 7);
        assert_eq!(episode_sort_key("花絮 88.mp4"), 88);
        assert_eq!(episode_sort_key("无序号.mp4"), u64::MAX);
    }

    #[test]
    fn cn_numbers() {
        assert_eq!(parse_cn_number("十"), Some(10));
        assert_eq!(parse_cn_number("十二"), Some(12));
        assert_eq!(parse_cn_number("二十"), Some(20));
        assert_eq!(parse_cn_number("二十一"), Some(21));
        assert_eq!(parse_cn_number("一百零五"), Some(105));
    }

    #[test]
    fn file_name_sanitize() {
        assert_eq!(sanitize_file_name("A_第一集-01.mp4"), "A第一集01mp4");
    }

    #[test]
    fn dedup_filter_order() {
        let p = DedupRolled {
            brightness: 0.01,
            contrast: 1.0,
            saturation: 1.02,
            sharpen: 1.1,
            zoom: 0.05,
            rotate: 0.0,
            flip: true,
            fps: 26.0,
            bitrate_kbps: 3000,
            width: 1080,
            height: 1920,
        };
        let f = dedup_filter(&p);
        let parts: Vec<&str> = f.split(',').collect();
        assert!(f.starts_with("eq=brightness=0.0100:contrast=1.0000:saturation=1.0200"));
        assert!(f.contains("unsharp=5:5:"));
        assert!(f.contains("crop=trunc(iw*0.9500/2)*2:trunc(ih*0.9500/2)*2"));
        assert!(f.contains("scale=1080:1920"));
        assert!(f.contains("hflip"));
        assert!(f.ends_with("fps=26.000,format=yuv420p"));
        // 色相/旋转关掉时不应出现 rotate
        assert!(!f.contains("rotate="));
        assert!(parts.len() >= 6);
    }

    #[test]
    fn dedup_cfg_defaults() {
        let c = DedupCfg::default();
        assert_eq!(c.bitrate_mode, 1);
        assert_eq!(c.bitrate_fixed, 3000);
        assert!((c.zoom_min - 0.02).abs() < 1e-9);
        assert!((c.rotate_max - 1.5).abs() < 1e-9);
        assert!(!c.flip_enabled);
        assert_eq!(c.split_mode, 1);
    }
}
