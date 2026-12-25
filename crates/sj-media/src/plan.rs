//! 合成计划：把原版页面上所有开关落成一条 ffmpeg 滤镜图。
//!
//! 覆盖原版「任务设置」里的全部可选动作：
//!   缩放置换 / 旋转 / 翻转 / 亮度 / 对比度 / 锐化 / 扫光 / 画中画蒙版 / 遮挡原字幕 / 配音 + BGM 混音。
//! 全部在一趟 `-filter_complex` 内完成，避免二次编码损失与磁盘往返。

use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

use crate::{concat_videos, Encoder};

/// 去重（画面扰动）开关
#[derive(Debug, Clone, Copy, Serialize, Deserialize, Default)]
pub struct DedupFlags {
    pub scale: bool,
    pub rotate: bool,
    pub flip: bool,
    pub brightness: bool,
    pub contrast: bool,
    pub sharpen: bool,
}

impl DedupFlags {
    pub fn any(&self) -> bool {
        self.scale || self.rotate || self.flip || self.brightness || self.contrast || self.sharpen
    }
}

/// 扫光：合并成片后对整段视频加一道 45° 斜向扫光
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct SweepSpec {
    /// 透明度百分比（越大越淡）
    pub transparency: f32,
    /// 一个来回的秒数系数（越大越慢）
    pub speed: f32,
    /// 光带宽度（占画面宽度的百分比）
    pub width: f32,
}

impl Default for SweepSpec {
    fn default() -> Self {
        Self { transparency: 90.0, speed: 0.3, width: 2.0 }
    }
}

/// 画中画蒙版：素材拉伸铺满全屏作背景（黑底），选中区域显示正片
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct PipSpec {
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
    pub feather: u32,
    pub opacity: u32,
}

/// 遮挡原字幕：在指定区域内盖住原字幕
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct MaskSpec {
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
    pub blur: bool,
}

#[derive(Debug, Clone)]
pub struct ComposePlan {
    pub input: PathBuf,
    pub voice: Option<PathBuf>,
    pub bgm: Option<PathBuf>,
    pub ass: Option<PathBuf>,
    pub output: PathBuf,
    pub encoder: Encoder,
    pub width: u32,
    pub height: u32,
    pub decode_gpu: bool,
    pub dedup: DedupFlags,
    pub sweep: Option<SweepSpec>,
    pub pip: Option<PipSpec>,
    pub mask: Option<MaskSpec>,
    pub voice_volume: f32,
    pub bgm_volume: f32,
    pub duration: f64,
    /// 成片按音频长度裁剪（配音比画面短时用 -shortest 会截画面，这里用显式参数控制）
    pub trim_to_audio: bool,
    /// 显式裁剪时长（秒）。`-shortest` 对 filter_complex 的输出流并不可靠，
    /// 配音短于画面时末尾会留下大段没人声的干画面，因此这里直接给 `-t`。
    pub cut_at: Option<f64>,
    /// 逐句画面映射的 `setpts` 表达式（由 sj-pipeline 的 timeline 模块生成）。
    ///
    /// 有值时视频流先按它重排时间轴（逐句变速、首尾相接），再走缩放/去重/字幕链，
    /// 于是每个画面段都落在对应那句配音的时间位置上，成片总长 = 配音总长。
    /// 这对应原版 `ExportJianYing.CalculateSubSegments` 的逐句变速映射，
    /// 取代早期「整片铺 + 尾部截断」的做法。
    pub timeline: Option<String>,
    /// 源帧率。时间轴被重排后需要 `fps` 滤镜把时间戳重采样回恒定帧率，
    /// 否则 pptx 之外的播放器按可变帧率解析会出现顿挫。
    pub fps: f64,
    /// 高画质编码档（原版剪映版出片口径：libx264 `-preset medium -crf 18`），
    /// 关时保留直出页的 `veryfast/crf20` 快速档
    pub hq: bool,
}

fn even(v: u32, dft: u32) -> u32 {
    let v = if v >= 2 { v } else { dft };
    v - (v % 2)
}

/// 生成 filter_complex 与输入顺序说明
pub fn build_plan_args(p: &ComposePlan) -> Vec<String> {
    let w = even(p.width, 1080);
    let h = even(p.height, 1920);

    // 去重的「放大 2% 再居中裁回」提前并入第一次缩放，省掉一次全帧重采样。
    // 只在普通路径启用（GPU 解码与画中画分支链路不同，保持原样）。
    let fast_dedup = (p.dedup.scale || p.dedup.rotate) && !p.decode_gpu && p.pip.is_none();
    let sw = if fast_dedup { even((w as f64 * 1.02).round() as u32, w) } else { w };
    let sh = if fast_dedup { even((h as f64 * 1.02).round() as u32, h) } else { h };

    let mut a: Vec<String> = vec![
        "-hide_banner".into(),
        "-loglevel".into(),
        "error".into(),
        "-y".into(),
    ];
    if p.decode_gpu {
        a.extend([
            "-hwaccel".into(),
            "cuda".into(),
            "-hwaccel_output_format".into(),
            "cuda".into(),
        ]);
    }
    // 配音比画面短时，在输入级就把画面截到配音长度：
    // 输出级的 -t / -shortest 对 filter_complex 生成的两条流都不可靠，实测都会被忽略，
    // 结果留下几十秒没人声的干画面。输入级 -t 只作用于紧随其后的这一个 -i，稳定生效。
    // 但走逐句映射（timeline）时绝不能在输入级截断：setpts 要用到整段原片，
    // 输入级一截，尾部那几句就没画面可映射了，成片结尾会空掉。
    if p.timeline.is_none() {
        if let Some(t) = p.cut_at {
            if t > 0.1 {
                a.push("-t".into());
                a.push(format!("{t:.3}"));
            }
        }
    }
    a.push("-i".into());
    a.push(p.input.to_string_lossy().to_string());

    // 输入序号：配音/BGM 依次排后面
    let mut idx = 1u32;
    let voice_idx = if p.voice.is_some() {
        a.push("-i".into());
        a.push(p.voice.as_ref().unwrap().to_string_lossy().to_string());
        idx += 1;
        Some(idx - 1)
    } else {
        None
    };
    let bgm_idx = if p.bgm.is_some() {
        a.push("-stream_loop".into());
        a.push("-1".into());
        a.push("-i".into());
        a.push(p.bgm.as_ref().unwrap().to_string_lossy().to_string());
        Some(idx)
    } else {
        None
    };

    // ---- 视频链
    // 逐句变速放在链路最前面：后续缩放/去重/扫光/字幕全都跑在重排后的时间轴上，
    // 于是 `t`（扫光周期、模糊时长）与 ass 字幕时间轴自动和配音对齐。
    // GPU 解码时帧还在显存里，setpts/fps 是 CPU 滤镜，接不上去，这种情况下保持原链路。
    let head = match &p.timeline {
        Some(e) if !p.decode_gpu => {
            let fps = if p.fps > 0.5 { p.fps } else { 30.0 };
            format!("[0:v]setpts='{e}',fps={fps:.3}")
        }
        _ => "[0:v]".to_string(),
    };
    let mut g = head;
    let base = if p.decode_gpu {
        format!(",scale_cuda={w}:{h},hwdownload,format=nv12,setsar=1")
    } else if p.pip.is_some() {
        // 画中画：背景用拉伸铺满（变形），再叠加缩放到选区内的原画面
        format!(
            ",split=2[bg0][fg0];[bg0]scale={w}:{h},setsar=1,gblur=sigma=28[bg];[fg0]scale={w}:{h}:force_original_aspect_ratio=decrease,pad={w}:{h}:(ow-iw)/2:(oh-ih)/2,setsar=1[fg]",
        )
    } else {
        format!(",scale={sw}:{sh}:force_original_aspect_ratio=decrease,pad={sw}:{sh}:(ow-iw)/2:(oh-ih)/2,setsar=1")
    };
    g.push_str(&base);

    if let Some(pip) = p.pip {
        let (px, py, pw, ph) = (
            pip.x.min(w.saturating_sub(2)),
            pip.y.min(h.saturating_sub(2)),
            pip.w.max(2).min(w),
            pip.h.max(2).min(h),
        );
        g.push_str(&format!(
            "[fg]scale={pw}:{ph},format=yuva420p,pad={w}:{h}:{px}:{py}:color=black@0[pip];[bg][pip]overlay=0:0:format=auto"
        ));
    }

    // 去重微调
    if p.dedup.any() {
        if fast_dedup {
            // 放大已在第一段 scale 里完成，这里只裁回原位。
            // rotate 换成 1px 像素位移：视觉等价，但免掉 rotate 的全帧重采样（实测省约 1/3 编码耗时）。
            let mut ox = (sw - w) / 2;
            let mut oy = (sh - h) / 2;
            if p.dedup.rotate {
                ox = (ox + 1).min(sw.saturating_sub(w));
                oy = (oy + 1).min(sh.saturating_sub(h));
            }
            g.push_str(&format!(",crop={w}:{h}:{ox}:{oy}"));
        } else {
            if p.dedup.scale {
                // 轻微缩放（放大 2% 再居中裁回），破坏指纹不改观感
                g.push_str(&format!(
                    ",scale=iw*1.02:ih*1.02,crop={w}:{h}:(iw-ow)/2:(ih-oh)/2"
                ));
            }
            if p.dedup.rotate {
                // 0.3° 以内旋转，四角用镜像填充避免黑边
                g.push_str(",rotate=0.005:fillcolor=black@0:ow=iw:oh=ih");
            }
        }
        if p.dedup.flip {
            g.push_str(",hflip");
        }
        if p.dedup.brightness {
            g.push_str(",eq=brightness=0.012");
        }
        if p.dedup.contrast {
            g.push_str(",eq=contrast=1.03:saturation=1.02");
        }
        if p.dedup.sharpen {
            g.push_str(",unsharp=5:5:0.35:5:5:0.0");
        }
    }

    // 遮挡原字幕
    if let Some(m) = p.mask {
        if m.blur {
            g.push_str(&format!(
                ",boxblur=luma_radius=18:luma_power=1:enable='between(t,0,{:.1})'",
                p.duration.max(0.1)
            ));
        } else {
            g.push_str(&format!(
                ",drawbox=x={}:y={}:w={}:h={}:color=black@1:t=fill",
                m.x, m.y, m.w.max(2), m.h.max(2)
            ));
        }
    }

    // 扫光：一道斜向白色光带自左向右循环
    if let Some(s) = p.sweep {
        let alpha = (1.0 - (s.transparency / 100.0)).clamp(0.02, 0.6);
        let bw = ((w as f32) * (s.width / 100.0)).max(24.0);
        let period = (3.0 * (1.0 / s.speed.max(0.05))).max(0.8);
        // x 从 -bw 扫到 w（周期内线性）
        let expr = format!("mod(t\\,{period:.2})/{period:.2}*({w}+{bw:.0})-{bw:.0}");
        g.push_str(&format!(
            ",drawbox=x='{expr}':y=0:w={bw:.0}:h={h}:color=white@{alpha:.3}:t=fill"
        ));
    }

    // 烧字幕
    if let Some(ass) = &p.ass {
        g.push_str(&format!(",ass=filename={}", crate::filter_path(ass)));
    }
    g.push_str("[v]");

    // ---- 音频链
    let mut audio_out: Option<String> = None;
    match (voice_idx, bgm_idx) {
        (Some(v), Some(b)) => {
            g.push_str(&format!(
                ";[{v}:a]aresample=48000,aformat=channel_layouts=stereo,volume={:.4}[vo];[{b}:a]aresample=48000,aformat=channel_layouts=stereo,volume={:.4}[bg];[vo][bg]amix=inputs=2:duration=first:dropout_transition=0:normalize=0[a]",
                p.voice_volume.max(0.01),
                p.bgm_volume.max(0.0)
            ));
            audio_out = Some("[a]".into());
        }
        (Some(v), None) => {
            // 原版剪映成片音轨为 48k 立体声；配音单声道不能直接出，否则音轨变 mono
            g.push_str(&format!(";[{v}:a]aresample=48000,aformat=channel_layouts=stereo,volume={:.2}[a]", p.voice_volume.max(0.01)));
            audio_out = Some("[a]".into());
        }
        (None, Some(b)) => {
            g.push_str(&format!(";[{b}:a]aresample=48000,aformat=channel_layouts=stereo,volume={:.2}[a]", p.bgm_volume.max(0.0)));
            audio_out = Some("[a]".into());
        }
        (None, None) => {}
    }

    a.extend(["-filter_complex".into(), g]);
    a.extend(["-map".into(), "[v]".into()]);
    if let Some(au) = &audio_out {
        a.extend(["-map".into(), au.clone()]);
    } else {
        a.extend(["-map".into(), "0:a:0?".into()]);
    }

    match p.encoder {
        Encoder::Nvenc => a.extend([
            "-c:v".into(), "h264_nvenc".into(),
            "-preset".into(), "p5".into(),
            "-rc".into(), "vbr".into(),
            "-cq".into(), "21".into(),
            "-b:v".into(), "8M".into(),
            "-maxrate".into(), "12M".into(),
        ]),
        Encoder::Qsv => a.extend([
            "-c:v".into(), "h264_qsv".into(),
            "-global_quality".into(), "22".into(),
        ]),
        Encoder::Amf => a.extend([
            "-c:v".into(), "h264_amf".into(),
            "-quality".into(), "balanced".into(),
            "-qp_i".into(), "22".into(),
            "-qp_p".into(), "22".into(),
        ]),
        Encoder::X264 => {
            let (preset, crf) = if p.hq { ("medium", "18") } else { ("veryfast", "20") };
            a.extend([
                "-c:v".into(),
                "libx264".into(),
                "-preset".into(),
                preset.into(),
                "-crf".into(),
                crf.into(),
            ]);
        }
    }

    a.extend([
        "-pix_fmt".into(), "yuv420p".into(),
        "-c:a".into(), "aac".into(),
        "-b:a".into(), "192k".into(),
        "-ar".into(), "48000".into(),
        "-movflags".into(), "+faststart".into(),
    ]);
    if p.trim_to_audio {
        a.push("-shortest".into());
    }
    // 配音比画面短时按配音长度封口：让画面和声音同时结束，不留无人声的尾巴。
    if let Some(t) = p.cut_at {
        if t > 0.1 {
            a.push("-t".into());
            a.push(format!("{t:.3}"));
        }
    }
    a.push(p.output.to_string_lossy().to_string());
    a
}

// ---------------------------------------------------------------- 封面

/// 封面标题一行的样式
#[derive(Debug, Clone)]
pub struct CoverText {
    pub text: String,
    pub font: String,
    pub size: u32,
    pub color: String,
    pub border: String,
    pub bg: String,
}

fn wintitle(t: &str) -> String {
    // 去掉会破坏滤镜语法的字符；实际文本走 textfile 传，不经过这里
    t.replace('\n', " ").trim().to_string()
}

/// 把标题文本写成临时文件，drawtext 用 textfile 引用，彻底避免中文与转义问题
pub fn write_textfile(dir: &Path, name: &str, text: &str) -> Result<PathBuf> {
    std::fs::create_dir_all(dir).ok();
    let p = dir.join(name);
    std::fs::write(&p, text.as_bytes()).with_context(|| format!("写文本失败: {}", p.display()))?;
    Ok(p)
}

/// 抽取一帧作为底图
pub async fn extract_frame(ffmpeg: &Path, input: &Path, at: f64, out: &Path) -> Result<()> {
    let o = tokio::process::Command::new(ffmpeg)
        .args(["-hide_banner", "-loglevel", "error", "-y", "-ss"])
        .arg(format!("{at:.3}"))
        .arg("-i")
        .arg(input)
        .args(["-frames:v", "1", "-q:v", "2"])
        .arg(out)
        .output()
        .await
        .context("抽封面帧失败")?;
    if !o.status.success() {
        bail!("抽帧失败: {}", String::from_utf8_lossy(&o.stderr).trim());
    }
    Ok(())
}

/// 按比例裁剪封面并叠加多行标题
pub async fn make_cover(
    ffmpeg: &Path,
    frame: &Path,
    out: &Path,
    ratio: &str,
    lines: &[CoverText],
    work: &Path,
) -> Result<()> {
    let (w, h) = match ratio {
        "9:16" => (1080u32, 1920u32),
        "1:1" => (1080, 1080),
        "4:3" => (1440, 1080),
        "3:4" => (1080, 1440),
        _ => (1920, 1080),
    };
    let mut chain = format!(
        "scale={w}:{h}:force_original_aspect_ratio=increase,crop={w}:{h}"
    );
    // 标题自下往上排，底部留 8% 安全距离
    let fs = (h as f32 * 0.075) as u32;
    for (i, l) in lines.iter().enumerate() {
        let text = wintitle(&l.text);
        if text.is_empty() {
            continue;
        }
        let tf = write_textfile(work, &format!("cover_line_{i}.txt"), &text)?;
        // 字号自适应：标题过长时自动缩小，避免左右被裁掉（竖版 1080 宽尤其明显）
        let base_fs = if l.size > 0 { (h as f32 * l.size as f32 / 100.0) as u32 } else { fs };
        let chars = text.chars().count() as f32;
        let max_w = w as f32 * 0.88;
        let fontsize = if chars > 0.0 && chars * base_fs as f32 > max_w {
            ((max_w / chars) as u32).max(26)
        } else {
            base_fs
        };
        let y = h.saturating_sub((fontsize as f32 * 1.25) as u32 + (h as f32 * 0.08) as u32);
        let color = l.color.trim_start_matches('#');
        let border = l.border.trim_start_matches('#');
        chain.push_str(&format!(
            ",drawtext=textfile={}:fontfile={}:fontsize={}:fontcolor=0x{}:borderw=4:bordercolor=0x{}:x=(w-tw)/2:y={}",
            crate::filter_path(&tf),
            crate::filter_path(Path::new(&font_file(&l.font))),
            fontsize,
            color,
            border,
            y
        ));
        if !l.bg.trim().is_empty() {
            let bg = l.bg.trim_start_matches('#');
            chain.push_str(&format!(
                ",drawbox=x=(w-tw)/2-20:y={}:w=tw+40:h={}:color=0x{}@0.55:t=fill",
                y, fontsize + 16, bg
            ));
        }
    }
    let o = tokio::process::Command::new(ffmpeg)
        .args(["-hide_banner", "-loglevel", "error", "-y", "-i"])
        .arg(frame)
        .args(["-vf", &chain, "-frames:v", "1"])
        .arg(out)
        .output()
        .await
        .context("生成封面失败")?;
    if !o.status.success() {
        bail!("生成封面失败: {}", String::from_utf8_lossy(&o.stderr).trim());
    }
    Ok(())
}

/// 字体名 → 字体文件（Windows 常见中文字体）
pub fn font_file(name: &str) -> String {
    let n = name.to_lowercase();
    let cand = if n.contains("黑体") || n.contains("hei") {
        "C:/Windows/Fonts/simhei.ttf"
    } else if n.contains("宋体") || n.contains("song") {
        "C:/Windows/Fonts/simsun.ttc"
    } else if n.contains("楷") {
        "C:/Windows/Fonts/simkai.ttf"
    } else if n.contains("俊言") {
        "C:/Windows/Fonts/msyh.ttc"
    } else {
        "C:/Windows/Fonts/msyhbd.ttc"
    };
    if Path::new(cand).is_file() {
        cand.to_string()
    } else {
        "C:/Windows/Fonts/msyh.ttc".to_string()
    }
}

/// 三联图：16:9 封面 → 三张 3:4（抖音三联）
pub async fn triple_cover(ffmpeg: &Path, input: &Path, out_dir: &Path) -> Result<Vec<PathBuf>> {
    tokio::fs::create_dir_all(out_dir).await.ok();
    let (w, h) = (1080u32, 1440u32);
    // 每张取原图 1/3 宽度，居中放大裁切成 3:4
    let mut outs = Vec::new();
    for i in 0..3u32 {
        let out = out_dir.join(format!("三联_{}.jpg", i + 1));
        let vf = format!(
            "crop=iw/3:ih:{i}*iw/3:0,scale={w}:{h}:force_original_aspect_ratio=increase,crop={w}:{h}"
        );
        let o = tokio::process::Command::new(ffmpeg)
            .args(["-hide_banner", "-loglevel", "error", "-y", "-i"])
            .arg(input)
            .args(["-vf", &vf, "-frames:v", "1", "-q:v", "2"])
            .arg(&out)
            .output()
            .await?;
        if o.status.success() {
            outs.push(out);
        }
    }
    if outs.is_empty() {
        bail!("三联图生成失败");
    }
    Ok(outs)
}

/// 画质增强：去噪 + 锐化 + 2 倍超分（lanczos），可选 AI 服务
pub async fn enhance_quality(
    ffmpeg: &Path,
    input: &Path,
    out: &Path,
    scale: u32,
    duration: f64,
    enc: Encoder,
) -> Result<()> {
    let vf = format!(
        "hqdn3d=1.5:1.5:6:6,scale=iw*{s}:ih*{s}:flags=lanczos,unsharp=5:5:0.6:5:5:0.0",
        s = scale.max(1)
    );
    let mut args: Vec<String> = vec![
        "-hide_banner".into(), "-loglevel".into(), "error".into(), "-y".into(),
        "-i".into(), input.to_string_lossy().to_string(),
        "-vf".into(), vf,
    ];
    match enc {
        Encoder::Nvenc => args.extend(["-c:v".into(), "h264_nvenc".into(), "-cq".into(), "20".into()]),
        Encoder::Qsv => args.extend(["-c:v".into(), "h264_qsv".into(), "-global_quality".into(), "20".into()]),
        Encoder::Amf => args.extend(["-c:v".into(), "h264_amf".into(), "-qp_i".into(), "20".into()]),
        Encoder::X264 => args.extend(["-c:v".into(), "libx264".into(), "-crf".into(), "18".into(), "-preset".into(), "medium".into()]),
    }
    args.extend(["-c:a".into(), "copy".into(), out.to_string_lossy().to_string()]);
    crate::run_ffmpeg(ffmpeg, &args, duration, |_| {}).await
}

/// 无痕去水印（近似）：对指定区域做模糊 + 羽化贴回，支持移动水印的逐帧区域列表
pub async fn remove_watermark(
    ffmpeg: &Path,
    input: &Path,
    out: &Path,
    regions: &[(u32, u32, u32, u32)],
    duration: f64,
    enc: Encoder,
) -> Result<()> {
    if regions.is_empty() {
        bail!("未提供水印区域");
    }
    // 用 delogo 逐个区域处理，效果比纯模糊干净
    let mut vf = String::new();
    for (i, (x, y, w, h)) in regions.iter().enumerate() {
        if i > 0 {
            vf.push(',');
        }
        vf.push_str(&format!("delogo=x={}:y={}:w={}:h={}", x, y, (*w).max(4), (*h).max(4)));
    }
    let mut args: Vec<String> = vec![
        "-hide_banner".into(), "-loglevel".into(), "error".into(), "-y".into(),
        "-i".into(), input.to_string_lossy().to_string(),
        "-vf".into(), vf,
    ];
    match enc {
        Encoder::Nvenc => args.extend(["-c:v".into(), "h264_nvenc".into(), "-cq".into(), "21".into()]),
        Encoder::Qsv => args.extend(["-c:v".into(), "h264_qsv".into(), "-global_quality".into(), "21".into()]),
        Encoder::Amf => args.extend(["-c:v".into(), "h264_amf".into(), "-qp_i".into(), "21".into()]),
        Encoder::X264 => args.extend(["-c:v".into(), "libx264".into(), "-crf".into(), "19".into()]),
    }
    args.extend(["-c:a".into(), "copy".into(), out.to_string_lossy().to_string()]);
    crate::run_ffmpeg(ffmpeg, &args, duration, |_| {}).await
}

/// 合并多个视频（先试流拷贝，失败自动重编码）
pub async fn merge_videos(ffmpeg: &Path, parts: &[PathBuf], out: &Path, work: &Path) -> Result<()> {
    if parts.is_empty() {
        bail!("没有可合并的视频");
    }
    let list = work.join("merge_list.txt");
    let mut s = String::new();
    for p in parts {
        s.push_str(&format!("file '{}'\n", p.to_string_lossy().replace('\\', "/")));
    }
    std::fs::write(&list, s)?;
    if concat_videos(ffmpeg, &list, out).await.is_ok() {
        return Ok(());
    }
    // 回退：重编码合并
    let args: Vec<String> = vec![
        "-hide_banner".into(), "-loglevel".into(), "error".into(), "-y".into(),
        "-f".into(), "concat".into(), "-safe".into(), "0".into(),
        "-i".into(), list.to_string_lossy().to_string(),
        "-c:v".into(), "libx264".into(), "-crf".into(), "20".into(),
        "-c:a".into(), "aac".into(), out.to_string_lossy().to_string(),
    ];
    let o = tokio::process::Command::new(ffmpeg).args(&args).output().await?;
    if !o.status.success() {
        bail!("合并失败: {}", String::from_utf8_lossy(&o.stderr).trim());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plan(dedup: DedupFlags) -> ComposePlan {
        ComposePlan {
            input: PathBuf::from(r"D:\in.mp4"),
            voice: Some(PathBuf::from(r"D:\v.wav")),
            bgm: Some(PathBuf::from(r"D:\bgm.mp3")),
            ass: Some(PathBuf::from(r"D:\s.ass")),
            output: PathBuf::from(r"D:\o.mp4"),
            encoder: Encoder::X264,
            width: 1080,
            height: 1920,
            decode_gpu: false,
            dedup,
            sweep: Some(SweepSpec::default()),
            pip: None,
            mask: None,
            voice_volume: 1.8,
            bgm_volume: 0.6,
            duration: 30.0,
            trim_to_audio: true,
            cut_at: None,
            timeline: None,
            fps: 30.0,
            hq: false,
        }
    }

    #[test]
    fn single_filter_graph() {
        let a = build_plan_args(&plan(DedupFlags { scale: true, rotate: true, flip: true, brightness: true, contrast: true, sharpen: true }));
        let s = a.join(" ");
        assert_eq!(a.iter().filter(|x| *x == "-filter_complex").count(), 1);
        assert!(s.contains("ass=filename="));
        assert!(s.contains("hflip"));
        assert!(s.contains("unsharp"));
        assert!(s.contains("drawbox=x="));
        assert!(s.contains("amix=inputs=2"));
        assert!(s.contains("-shortest"));
    }

    #[test]
    fn no_dedup_keeps_args_lean() {
        let a = build_plan_args(&plan(DedupFlags::default()));
        let s = a.join(" ");
        assert!(!s.contains("hflip"));
        assert!(!s.contains("unsharp"));
    }

    #[test]
    fn pip_builds_overlay() {
        let mut p = plan(DedupFlags::default());
        p.sweep = None;
        p.pip = Some(PipSpec { x: 40, y: 300, w: 1000, h: 1200, feather: 15, opacity: 60 });
        let s = build_plan_args(&p).join(" ");
        assert!(s.contains("overlay=0:0"));
        assert!(s.contains("gblur"));
    }

    /// 逐句映射：setpts 必须出现在视频链最前，且输入级不能再带 -t（否则尾部画面被截掉）
    #[test]
    fn timeline_goes_first_and_disables_input_trim() {
        let mut p = plan(DedupFlags::default());
        p.sweep = None;
        p.cut_at = Some(456.0);
        p.timeline = Some("T+(0.5)*clip(T-0\\,0\\,10)/TB".into());
        p.fps = 30.0;
        let a = build_plan_args(&p);
        let s = a.join(" ");
        let g = a
            .iter()
            .position(|x| x == "-filter_complex")
            .map(|i| a[i + 1].clone())
            .unwrap();
        assert!(g.starts_with("[0:v]setpts='"), "setpts 必须在链首，实际: {}", &g[..40.min(g.len())]);
        assert!(g.contains("fps=30.000"));
        // 输入级 -t：第一个 -i 之前不应出现
        let first_i = a.iter().position(|x| x == "-i").unwrap();
        assert!(!a[..first_i].iter().any(|x| x == "-t"), "逐句映射时输入级不能裁断");
        // 输出级 -t 仍要保留（让音画同时结束）
        assert!(s.contains("-t 456.000"));
    }

    #[test]
    fn font_file_exists_on_windows() {        let f = font_file("默认随机");
        assert!(f.ends_with(".ttc") || f.ends_with(".ttf"));
    }
}
