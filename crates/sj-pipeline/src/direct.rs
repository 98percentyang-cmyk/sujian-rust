//! 原版「二创去重 · 直出版」独立管线 —— 逐段移植 `XinRuiSuJianAI.Views/QuChongZhiChu.cs` 的 `RenderVideoAsync` 及其下游方法。
//!
//! 与原版的对应关系：
//!   * `MaskOriginalVideoAsync` / `BuildSubtitleMaskFilter`：原字幕区域遮挡（纯黑 drawbox 或 crop+boxblur+overlay 模糊）
//!   * `BuildDedupFilters`：每段独立随机去重扰动（缩放 1.03~1.15 / 旋转 ±3° / hflip / 亮度 ±0.06 / 对比 0.9~1.1 / 锐化 0.3~1.2）
//!   * `RenderSegmentAsync`：解说段逐段渲染（ratio≤1.25 时 `setpts=PTS*ratio` 变速；>1.25 时居中裁原速；
//!     配音 `loudnorm=I=-14:TP=-1.5:LRA=11,apad`；`fps` 归一 + `tpad` 尾帧克隆；x264 veryfast 按源码率）
//!   * `RenderOriginalRunAsync`：连续的非解说段（对白/画面）合并成一条连续原声段，一次切出
//!   * 合并分段：concat demuxer 无损拼接 + aac 重编码 192k
//!   * `ApplySweepPipAsync`：扫光（径向光带 sin 扫过）与画中画蒙版（geq 椭圆羽化 alpha 蒙版 + 素材缩放叠加）
//!   * `RecognizeFullAudioAsync`：对成片音轨再跑一遍 ASR，标点切句得字幕行
//!   * `BuildSegAss`：字幕字号自适应（min(H/10, W/(最长句*1.1)) 下限 40）、白字黑边、关键词样式 `{\rKeyword}`、
//!     弹出花字（Huazi1 + `\pos` 四角轮换 + `\t` 弹出放大 + `huaziTimes` 收集）
//!   * `BurnSubtitleAndFinalizeAsync`：ass 烧录（带 fontsdir）+ 配音音量×voice_volume +
//!     花字音效（模板 mp3 volume=1.5，按 huaziTimes `adelay` 延迟后并入 amix）+ BGM 循环，x264 crf16 superfast
//!   * `MaskLogoVideoAsync` + `LogoMaskHelper`：`task.logo_shapes` 形状 → geq 生成黑白蒙版 → gblur 羽化 alphamerge 遮挡
//!   * `RenderVideoNoRewriteAsync`（批量直出「不修改文案」）：仅 `fps` 归一 + 扫光 + 画中画，音频直拷，不去重/不遮挡/不加字幕
//!
//! 未移植：试用水印、GPU 解码/硬件编码候选回退（固定 libx264，即原版首选编码）

use anyhow::{bail, Context, Result};
use std::path::{Path, PathBuf};
use std::process::Stdio;

use sj_core::settings::TaskSettings;

/// 直出版管线的一个时间轴条目（对应原版 `Config.PipeiListModel`）
#[derive(Debug, Clone)]
pub struct DirectItem {
    /// "narration" | "srt" | "hua"
    pub kind: String,
    pub sta: f64,
    pub end: f64,
    pub text: String,
    /// 配音 wav（已裁静音，24k 单声道）
    pub audio: Option<PathBuf>,
    /// 配音真实时长（秒）
    pub audio_dur: f64,
}

/// 弹出花字条目（原版 `MatchHuaziAsync` 返回 `{text, sta}`）
#[derive(Debug, Clone)]
pub struct HuaziItem {
    pub text: String,
    pub sta: f64,
}

pub struct DirectReq<'a> {
    pub input: &'a Path,
    pub items: &'a [DirectItem],
    pub width: u32,
    pub height: u32,
    pub fps: f64,
    pub has_audio: bool,
    /// 源视频格式码率（kbps），对应原版 `ComputeBitrate`
    pub bitrate_k: u32,
    pub task: &'a TaskSettings,
    pub keywords: &'a [String],
    /// 弹出花字（仅 `use_huazi` 时为非空）
    pub huazi: &'a [HuaziItem],
    /// 花字模板音效 mp3（`BaseData/JyBag/audio/…`，直出页取第一个带 mp3 的模板）
    pub huazi_sfx: Option<&'a Path>,
    /// 字体目录（`BaseData/JyBag/Font`，烧录时作为 ass 的 fontsdir）
    pub fonts_dir: Option<&'a Path>,
    pub bgm: Option<&'a Path>,
    pub work: &'a Path,
    pub ffmpeg: &'a Path,
    /// 本机字幕识别地址（未走火山时用）
    pub asr_url: &'a str,
    /// 本机字幕引擎（sensevoice / whisper）
    pub asr_engine: &'a str,
    /// 字幕识别配置（原版 `SubtitleService.RecognizeAsync` 跟随 SettingsFile：火山 / 本机）
    pub subtitle_source: &'a str,
    pub zimu_api_key: &'a str,
    pub zimu_resource_id: &'a str,
    pub upload_key: &'a str,
    /// 日志回调（直出模块只打 INFO/WARN 级信息）
    pub log: &'a (dyn Fn(&str) + Send + Sync),
}

fn log(req_log: &(dyn Fn(&str) + Send + Sync), msg: &str) {
    req_log(msg);
}

// ---------------------------------------------------------------- 小工具

fn make_even(v: i64) -> i64 {
    let v = v.max(0);
    if v % 2 != 0 {
        v + 1
    } else {
        v
    }
}

pub struct Rng(u64);
impl Rng {
    pub fn new(seed: u64) -> Self {
        Rng(seed | 1)
    }
    fn next_f64(&mut self) -> f64 {
        // xorshift64*
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        let v = x.wrapping_mul(0x2545F4914F6CDD1D);
        (v >> 11) as f64 / (1u64 << 53) as f64
    }
}

async fn run_ff(ff: &Path, cwd: Option<&Path>, args: &[String], what: &str) -> Result<()> {
    let mut cmd = tokio::process::Command::new(ff);
    if let Some(d) = cwd {
        cmd.current_dir(d);
    }
    cmd.args(args).stdin(Stdio::null());
    let out = cmd.output().await.with_context(|| format!("启动 ffmpeg 失败（{what}）"))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        let tail: Vec<&str> = err.lines().rev().take(8).collect::<Vec<_>>().into_iter().rev().collect();
        bail!("{what} 失败：{}", tail.join("\n"));
    }
    Ok(())
}

// ---------------------------------------------------------------- 编码器候选（原版 BuildVideoCodecCandidates / RunCombinedEncodeAsync / RunVideoEncodeWithFallbackAsync）

/// 原版 Tools.DetectHardwareAccel：逐个试编码器（nvenc → qsv → amf），探测一次缓存
fn detect_hw_kind(ff: &Path) -> &'static str {
    use std::sync::OnceLock;
    static HW: OnceLock<&'static str> = OnceLock::new();
    *HW.get_or_init(|| {
        let check = |args: &[&str]| -> bool {
            std::process::Command::new(ff)
                .args(["-hide_banner", "-loglevel", "error", "-f", "lavfi", "-i", "color=black:s=320x240:d=0.1", "-c:v"])
                .args(args)
                .args(["-f", "null", "-"])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .map(|s| s.success())
                .unwrap_or(false)
        };
        if check(&["h264_nvenc", "-preset", "p1"]) {
            "cuda"
        } else if check(&["h264_qsv"]) {
            "qsv"
        } else if check(&["h264_amf", "-quality", "speed", "-usage", "transcoding"]) {
            "amf"
        } else {
            ""
        }
    })
}

/// 硬件编码候选 + libx264 兜底（按原版顺序与参数）
fn codec_candidates(ff: &Path, crf: Option<i64>, br: Option<u32>) -> Vec<String> {
    let mut list: Vec<String> = Vec::new();
    match detect_hw_kind(ff) {
        "cuda" => {
            if let Some(k) = br {
                list.push(format!("h264_nvenc -preset p1 -b:v {k}k"));
            } else if let Some(c) = crf {
                list.push(format!("h264_nvenc -preset p1 -cq {}", (c + 5).max(21)));
            }
        }
        "qsv" => {
            if let Some(k) = br {
                list.push(format!("h264_qsv -preset veryfast -b:v {k}k"));
            } else if let Some(c) = crf {
                list.push(format!("h264_qsv -preset veryfast -global_quality {}", (c + 7).max(23)));
            }
        }
        "amf" => {
            if let Some(k) = br {
                list.push(format!("h264_amf -quality speed -usage transcoding -b:v {k}k"));
            } else if let Some(c) = crf {
                list.push("h264_amf -quality speed -usage transcoding -qp_i 23 -qp_p 23".into());
            }
        }
        _ => {}
    }
    if let Some(k) = br {
        list.push(format!("libx264 -preset veryfast -b:v {k}k"));
    } else if let Some(c) = crf {
        list.push(format!("libx264 -crf {c} -preset superfast"));
    } else {
        list.push("libx264 -preset veryfast".into());
    }
    list
}

/// 按候选顺序执行编码：`@@CODEC@@` 替换为编码器参数串，`@@HW@@` 替换为 `-hwaccel cuda` 或空。
/// 硬件编码 / GPU 解码失败自动回退下一个候选，最后 libx264。
async fn run_ff_enc(
    ff: &Path,
    cwd: Option<&Path>,
    args: &[String],
    crf: Option<i64>,
    br: Option<u32>,
    hw_decode: bool,
    what: &str,
) -> Result<()> {
    let cands = codec_candidates(ff, crf, br);
    let mut hw_opts: Vec<Vec<String>> = Vec::new();
    if hw_decode && detect_hw_kind(ff) == "cuda" {
        hw_opts.push(vec!["-hwaccel".into(), "cuda".into()]);
    }
    hw_opts.push(Vec::new());
    let mut last: Option<String> = None;
    for hw in &hw_opts {
        for c in &cands {
            let mut a: Vec<String> = Vec::with_capacity(args.len() + 6);
            for x in args {
                if x == "@@CODEC@@" {
                    a.push("-c:v".into());
                    a.extend(c.split_whitespace().map(|s| s.to_string()));
                } else if x == "@@HW@@" {
                    a.extend(hw.iter().cloned());
                } else {
                    a.push(x.clone());
                }
            }
            match run_ff(ff, cwd, &a, what).await {
                Ok(()) => return Ok(()),
                Err(e) => last = Some(format!("{e:#}")),
            }
        }
    }
    bail!(
        "{} 失败（已尝试 GPU/CPU 解码与硬件/软件编码）：{}",
        what,
        last.unwrap_or_else(|| "未知错误".into())
    )
}

fn to_ass_color(hex: &str) -> String {
    let h = hex.trim().trim_start_matches('#');
    if h.len() >= 6 {
        let r = &h[0..2];
        let g = &h[2..4];
        let b = &h[4..6];
        format!("&H00{}{}{}", b.to_ascii_uppercase(), g.to_ascii_uppercase(), r.to_ascii_uppercase())
    } else {
        "&H00FFFFFF".into()
    }
}

fn to_ass_time(sec: f64) -> String {
    let sec = sec.max(0.0);
    let mut h = (sec / 3600.0) as i64;
    let mut m = ((sec % 3600.0) / 60.0) as i64;
    let mut s = (sec % 60.0) as i64;
    let mut cs = ((sec - (sec as i64) as f64) * 100.0).round() as i64;
    if cs >= 100 {
        cs = 0;
        s += 1;
    }
    if s >= 60 {
        s -= 60;
        m += 1;
    }
    if m >= 60 {
        m -= 60;
        h += 1;
    }
    format!("{h}:{m:02}:{s:02}.{cs:02}")
}

fn escape_ass_text(text: &str) -> String {
    text.replace('\r', "").replace('\n', "\\N")
}

/// 原版 `QuChongZhiChu.IsPunctuation`
fn is_punct(c: char) -> bool {
    matches!(
        c,
        '\t' | '\n'
            | '\r'
            | ' '
            | '!'
            | '"'
            | '\''
            | '('
            | ')'
            | ','
            | '-'
            | '.'
            | ':'
            | ';'
            | '?'
            | '['
            | ']'
            | '{'
            | '}'
            | '~'
            | '·'
            | '—'
            | '‘'
            | '’'
            | '“'
            | '”'
            | '…'
            | '、'
            | '。'
            | '〈'
            | '〉'
            | '《'
            | '》'
            | '【'
            | '】'
            | '・'
            | '！'
            | '（'
            | '）'
            | '，'
            | '：'
            | '；'
            | '？'
            | '～'
    )
}

/// 原版 `SplitSentences`：按标点切分，标点丢弃
pub fn split_sentences(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    for c in text.chars() {
        if is_punct(c) {
            if !cur.is_empty() {
                out.push(std::mem::take(&mut cur));
            }
        } else {
            cur.push(c);
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// 原版 `ApplyKeywordStyle`：关键词按长度降序替换成 `{\rKeyword}词{\rDefault}`
fn apply_keyword_style(text: &str, keywords: &[String]) -> String {
    let mut ks: Vec<String> = keywords.iter().filter(|k| !k.is_empty()).cloned().collect();
    ks.sort_by(|a, b| b.chars().count().cmp(&a.chars().count()));
    let mut seen = std::collections::HashSet::new();
    ks.retain(|k| seen.insert(k.clone()));
    let mut out = text.to_string();
    for k in ks {
        if out.contains(&k) {
            out = out.replace(&k, &format!("{{\\rKeyword}}{k}{{\\rDefault}}"));
        }
    }
    out
}

fn resolve_font(name: &str) -> String {
    let n = name.trim();
    if n.is_empty() || n == "默认随机" {
        "Microsoft YaHei".into()
    } else {
        n.to_string()
    }
}

// ---------------------------------------------------------------- 遮挡

fn build_subtitle_mask_filter(task: &TaskSettings) -> String {
    if !task.mask_original || task.mask_region_w < 2 || task.mask_region_h < 2 {
        return String::new();
    }
    let x = make_even(task.mask_region_x as i64);
    let y = make_even(task.mask_region_y as i64);
    let mut w = make_even(task.mask_region_w as i64);
    let mut h = make_even(task.mask_region_h as i64);
    if w < 2 {
        w = 2;
    }
    if h < 2 {
        h = 2;
    }
    if !task.mask_blur {
        return format!("drawbox=x={x}:y={y}:w={w}:h={h}:color=black:t=fill");
    }
    let mn = w.min(h);
    if mn >= 4 {
        let k = mn / 2;
        let c = mn / 4;
        format!("split=2[main][copy];[copy]crop={w}:{h}:{x}:{y},boxblur={k}:2:{c}:2[blur];[main][blur]overlay={x}:{y}")
    } else {
        format!("drawbox=x={x}:y={y}:w={w}:h={h}:color=black:t=fill")
    }
}

async fn mask_original(req: &DirectReq<'_>, filter: &str) -> Result<PathBuf> {
    let masked = req.work.join("masked.mp4");
    let args: Vec<String> = vec![
        "-hide_banner".into(), "-loglevel".into(), "error".into(), "-y".into(),
        "-i".into(), req.input.to_string_lossy().to_string(),
        "-vf".into(), filter.to_string(),
        "@@CODEC@@".into(),
        "-pix_fmt".into(), "yuv420p".into(),
        "-c:a".into(), "aac".into(), "-b:a".into(), "128k".into(),
        masked.to_string_lossy().to_string(),
    ];
    run_ff_enc(req.ffmpeg, None, &args, Some(16), None, false, "遮挡原字幕").await?;
    Ok(masked)
}

/// 原版 `LogoMaskHelper.RenderMaskPng` + `MaskLogoVideoAsync`：黑底白形状（矩形/椭圆）→ 高斯模糊 sigma=12
/// 作为 alpha 蒙版，叠到原视频高斯模糊 sigma=20 的底图上（`alphamerge` + `overlay=0:0`）。
async fn mask_logo(req: &DirectReq<'_>, input: &Path) -> Result<PathBuf> {
    let task = req.task;
    let mut parts: Vec<String> = Vec::new();
    for s in &task.logo_shapes {
        if s.w < 1.0 || s.h < 1.0 {
            continue;
        }
        let e = if s.kind.eq_ignore_ascii_case("circle") {
            let rx = s.w / 2.0;
            let ry = s.h / 2.0;
            let cx = s.x + rx;
            let cy = s.y + ry;
            format!("lte(pow((X-{cx:.2})/{rx:.4},2)+pow((Y-{cy:.2})/{ry:.4},2),1)")
        } else {
            format!(
                "between(X,{:.2},{:.2})*between(Y,{:.2},{:.2})",
                s.x,
                s.x + s.w,
                s.y,
                s.y + s.h
            )
        };
        parts.push(format!("({e})"));
    }
    if parts.is_empty() {
        bail!("未设置任何 Logo 遮罩形状");
    }
    let (w, h) = (req.width, req.height);
    let mask_png = req.work.join("logo_mask.png");
    let geq = format!("format=gray,geq=lum='255*min(1,{})'", parts.join("+"));
    let a: Vec<String> = vec![
        "-hide_banner".into(), "-loglevel".into(), "error".into(), "-y".into(),
        "-f".into(), "lavfi".into(), "-i".into(), format!("color=c=black:s={w}x{h}"),
        "-vf".into(), geq,
        "-frames:v".into(), "1".into(),
        mask_png.to_string_lossy().to_string(),
    ];
    run_ff(req.ffmpeg, None, &a, "生成 Logo 遮罩").await?;
    let out = req.work.join("masked_logo.mp4");
    let fc = "[1:v]format=gray,gblur=sigma=12.00[mask];[0:v]split=2[a][b];[b]gblur=sigma=20.00[blur];[blur][mask]alphamerge[over];[a][over]overlay=0:0[out]";
    let args: Vec<String> = vec![
        "-hide_banner".into(), "-loglevel".into(), "error".into(), "-y".into(),
        "-i".into(), input.to_string_lossy().to_string(),
        "-i".into(), mask_png.to_string_lossy().to_string(),
        "-filter_complex".into(), fc.into(),
        "-map".into(), "[out]".into(), "-map".into(), "0:a".into(),
        "@@CODEC@@".into(),
        "-pix_fmt".into(), "yuv420p".into(),
        "-c:a".into(), "aac".into(), "-b:a".into(), "128k".into(),
        "-y".into(), out.to_string_lossy().to_string(),
    ];
    run_ff_enc(req.ffmpeg, None, &args, Some(16), None, false, "Logo 遮罩").await?;
    Ok(out)
}

// ---------------------------------------------------------------- 去重扰动

fn build_dedup_filters(task: &TaskSettings, w: u32, h: u32, rng: &mut Rng) -> String {
    let mut v: Vec<String> = Vec::new();
    if task.dedup_visual() {
        if task.dedup_scale {
            let f = 1.03 + rng.next_f64() * 0.12;
            let mut w2 = make_even((w as f64 * f).round() as i64);
            let mut h2 = make_even((h as f64 * f).round() as i64);
            if w2 <= w as i64 {
                w2 = make_even(w as i64 + 2);
            }
            if h2 <= h as i64 {
                h2 = make_even(h as i64 + 2);
            }
            v.push(format!("scale={w2}:{h2},crop={w}:{h}"));
        }
        if task.dedup_rotate {
            let rad = (rng.next_f64() * 6.0 - 3.0) * std::f64::consts::PI / 180.0;
            v.push(format!("rotate={rad:.6}:fillcolor=black"));
        }
        if task.dedup_flip {
            v.push("hflip".into());
        }
        if task.dedup_brightness {
            let b = rng.next_f64() * 0.12 - 0.06;
            v.push(format!("eq=brightness={b:.4}"));
        }
        if task.dedup_contrast {
            let c = 0.9 + rng.next_f64() * 0.2;
            v.push(format!("eq=contrast={c:.4}"));
        }
        if task.dedup_sharpen {
            let s = 0.3 + rng.next_f64() * 0.9;
            v.push(format!("unsharp=5:5:{s:.4}"));
        }
    }
    v.join(",")
}

// ---------------------------------------------------------------- 逐段渲染

#[allow(clippy::too_many_arguments)]
async fn render_segment(
    req: &DirectReq<'_>,
    source: &Path,
    item: &DirectItem,
    index: usize,
    rng: &mut Rng,
) -> Result<()> {
    let dub: Option<&Path> = if item.kind == "narration"
        && !item.text.trim().is_empty()
        && item.audio.as_ref().map(|p| p.is_file()).unwrap_or(false)
    {
        item.audio.as_deref()
    } else {
        None
    };
    let width = req.width;
    let height = req.height;
    let fps = if req.fps > 0.0 { req.fps } else { 30.0 };
    let mut video_dur = item.end - item.sta;
    if video_dur < 0.05 {
        video_dur = 0.05;
    }
    let mut audio_dur = if dub.is_some() { item.audio_dur } else { video_dur };
    if audio_dur < 0.05 {
        audio_dur = video_dur;
    }
    let ratio = audio_dur / video_dur;
    let mut ss = item.sta;
    let seek_eps = if fps > 0.0 { 1.0 / fps } else { 0.01 };
    let mut video_in_dur = (video_dur - seek_eps).max(0.05);
    let mut speed_filter = String::new();
    let out_dur: f64;
    if req.task.trim_center && dub.is_some() {
        // 原版 L3331-3340：批量直出版 trim_center —— 居中裁出 min(配音, 原段) 长度，不变速
        let crop_dur = audio_dur.min(video_dur);
        ss = item.sta + (video_dur - crop_dur) / 2.0;
        video_in_dur = (crop_dur - seek_eps).max(0.05);
        out_dur = crop_dur;
    } else if dub.is_some() {
        if ratio <= 1.25 {
            out_dur = audio_dur;
            if (ratio - 1.0).abs() > 0.005 {
                speed_filter = format!("setpts=PTS*{ratio:.6}");
            }
        } else {
            // 原版 L3352-3360：ratio>1.25 不挤压画面，直接取满 audioDur 的源画面（原速播）
            out_dur = audio_dur;
            video_in_dur = (audio_dur - seek_eps).max(0.05);
        }
    } else {
        out_dur = video_dur;
    }
    let out_dur = if fps > 0.0 { (out_dur * fps).round() / fps } else { out_dur };

    let mut a: Vec<String> = Vec::new();
    a.extend(["-hide_banner".into(), "-loglevel".into(), "error".into(), "-y".into()]);
    a.push("-ss".into());
    a.push(format!("{ss:.3}"));
    a.push("-t".into());
    a.push(format!("{video_in_dur:.3}"));
    a.push("-i".into());
    a.push(source.to_string_lossy().to_string());
    if let Some(d) = dub {
        a.push("-i".into());
        a.push(d.to_string_lossy().to_string());
    }
    let dedup = build_dedup_filters(req.task, width, height, rng);
    let mut vparts: Vec<String> = Vec::new();
    if !dedup.is_empty() {
        vparts.push(dedup);
    }
    if !speed_filter.is_empty() {
        vparts.push(speed_filter);
    }
    vparts.push(format!("fps={fps:.3},format=yuv420p"));
    vparts.push("tpad=stop_mode=clone:stop_duration=2".into());
    let vchain = format!("[0:v]{}[vout]", vparts.join(","));
    let a_base = if dub.is_some() {
        "[1:a]loudnorm=I=-14:TP=-1.5:LRA=11,apad[aBase]".to_string()
    } else if !req.has_audio {
        "anullsrc=r=44100:cl=stereo[aBase]".to_string()
    } else {
        "[0:a]apad[aBase]".to_string()
    };
    let achain = "[aBase]aresample=44100[aout]".to_string();
    let fc = format!("{vchain};{a_base};{achain}");
    a.push("-filter_complex".into());
    a.push(fc);
    a.extend(["-map".into(), "[vout]".into(), "-map".into(), "[aout]".into()]);
    let br = req.bitrate_k.max(500);
    a.extend([
        "@@CODEC@@".into(),
        "-pix_fmt".into(), "yuv420p".into(),
        "-c:a".into(), "aac".into(), "-b:a".into(), "128k".into(), "-ar".into(), "44100".into(), "-ac".into(), "2".into(),
        "-t".into(), format!("{out_dur:.3}"),
        "-movflags".into(), "+faststart".into(),
        "-y".into(), format!("seg_{index:04}.mp4"),
    ]);
    let what = format!("渲染片段 {}", index + 1);
    run_ff_enc(req.ffmpeg, Some(req.work), &a, None, Some(br), false, &what).await
}

/// 连续的非解说段（对白/画面）合并成一条原声段
async fn render_original_run(
    req: &DirectReq<'_>,
    source: &Path,
    run: &[DirectItem],
    index: usize,
    rng: &mut Rng,
) -> Result<()> {
    let fps = if req.fps > 0.0 { req.fps } else { 30.0 };
    let run_start = run[0].sta;
    let run_end = run[run.len() - 1].end;
    let mut run_dur = run_end - run_start;
    if run_dur < 0.05 {
        run_dur = 0.05;
    }
    run_dur = (run_dur * fps).round() / fps;
    let seek_eps = 1.0 / fps;
    let video_in_dur = (run_dur - seek_eps).max(0.05);
    let dedup = build_dedup_filters(req.task, req.width, req.height, rng);
    let mut vparts: Vec<String> = Vec::new();
    if !dedup.is_empty() {
        vparts.push(dedup);
    }
    vparts.push(format!("fps={fps:.3},format=yuv420p"));
    vparts.push("tpad=stop_mode=clone:stop_duration=2".into());
    let vchain = format!("[0:v]{}[vout]", vparts.join(","));
    let a_base = if req.has_audio {
        "[0:a]apad[aBase]".to_string()
    } else {
        "anullsrc=r=44100:cl=stereo[aBase]".to_string()
    };
    let fc = format!("{vchain};{a_base};[aBase]aresample=44100[aout]");
    let br = req.bitrate_k.max(500);
    let a: Vec<String> = vec![
        "-hide_banner".into(), "-loglevel".into(), "error".into(), "-y".into(),
        "-ss".into(), format!("{run_start:.3}"),
        "-t".into(), format!("{video_in_dur:.3}"),
        "-i".into(), source.to_string_lossy().to_string(),
        "-filter_complex".into(), fc,
        "-map".into(), "[vout]".into(), "-map".into(), "[aout]".into(),
        "@@CODEC@@".into(),
        "-pix_fmt".into(), "yuv420p".into(),
        "-c:a".into(), "aac".into(), "-b:a".into(), "128k".into(), "-ar".into(), "44100".into(), "-ac".into(), "2".into(),
        "-t".into(), format!("{run_dur:.3}"),
        "-movflags".into(), "+faststart".into(),
        "-y".into(), format!("seg_{index:04}.mp4"),
    ];
    run_ff_enc(req.ffmpeg, Some(req.work), &a, None, Some(br), false, &format!("渲染原片 {}", index + 1)).await
}

// ---------------------------------------------------------------- 扫光 / 画中画

fn build_pip_alpha_expr(task: &TaskSettings, width: u32, height: u32) -> Option<String> {
    let portrait = height > width;
    let has = if portrait { task.pip_portrait_has_sel } else { task.pip_landscape_has_sel };
    if !has {
        return None;
    }
    let (x, y, w, h) = if portrait {
        (task.pip_portrait_x, task.pip_portrait_y, task.pip_portrait_w, task.pip_portrait_h)
    } else {
        (task.pip_landscape_x, task.pip_landscape_y, task.pip_landscape_w, task.pip_landscape_h)
    };
    if w == 0 || h == 0 {
        return None;
    }
    let (bw, bh) = if portrait { (1080.0, 1920.0) } else { (1920.0, 1080.0) };
    let sx = width as f64 / bw;
    let sy = height as f64 / bh;
    let rx = x as f64 * sx;
    let ry = y as f64 * sy;
    let rw = w as f64 * sx;
    let rh = h as f64 * sy;
    let cx = rx + rw / 2.0;
    let cy = ry + rh / 2.0;
    let hw = rw / 2.0;
    let hh = rh / 2.0;
    let min_half = hw.min(hh).max(1.0);
    let feather_val = task.pip_mask_feather as f64;
    let min_wh = width.min(height) as f64;
    let feather_px = (feather_val / 100.0 * min_wh * 0.5).max(1.0);
    let arg = format!("max(abs((X-{cx:.2})/{hw:.2}),abs((Y-{cy:.2})/{hh:.2}))");
    Some(format!("255*clip(1-({arg}-1)*{min_half:.2}/{feather_px:.2},0,1)"))
}

fn is_image_file(p: &Path) -> bool {
    let ext = p.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    matches!(ext.as_str(), "jpg" | "jpeg" | "png" | "webp" | "bmp" | "gif")
}

/// 原版 `ApplySweepPipAsync`：可选 `pre_filter`（如 `fps=30.000` 归一）→ 画中画（素材 + 羽化 alpha 蒙版）
/// → 扫光（正弦扫过的径向光带）→ `format=yuv420p`，按源码率编码、音频直拷、`-t mainDur`。
async fn apply_sweep_pip(
    req: &DirectReq<'_>,
    input: &Path,
    main_dur: f64,
    pre_filter: Option<&str>,
    out_name: &str,
) -> Result<PathBuf> {
    let task = req.task;
    let width = req.width;
    let height = req.height;
    let sweep_on = task.use_sweep_light;
    let pip_material: Option<PathBuf> = if task.use_pip_mask && !task.pip_materials.is_empty() {
        let mut rng = Rng::new(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos() as u64).unwrap_or(1));
        let idx = ((rng.next_f64() * task.pip_materials.len() as f64) as usize).min(task.pip_materials.len() - 1);
        let p = PathBuf::from(&task.pip_materials[idx]);
        if p.is_file() {
            Some(p)
        } else {
            log(req.log, &format!("[直出] 画中画素材不存在：{}（跳过画中画）", p.display()));
            None
        }
    } else {
        None
    };
    let pip_on = pip_material.is_some();
    if !sweep_on && !pip_on && pre_filter.is_none() {
        return Ok(input.to_path_buf());
    }
    let mut inputs: Vec<String> = vec!["-i".into(), input.to_string_lossy().to_string()];
    let limit = if main_dur > 0.0 { Some(format!("{main_dur:.3}")) } else { None };
    let mut next = 1usize;
    let mut idx_mat: Option<usize> = None;
    let mut idx_mask: Option<usize> = None;
    let mut idx_band: Option<usize> = None;
    let mut mat_path: Option<PathBuf> = None;
    let mut mask_path: Option<PathBuf> = None;
    let mut band_path: Option<PathBuf> = None;

    if pip_on {
        let material = pip_material.clone().unwrap();
        let mat_args: Vec<String> = if is_image_file(&material) {
            let mut v = vec!["-loop".into(), "1".into()];
            if let Some(l) = &limit {
                v.push("-t".into());
                v.push(l.clone());
            }
            v
        } else {
            let md = sj_media::probe(&req.ffmpeg.with_file_name("ffprobe.exe"), &material).map(|i| i.duration).unwrap_or(0.0);
            if md <= 0.0 {
                bail!("无法获取背景素材时长，请检查素材文件：{}", material.display());
            }
            let mut v: Vec<String> = Vec::new();
            if md < main_dur - 0.5 {
                v.push("-stream_loop".into());
                v.push("-1".into());
            }
            v
        };
        inputs.extend(mat_args);
        inputs.push("-i".into());
        inputs.push(material.to_string_lossy().to_string());
        idx_mat = Some(next);
        next += 1;

        let alpha = build_pip_alpha_expr(task, width, height).ok_or_else(|| {
            anyhow::anyhow!(if height > width {
                "未设置竖版视频的蒙版区域"
            } else {
                "未设置横版视频的蒙版区域"
            })
        })?;
        let mp = req.work.join("pip_alpha_mask.png");
        let geq = format!("format=rgb24,geq=r='{alpha}':g='{alpha}':b='{alpha}'");
        let a: Vec<String> = vec![
            "-hide_banner".into(), "-loglevel".into(), "error".into(), "-y".into(),
            "-f".into(), "lavfi".into(), "-i".into(), format!("color=c=white:s={width}x{height}"),
            "-vf".into(), geq, "-frames:v".into(), "1".into(), mp.to_string_lossy().to_string(),
        ];
        run_ff(req.ffmpeg, None, &a, "生成画中画蒙版").await?;
        let mut v = vec!["-loop".into(), "1".into()];
        if let Some(l) = &limit {
            v.push("-t".into());
            v.push(l.clone());
        }
        v.push("-i".into());
        v.push(mp.to_string_lossy().to_string());
        inputs.extend(v);
        idx_mask = Some(next);
        next += 1;
        mask_path = Some(mp);
        mat_path = Some(material);
    }
    if sweep_on {
        let mut rng = Rng::new(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos() as u64).unwrap_or(3));
        let _ = &mut rng;
        let c = (std::f64::consts::PI / 4.0).cos();
        let t_val = task.sweep_transparency as f64;
        let intensity = (100.0 - t_val) * 2.55;
        let mut w = width.min(height) as f64 * (task.sweep_width as f64 / 100.0);
        if w < 1.0 {
            w = 1.0;
        }
        let center = c * (width as f64 + height as f64) / 2.0;
        let geq = format!(
            "format=rgba,geq=r='255':g='255':b='255':a='{intensity:.2}*exp(-pow(({c:.7}*(X+Y)-{center:.2})/{w:.2},2))'"
        );
        let bp = req.work.join("sweep_band.png");
        let a: Vec<String> = vec![
            "-hide_banner".into(), "-loglevel".into(), "error".into(), "-y".into(),
            "-f".into(), "lavfi".into(), "-i".into(), format!("color=c=white@0.0:s={width}x{height}"),
            "-vf".into(), geq, "-frames:v".into(), "1".into(), bp.to_string_lossy().to_string(),
        ];
        run_ff(req.ffmpeg, None, &a, "生成扫光光带").await?;
        let mut v = vec!["-loop".into(), "1".into()];
        if let Some(l) = &limit {
            v.push("-t".into());
            v.push(l.clone());
        }
        v.push("-i".into());
        v.push(bp.to_string_lossy().to_string());
        inputs.extend(v);
        idx_band = Some(next);
        band_path = Some(bp);
    }

    let mut filters: Vec<String> = Vec::new();
    let mut cur = "0:v".to_string();
    if let Some(pf) = pre_filter {
        if !pf.trim().is_empty() {
            filters.push(format!("[0:v]{pf}[pre]"));
            cur = "pre".into();
        }
    }
    if let (Some(im), Some(mp)) = (idx_mat, &mat_path) {
        let _ = mp;
        let op = task.pip_mask_opacity as f64 / 100.0;
        filters.push(format!(
            "[{im}:v]scale={width}:{height},format=rgb24,colorchannelmixer=rr={op:.3}:gg={op:.3}:bb={op:.3}[bg]"
        ));
        filters.push(format!("[{cur}]format=rgba[fg0]"));
        let im_mask = idx_mask.unwrap_or(im + 1);
        filters.push(format!("[fg0][{im_mask}:v]alphamerge[fg]"));
        filters.push("[bg][fg]overlay=0:0:shortest=1:format=auto[pip]".into());
        cur = "pip".into();
    }
    if let Some(ib) = idx_band {
        let speed = if task.sweep_speed < 0.05 { 0.05 } else { task.sweep_speed as f64 };
        let period = 6.0 / speed;
        let amp = (width as f64 + height as f64) / 4.0;
        filters.push(format!(
            "[{cur}][{ib}:v]overlay=x='{amp:.2}*sin(2*PI*t/{period:.3})':y='{amp:.2}*sin(2*PI*t/{period:.3})':shortest=1:format=auto[sweep]"
        ));
        cur = "sweep".into();
    }
    filters.push(format!("[{cur}]format=yuv420p[vout]"));
    let fc = filters.join(";");
    let out = req.work.join(format!("{out_name}.mp4"));
    let br = req.bitrate_k.max(500);
    let mut a: Vec<String> = vec!["-hide_banner".into(), "-loglevel".into(), "error".into(), "-y".into(), "@@HW@@".into()];
    a.extend(inputs);
    a.extend(["-filter_complex".into(), fc, "-map".into(), "[vout]".into(), "-map".into(), "0:a?".into()]);
    a.extend([
        "@@CODEC@@".into(),
        "-pix_fmt".into(), "yuv420p".into(), "-c:a".into(), "copy".into(), "-movflags".into(), "+faststart".into(),
    ]);
    if let Some(l) = &limit {
        a.push("-t".into());
        a.push(l.clone());
    }
    a.push("-y".into());
    a.push(out.to_string_lossy().to_string());
    let _ = (mask_path, band_path);
    run_ff_enc(req.ffmpeg, None, &a, None, Some(br), true, "扫光/画中画").await?;
    Ok(out)
}

// ---------------------------------------------------------------- 成片 ASR 字幕 + ASS

#[derive(Debug, Clone)]
pub struct SubLine {
    pub text: String,
    pub start: f64,
    pub end: f64,
}

async fn recognize_full_audio(req: &DirectReq<'_>, concat_out: &Path) -> Result<Vec<SubLine>> {
    // 原版 RecognizeFullAudioAsync：`SubtitleService.RecognizeAsync(concatOut, …)` —— 跟随字幕配置，
    // 火山 ASR 可用时走火山，否则本机 Whisper / SenseVoice（不再固定本机）
    let acfg = crate::asr_rec::AsrCfg {
        subtitle_source: req.subtitle_source,
        zimu_api_key: req.zimu_api_key,
        zimu_resource_id: req.zimu_resource_id,
        upload_key: req.upload_key,
        local_url: req.asr_url,
        engine: req.asr_engine,
    };
    log(req.log, &format!("成片音轨再识别：{}", crate::asr_rec::describe(req.subtitle_source, req.zimu_api_key, req.asr_engine)));
    let subwork = req.work.join("subasr");
    let (segs, engine) = crate::asr_rec::recognize_file(req.ffmpeg, concat_out, &acfg, &subwork)
        .await
        .context("成片字幕识别不可用")?;
    log(req.log, &format!("成片音轨再识别完成：{} 段（{engine}）", segs.len()));
    if segs.is_empty() {
        bail!("识别字幕结果为空");
    }
    let mut lines: Vec<SubLine> = Vec::new();
    for it in &segs {
        let text = it.text.trim().to_string();
        if text.is_empty() {
            continue;
        }
        let start = it.start;
        let end = it.end;
        let sents = split_sentences(&text);
        if sents.is_empty() {
            continue;
        }
        let mut line_dur = end - start;
        if line_dur < 0.02 {
            line_dur = 0.02;
        }
        let total_len: usize = sents.iter().map(|s| s.chars().count().max(1)).sum::<usize>().max(1);
        let mut cursor = start;
        for s in sents {
            let seg_dur = line_dur * (s.chars().count().max(1) as f64 / total_len as f64);
            let mut seg_end = cursor + seg_dur;
            if seg_end > end {
                seg_end = end;
            }
            if seg_end <= cursor {
                seg_end = end;
            }
            lines.push(SubLine { text: s, start: cursor, end: seg_end });
            cursor = seg_end;
        }
    }
    if lines.is_empty() {
        bail!("识别字幕结果为空");
    }
    Ok(lines)
}

/// 原版 `BuildHuaziPos`：花字四角轮换 + 居中（idx%5）
fn build_huazi_pos(width: u32, height: u32, idx: usize) -> String {
    let mx = ((width as f64 * 0.06) as i32).max(24);
    let my = ((height as f64 * 0.06) as i32).max(24);
    let (w, h) = (width as i32, height as i32);
    match idx % 5 {
        0 => format!("\\an7\\pos({mx},{my})"),
        1 => format!("\\an1\\pos({mx},{})", h - my),
        2 => format!("\\an5\\pos({},{})", w / 2, h / 2),
        3 => format!("\\an9\\pos({},{my})", w - mx),
        _ => format!("\\an3\\pos({},{})", w - mx, h - my),
    }
}

/// 原版 `ChooseHuaziPosIndex`：取 `posEndTime<=cursor` 的下标随机；全被占用时取最早结束的那个
fn choose_huazi_pos_index(pos_end: &[f64; 5], cursor: f64, rng: &mut Rng) -> usize {
    let free: Vec<usize> = (0..5).filter(|&i| pos_end[i] <= cursor).collect();
    if !free.is_empty() {
        let k = ((rng.next_f64() * free.len() as f64).floor() as usize).min(free.len() - 1);
        return free[k];
    }
    let mut idx = 0usize;
    for j in 1..5 {
        if pos_end[j] < pos_end[idx] {
            idx = j;
        }
    }
    idx
}

/// 原版 `BuildSegAss`：字幕行 + 弹出花字行（`huazi` 为 LLM 匹配结果 `{text, sta}`）。
/// 返回 `(full.ass, huaziTimes)`，`huaziTimes` 是每条花字的弹出时刻（秒），烧录时用于给花字音效 `adelay`。
#[allow(clippy::too_many_arguments)]
pub fn build_seg_ass(
    work: &Path,
    lines: &[SubLine],
    task: &TaskSettings,
    keywords: &[String],
    huazi: &[HuaziItem],
    width: u32,
    height: u32,
    rng: &mut Rng,
) -> Result<(PathBuf, Vec<f64>)> {
    let font_name = resolve_font(&task.sub_font_name);
    let font_size = task.sub_font_size.max(1) as i32;
    let kw_font_name = resolve_font(&task.kw_font_name);
    let kw_font_size = task.kw_font_size.max(1) as i32;
    let use_keyword = task.use_keyword && !keywords.is_empty();

    // 字幕位置：若开启了遮挡区域，字幕居中放到遮挡区域内（原版 HasRegion 分支）。
    // 设定里的遮挡区域是在 1920x1080 设计画布上填的，输出可能是竖版/其他尺寸，必须按实际宽高等比映射，
    // 否则竖版成片的 \pos 会落到画面右侧外面（字幕只剩半截）。
    let mut pos_prefix = String::new();
    if task.mask_original && task.mask_region_w > 0 && task.mask_region_h > 0 {
        let sx = width as f64 / 1920.0;
        let sy = height as f64 / 1080.0;
        let cx = ((task.mask_region_x as f64 + task.mask_region_w as f64 / 2.0) * sx).round() as i32;
        let cy = ((task.mask_region_y as f64 + task.mask_region_h as f64 / 2.0) * sy).round() as i32;
        pos_prefix = format!("{{\\an5\\pos({cx},{cy})}}");
    }

    let lines_ref: Vec<SubLine> = if lines.is_empty() {
        vec![SubLine { text: String::new(), start: 0.0, end: 0.0 }]
    } else {
        lines.to_vec()
    };
    let mut max_len = 1usize;
    for l in &lines_ref {
        let mut sents = split_sentences(&l.text);
        if sents.is_empty() {
            sents.push(l.text.clone());
        }
        for s in &sents {
            max_len = max_len.max(s.chars().count());
        }
    }
    let mut sb = String::new();
    sb.push_str("[Script Info]\n");
    sb.push_str("ScriptType: v4.00+\n");
    sb.push_str(&format!("PlayResX: {width}\n"));
    sb.push_str(&format!("PlayResY: {height}\n"));
    sb.push_str("ScaledBorderAndShadow: yes\n");
    sb.push_str("WrapStyle: 0\n\n");
    sb.push_str("[V4+ Styles]\n");
    sb.push_str("Format: Name, Fontname, Fontsize, PrimaryColour, SecondaryColour, OutlineColour, BackColour, Bold, Italic, Underline, StrikeOut, ScaleX, ScaleY, Spacing, Angle, BorderStyle, Outline, Shadow, Alignment, MarginL, MarginR, MarginV, Encoding\n");
    let max_len_f = max_len.max(1) as f64;
    let min_size = ((height as f64 / 10.0).min(width as f64 / (max_len_f * 1.1)).floor() as i32).max(40);
    let size = font_size.max(min_size);
    let margin_v = 24.max(height as i32 / 12);
    let sub_color = to_ass_color(&task.sub_text_color);
    let sub_border = to_ass_color(&task.sub_border_color);
    sb.push_str(&format!(
        "Style: Default,{font_name},{size},{sub_color},&H00FFFFFF,{sub_border},&H00000000,0,0,0,0,100,100,0,0,1,2,0,2,40,40,{margin_v},1\n"
    ));
    let kw_color = to_ass_color(&task.kw_text_color);
    let kw_border = to_ass_color(&task.kw_border_color);
    let kw_size = kw_font_size.max(min_size);
    sb.push_str(&format!(
        "Style: Keyword,{kw_font_name},{kw_size},{kw_color},&H00FFFFFF,{kw_border},&H00000000,0,0,0,0,100,100,0,0,1,2,0,2,40,40,{margin_v},1\n"
    ));
    sb.push_str(&format!(
        "Style: Huazi1,{font_name},{},&H0000FFFF,&H00FFFFFF,&H00000000,&H00000000,1,0,0,0,100,100,0,0,1,3,0,5,40,40,{margin_v},1\n",
        size * 2
    ));
    sb.push_str(&format!(
        "Style: Huazi2,{font_name},{},&H0000FFFF,&H00FFFFFF,&H00000000,&H00000000,1,0,0,0,100,100,0,0,1,3,0,5,40,40,{margin_v},1\n",
        (size as f64 * 2.6) as i32
    ));
    sb.push_str(&format!(
        "Style: Huazi3,{font_name},{},&H0000FFFF,&H00FFFFFF,&H00000000,&H00000000,1,0,0,0,100,100,0,0,1,3,0,5,40,40,{margin_v},1\n",
        (size as f64 * 3.2) as i32
    ));
    sb.push_str("\n[Events]\n");
    sb.push_str("Format: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text\n");
    let use_huazi = task.use_huazi && !huazi.is_empty();
    let mut pos_end = [0f64; 5];
    let mut huazi_used: std::collections::HashSet<usize> = std::collections::HashSet::new();
    let mut huazi_times: Vec<f64> = Vec::new();
    for l in &lines_ref {
        let mut sents = split_sentences(&l.text);
        if sents.is_empty() {
            sents.push(l.text.clone());
        }
        let mut line_dur = l.end - l.start;
        if line_dur < 0.02 {
            line_dur = 0.02;
        }
        let total_len: usize = sents.iter().map(|s| s.chars().count().max(1)).sum::<usize>().max(1);
        let mut cursor = l.start;
        for s in &sents {
            if s.is_empty() {
                continue;
            }
            let styled = if use_keyword { apply_keyword_style(s, keywords) } else { s.clone() };
            let seg_dur = line_dur * (s.chars().count().max(1) as f64 / total_len as f64);
            let mut seg_end = cursor + seg_dur;
            if seg_end > l.end {
                seg_end = l.end;
            }
            if seg_end <= cursor {
                seg_end = l.end;
            }
            sb.push_str(&format!(
                "Dialogue: 0,{},{},Default,,0,0,0,,{}{}\n",
                to_ass_time(cursor),
                to_ass_time(seg_end),
                pos_prefix,
                escape_ass_text(&styled)
            ));
            // 原版 L3668-3709：子句包含花字文本 → 在子句按字比例的起点弹出（同句多花字依次匹配、全片不重复用）
            if use_huazi {
                for (hi, h) in huazi.iter().enumerate() {
                    if huazi_used.contains(&hi) {
                        continue;
                    }
                    let hz = h.text.trim();
                    if hz.is_empty() {
                        continue;
                    }
                    let Some(bp) = s.find(hz) else { continue };
                    huazi_used.insert(hi);
                    let slen = s.chars().count().max(1);
                    let idx = s[..bp].chars().count();
                    let mut h_start = cursor;
                    if idx > 0 {
                        h_start = cursor + seg_dur * idx as f64 / slen as f64;
                    }
                    let mut h_end = seg_end;
                    if h_end - h_start < 0.5 {
                        h_end = l.end.min(h_start + 0.5);
                    }
                    if h_end <= h_start {
                        h_end = l.end;
                    }
                    let pi = choose_huazi_pos_index(&pos_end, h_start, rng);
                    let hlen = hz.chars().count().max(1);
                    let fs = (((width as f64 * 0.85) / hlen as f64) as i32).min(size * 2).max(36);
                    let tag = format!(
                        "{{{}\\fs{}\\fscx0\\fscy0\\t(0,15,1,\\fscx120\\fscy120)\\t(15,25,1,\\fscx100\\fscy100)}}",
                        build_huazi_pos(width, height, pi),
                        fs
                    );
                    sb.push_str(&format!(
                        "Dialogue: 0,{},{},Huazi1,,0,0,0,,{}{}\n",
                        to_ass_time(h_start),
                        to_ass_time(h_end),
                        tag,
                        escape_ass_text(hz)
                    ));
                    pos_end[pi] = h_end;
                    huazi_times.push(h_start);
                }
            }
            cursor = seg_end;
        }
    }
    let p = work.join("full.ass");
    std::fs::write(&p, sb).context("写入直出字幕 full.ass 失败")?;
    Ok((p, huazi_times))
}

// ---------------------------------------------------------------- 烧录 + 混音

/// 原版 `BuildFontsDirArg`：资源包 `Font` 目录 → `:fontsdir='C\:/…/Font'`（无目录时为空）
fn fonts_dir_arg(dir: Option<&Path>) -> String {
    let Some(d) = dir else { return String::new() };
    if !d.is_dir() {
        return String::new();
    }
    let s = d.to_string_lossy().replace('\\', "/").replace(':', "\\:");
    format!(":fontsdir='{s}'")
}

/// 原版 `BurnSubtitleAndFinalizeAsync`：ass 烧录 + 配音 ×voice_volume + 花字音效（模板 mp3
/// `volume=1.5`，按 `huaziTimes` 逐条 `adelay={ms}|{ms}` 并入 amix）+ BGM 循环。
async fn burn_and_mix(
    req: &DirectReq<'_>,
    concat_out: &Path,
    ass_name: &str,
    huazi_times: &[f64],
) -> Result<PathBuf> {
    let final_file = req.work.join("final_subtitled.mp4");
    let has_huazi = req
        .huazi_sfx
        .map(|p| p.is_file())
        .unwrap_or(false)
        && !huazi_times.is_empty();
    let has_bgm = req.bgm.map(|b| b.is_file()).unwrap_or(false);
    let mut args: Vec<String> = vec!["-hide_banner".into(), "-loglevel".into(), "error".into(), "-y".into(), "@@HW@@".into()];
    args.extend(["-i".into(), concat_out.to_string_lossy().to_string()]);
    if has_huazi {
        args.extend(["-i".into(), req.huazi_sfx.unwrap().to_string_lossy().to_string()]);
    }
    if has_bgm {
        args.extend(["-stream_loop".into(), "-1".into(), "-i".into(), req.bgm.unwrap().to_string_lossy().to_string()]);
    }
    let fonts = fonts_dir_arg(req.fonts_dir);
    let mut filters: Vec<String> = vec![format!("[0:v]ass=filename='{ass_name}'{fonts}[vout]")];
    let voice_vol = format!("{:.2}", req.task.voice_volume);
    let bgm_vol = format!("{:.2}", req.task.bgm_volume);
    filters.push(format!(
        "[0:a]aresample=44100,aformat=sample_fmts=fltp:channel_layouts=stereo,volume={voice_vol}[a0]"
    ));
    let mut mix = vec!["a0".to_string()];
    let mut input_idx = 1;
    if has_huazi {
        let n = huazi_times.len();
        let split_out: String = (0..n).map(|i| format!("[hz{i}]")).collect();
        filters.push(format!(
            "[{input_idx}:a]aresample=44100,aformat=sample_fmts=fltp:channel_layouts=stereo,volume=1.5,asplit={n}{split_out}"
        ));
        for (i, t) in huazi_times.iter().enumerate() {
            let ms = ((t * 1000.0).round() as i64).max(0);
            filters.push(format!("[hz{i}]adelay={ms}|{ms}[hzd{i}]"));
            mix.push(format!("hzd{i}"));
        }
        input_idx += 1;
    }
    if has_bgm {
        filters.push(format!(
            "[{input_idx}:a]aresample=44100,aformat=sample_fmts=fltp:channel_layouts=stereo,volume={bgm_vol}[aBgm]"
        ));
        mix.push("aBgm".into());
    }
    let _ = &mut input_idx;
    let amix_in: String = mix.iter().map(|l| format!("[{l}]")).collect();
    filters.push(format!(
        "{amix_in}amix=inputs={}:duration=first:dropout_transition=0,aresample=44100[aout]",
        mix.len()
    ));
    args.push("-filter_complex".into());
    args.push(filters.join(";"));
    args.extend(["-map".into(), "[vout]".into(), "-map".into(), "[aout]".into()]);
    args.extend([
        "@@CODEC@@".into(),
        "-pix_fmt".into(), "yuv420p".into(),
        "-c:a".into(), "aac".into(), "-b:a".into(), "192k".into(), "-ar".into(), "44100".into(), "-ac".into(), "2".into(),
        "-movflags".into(), "+faststart".into(),
        final_file.to_string_lossy().to_string(),
    ]);
    run_ff_enc(req.ffmpeg, Some(req.work), &args, Some(16), None, true, "烧录字幕与混音").await?;
    Ok(final_file)
}

// ---------------------------------------------------------------- 入口

/// 跑完整条直出版管线，返回工作目录里的成片 `final_subtitled.mp4`
pub async fn render(req: &DirectReq<'_>) -> Result<PathBuf> {
    let task = req.task;
    if req.items.is_empty() {
        bail!("直出版：没有可渲染的片段");
    }
    // 1) 遮挡原字幕
    let mut source: PathBuf = req.input.to_path_buf();
    if task.mask_original {
        let f = build_subtitle_mask_filter(task);
        if f.is_empty() {
            log(req.log, "[直出] 已勾选遮挡原字幕，但未设置遮挡区域（MaskRegionX/Y/W/H 均为 0），跳过遮挡");
        } else {
            log(req.log, &format!("[直出] 遮挡原字幕：{f}"));
            source = mask_original(req, &f).await?;
        }
    }
    // 1b) Logo 多形状遮罩（原版 MaskOriginalVideoAsync 之后串联 MaskLogoVideoAsync）
    if task.logo_mask && !task.logo_shapes.is_empty() {
        log(req.log, &format!("[直出] Logo 遮罩：{} 个形状", task.logo_shapes.len()));
        match mask_logo(req, &source).await {
            Ok(p) => source = p,
            Err(e) => return Err(e).context("Logo 遮罩失败"),
        }
    } else if task.logo_mask {
        log(req.log, "[直出] 已勾选 Logo 遮罩，但未设置形状（LogoShapes 为空），跳过");
    }
    // 2) 分组：连续非解说段合并为原声段
    let mut groups: Vec<Vec<usize>> = Vec::new();
    for (i, it) in req.items.iter().enumerate() {
        if it.end - it.sta <= 0.05 {
            continue;
        }
        let is_orig = it.kind != "narration";
        let last_orig = groups
            .last()
            .map(|g| req.items[g[0]].kind != "narration")
            .unwrap_or(false);
        if is_orig && last_orig {
            groups.last_mut().unwrap().push(i);
        } else {
            groups.push(vec![i]);
        }
    }
    if groups.is_empty() {
        bail!("没有可渲染的片段");
    }
    let seed0 = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0x1234_5678);
    let mut rng = Rng::new(seed0);
    let total = groups.len();
    for (g, group) in groups.iter().enumerate() {
        let first = &req.items[group[0]];
        log(req.log, &format!("[直出] 渲染 {}/{} ...", g + 1, total));
        if first.kind != "narration" {
            let run: Vec<DirectItem> = group.iter().map(|&i| req.items[i].clone()).collect();
            render_original_run(req, &source, &run, g, &mut rng).await?;
        } else {
            render_segment(req, &source, first, g, &mut rng).await?;
        }
    }
    // 3) 合并分段
    let mut list = String::new();
    for g in 0..groups.len() {
        list.push_str(&format!("file 'seg_{g:04}.mp4'\n"));
    }
    let concat_txt = req.work.join("concat.txt");
    std::fs::write(&concat_txt, list).context("写 concat.txt 失败")?;
    let concat_out = req.work.join("concat.mp4");
    let a: Vec<String> = vec![
        "-hide_banner".into(), "-loglevel".into(), "error".into(), "-y".into(),
        "-f".into(), "concat".into(), "-safe".into(), "0".into(), "-i".into(), "concat.txt".into(),
        "-c:v".into(), "copy".into(), "-c:a".into(), "aac".into(), "-b:a".into(), "192k".into(),
        "-ar".into(), "44100".into(), "-ac".into(), "2".into(),
        concat_out.to_string_lossy().to_string(),
    ];
    run_ff(req.ffmpeg, Some(req.work), &a, "合并分段").await?;
    let main_dur = sj_media::probe(&req.ffmpeg.with_file_name("ffprobe.exe"), &concat_out)
        .map(|i| i.duration)
        .unwrap_or(0.0);
    // 4) 扫光 + 画中画
    let after_fx = if task.use_sweep_light || task.use_pip_mask {
        let p = apply_sweep_pip(req, &concat_out, main_dur, None, "concat_sweep_pip").await?;
        if p != concat_out {
            log(req.log, "[直出] 已叠加扫光/画中画");
        }
        p
    } else {
        concat_out.clone()
    };
    // 5) 成片音轨再识别字幕
    log(req.log, "[直出] 正在本地识别成片字幕 ...");
    let lines = recognize_full_audio(req, &after_fx).await?;
    log(req.log, &format!("[直出] 成片字幕 {} 句", lines.len()));
    // 6) ASS（字幕 + 弹出花字）
    let huazi: &[HuaziItem] = if task.use_huazi { req.huazi } else { &[] };
    let (ass, huazi_times) = build_seg_ass(req.work, &lines, task, req.keywords, huazi, req.width, req.height, &mut rng)?;
    let ass_name = ass.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| "full.ass".into());
    // 7) 烧录 + 混音（含花字音效）
    let fin = burn_and_mix(req, &after_fx, &ass_name, &huazi_times).await?;
    Ok(fin)
}

/// 原版批量直出「不修改文案」分支 `RenderVideoNoRewriteAsync`：
/// 不识别/不改写/不去重/不遮挡/不加字幕，只做 `fps` 归一 + 扫光 + 画中画，音频直拷。
/// `main_dur` 为源视频时长（原版 `Tools.GetVideoDuration(task.VideoPath)`）。
pub async fn render_no_rewrite(req: &DirectReq<'_>, main_dur: f64) -> Result<PathBuf> {
    let pre = format!("fps={:.3}", req.fps);
    let out = apply_sweep_pip(req, req.input, main_dur, Some(&pre), "no_rewrite_out").await?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn split_and_colors() {
        assert_eq!(split_sentences("第一句，第二句！"), vec!["第一句".to_string(), "第二句".to_string()]);
        assert_eq!(to_ass_color("#FFD400"), "&H0000D4FF");
        assert_eq!(to_ass_time(65.5), "0:01:05.50");
    }

    #[test]
    fn keyword_style_orders_longest_first() {
        // 原版 ApplyKeywordStyle 按长度降序逐个 Replace（L3843-3852）：
        // 先包 "买面包"，再对结果里的 "面包" 二次包——这是原版既有行为，逐字对齐。
        let kw = vec!["面包".to_string(), "买面包".to_string()];
        let s = apply_keyword_style("代买面包时", &kw);
        assert_eq!(s, "代{\\rKeyword}买{\\rKeyword}面包{\\rDefault}{\\rDefault}时");
        // 不重叠时只包一次
        assert_eq!(apply_keyword_style("买面包时", &["买面包".to_string()]), "{\\rKeyword}买面包{\\rDefault}时");
    }

    #[test]
    fn mask_filter_black_and_blur() {
        let mut t = TaskSettings::default();
        t.mask_original = true;
        t.mask_region_x = 10;
        t.mask_region_y = 20;
        t.mask_region_w = 300;
        t.mask_region_h = 100;
        t.mask_blur = false;
        assert_eq!(build_subtitle_mask_filter(&t), "drawbox=x=10:y=20:w=300:h=100:color=black:t=fill");
        t.mask_blur = true;
        let f = build_subtitle_mask_filter(&t);
        assert!(f.contains("boxblur=50:2:25:2"));
    }

    #[test]
    fn dedup_filters_none_when_off() {
        let mut t = TaskSettings::default();
        t.use_dedup = false;
        let mut rng = Rng::new(7);
        assert!(build_dedup_filters(&t, 1920, 1080, &mut rng).is_empty());
        t.use_dedup = true;
        let f = build_dedup_filters(&t, 1920, 1080, &mut rng);
        assert!(f.contains("scale="));
        assert!(f.contains("hflip"));
    }
}
// ---------------------------------------------------------------- 批量页「测试扫光 / 测试画中画」预览

/// 原版批量页 `TestSweepBtn_Click` / `TestPipMaskBtn_Click`：对源视频前 `dur` 秒按当前设置
/// （kind = "sweep" 只开扫光；kind = "pip" 只开画中画）先 `fps` 归一，再扫光/画中画，按源码率编码。
/// 返回预览 mp4（`work/fx_preview.mp4`）。
pub async fn preview_sweep_pip(
    ffmpeg: &Path,
    input: &Path,
    task: &TaskSettings,
    kind: &str,
    work: &Path,
    dur: f64,
) -> Result<PathBuf> {
    std::fs::create_dir_all(work).ok();
    let ffprobe = ffmpeg.with_file_name(if cfg!(windows) { "ffprobe.exe" } else { "ffprobe" });
    let info = sj_media::probe(&ffprobe, input).context("探测测试视频失败")?;
    let dur = if dur > 0.0 { dur } else { 5.0 };
    let dur = dur.min(info.duration.max(0.5));
    let bitrate_k = ((info.size_bytes as f64 * 8.0) / info.duration.max(0.1) / 1000.0).round().max(500.0) as u32;
    let mut t = task.clone();
    if kind == "sweep" {
        t.use_sweep_light = true;
        t.use_pip_mask = false;
    } else {
        t.use_pip_mask = true;
        t.use_sweep_light = false;
    }
    let fps = if info.fps > 0.0 { info.fps } else { 30.0 };
    let noop = |_: &str| {};
    let req = DirectReq {
        input,
        items: &[],
        width: info.width,
        height: info.height,
        fps,
        has_audio: info.has_audio,
        bitrate_k,
        task: &t,
        keywords: &[],
        huazi: &[],
        huazi_sfx: None,
        fonts_dir: None,
        bgm: None,
        work,
        ffmpeg,
        asr_url: "",
        asr_engine: "sensevoice",
        subtitle_source: "local",
        zimu_api_key: "",
        zimu_resource_id: "",
        upload_key: "",
        log: &noop,
    };
    let pre = format!("fps={fps:.3}");
    apply_sweep_pip(&req, input, dur, Some(&pre), "fx_preview").await
}
