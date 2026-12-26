//! 两个独立去重页的后端：
//! - 物理去重（原版 `XinRuiSuJianAI.Piliang\DuanjuWuliQuchong.cs`）
//! - 黑科技去重（原版 `XinRuiSuJianAI.Piliang\HeikejiQuchong.cs`，天宫1号内核）
//!
//! 参数默认值、ffmpeg 滤镜链、码率取值、输出命名全部按原版逐条对齐。

use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use sj_media::Encoder;
use std::io::Write;
use std::path::{Path, PathBuf};

use crate::tools_extra::Rng;

// ================================================================ 物理去重

/// 原版 `DuanjuWuliQuchongConfig` 逐字段对齐（含未被使用的 resolution_scale_*）。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct WuliCfg {
    pub use_sweep_light: bool,
    pub use_pip_mask: bool,
    pub use_basic_dedup: bool,
    pub basic_fps: bool,
    pub basic_bitrate: bool,
    pub basic_resolution: bool,
    pub use_speed: bool,
    pub use_zoom: bool,
    pub use_rotate: bool,
    pub use_frame_blend: bool,
    pub use_edge_blur: bool,
    pub use_motion_zoom: bool,

    pub sweep_transparency: f64,
    pub sweep_speed: f64,
    pub sweep_width: f64,

    pub pip_materials: Vec<String>,
    pub pip_feather: f64,
    pub pip_opacity: f64,
    pub pip_mask_x: f64,
    pub pip_mask_y: f64,
    pub pip_mask_w: f64,
    pub pip_mask_h: f64,

    pub fps_min: f64,
    pub fps_max: f64,

    /// 1 = 码率倍率，2 = 固定码率（原版 BitrateMode）
    pub bitrate_mode: u8,
    pub bitrate_mult_min: f64,
    pub bitrate_mult_max: f64,
    pub bitrate_fixed: u32,

    /// 原版保留字段（EncodeFinal 里固定按 1080x1920 放大，未使用该区间）
    pub resolution_scale_min: f64,
    pub resolution_scale_max: f64,

    pub segment_duration: f64,
    pub output_dir: String,

    pub speed_min: f64,
    pub speed_max: f64,
    pub zoom_min: f64,
    pub zoom_max: f64,
    pub rotate_min: f64,
    pub rotate_max: f64,

    pub frame_blend_ratio: f64,
    pub edge_blur_strength: f64,
    pub motion_zoom_strength: f64,
}

impl Default for WuliCfg {
    fn default() -> Self {
        WuliCfg {
            use_sweep_light: true,
            use_pip_mask: false,
            use_basic_dedup: true,
            basic_fps: true,
            basic_bitrate: true,
            basic_resolution: true,
            use_speed: true,
            use_zoom: true,
            use_rotate: true,
            use_frame_blend: true,
            use_edge_blur: true,
            use_motion_zoom: true,
            sweep_transparency: 90.0,
            sweep_speed: 0.3,
            sweep_width: 2.0,
            pip_materials: Vec::new(),
            pip_feather: 15.0,
            pip_opacity: 50.0,
            pip_mask_x: 10.0,
            pip_mask_y: 10.0,
            pip_mask_w: 80.0,
            pip_mask_h: 80.0,
            fps_min: 24.0,
            fps_max: 30.0,
            bitrate_mode: 1,
            bitrate_mult_min: 1.0,
            bitrate_mult_max: 1.3,
            bitrate_fixed: 3000,
            resolution_scale_min: 1.0,
            resolution_scale_max: 1.08,
            segment_duration: 18.0,
            output_dir: String::new(),
            speed_min: 0.95,
            speed_max: 1.1,
            zoom_min: 1.0,
            zoom_max: 1.15,
            rotate_min: -1.5,
            rotate_max: 1.5,
            frame_blend_ratio: 0.03,
            edge_blur_strength: 8.0,
            motion_zoom_strength: 0.05,
        }
    }
}

impl WuliCfg {
    fn cfg_path() -> PathBuf {
        sj_core::data_dir().join("duanju_wuli_quchong_config.json")
    }

    pub fn load() -> Self {
        std::fs::read_to_string(Self::cfg_path())
            .ok()
            .and_then(|s| serde_json::from_str::<WuliCfg>(&s).ok())
            .unwrap_or_default()
    }

    pub fn save(&self) -> Result<()> {
        let p = Self::cfg_path();
        if let Some(d) = p.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        std::fs::write(&p, serde_json::to_string_pretty(self)?)
            .with_context(|| format!("保存物理去重配置失败: {}", p.display()))
    }

    /// AnyDedupEnabled：一个开关都没开时原版直接不处理
    pub fn any_enabled(&self) -> bool {
        self.use_sweep_light
            || self.use_pip_mask
            || (self.use_basic_dedup && (self.basic_fps || self.basic_bitrate || self.basic_resolution))
            || self.use_speed
            || self.use_zoom
            || self.use_rotate
            || self.use_frame_blend
            || self.use_edge_blur
            || self.use_motion_zoom
    }

    /// HasRandomTransforms：需要逐段随机重编码
    pub fn has_random(&self) -> bool {
        self.use_speed
            || self.use_zoom
            || self.use_rotate
            || self.use_frame_blend
            || self.use_motion_zoom
            || (self.use_basic_dedup && self.basic_fps)
    }

    /// HasFinalWork：需要再做一遍全局特效
    pub fn has_final(&self) -> bool {
        self.use_edge_blur
            || self.use_sweep_light
            || self.use_pip_mask
            || (self.use_basic_dedup && self.basic_resolution)
            || (self.use_basic_dedup && self.basic_bitrate)
    }
}

fn make_even(v: f64) -> u32 {
    let n = v.round().max(2.0) as u32;
    (n / 2) * 2
}

/// 输出文件名去重（原版 GetUniquePath：`名_1.mp4`、`名_2.mp4`…）
pub fn unique_path(p: &Path) -> PathBuf {
    if !p.exists() {
        return p.to_path_buf();
    }
    let dir = p.parent().map(|x| x.to_path_buf()).unwrap_or_else(|| PathBuf::from("."));
    let stem = p.file_stem().map(|x| x.to_string_lossy().to_string()).unwrap_or_default();
    let ext = p.extension().map(|x| x.to_string_lossy().to_string()).unwrap_or_else(|| "mp4".into());
    let mut i = 1;
    loop {
        let cand = dir.join(format!("{stem}_{i}.{ext}"));
        if !cand.exists() {
            return cand;
        }
        i += 1;
    }
}

/// 一次物理去重实际用到的参数（回给界面展示）
#[derive(Debug, Clone, Serialize)]
pub struct WuliResult {
    pub output: String,
    pub segments: usize,
    pub speed: f64,
    pub fps: f64,
    pub bitrate_kbps: u32,
    pub width: u32,
    pub height: u32,
    pub effects: Vec<String>,
}

fn encoder_args(enc: Encoder) -> Vec<&'static str> {
    // 原版 Tools.GetEncoderArgs
    match enc {
        Encoder::Nvenc => vec!["h264_nvenc", "-preset", "p1"],
        Encoder::Qsv => vec!["h264_qsv"],
        Encoder::Amf => vec!["h264_amf", "-quality", "speed", "-usage", "transcoding"],
        Encoder::X264 => vec!["libx264", "-preset", "medium"],
    }
}

/// 源文件总码率（kbps），与原版 ProbeBitrate 同口径
fn source_kbps(size_bytes: u64, duration: f64) -> f64 {
    if duration > 0.0 && size_bytes > 0 {
        size_bytes as f64 * 8.0 / duration / 1000.0
    } else {
        0.0
    }
}

/// 原版 BuildSegmentFilter
fn segment_filter(cfg: &WuliCfg, rng: &mut Rng, w: u32, h: u32, fixed_fps: f64, speed: f64) -> Option<String> {
    let mut list: Vec<String> = Vec::new();
    if cfg.use_speed && (speed - 1.0).abs() > 0.005 {
        list.push(format!("setpts=PTS/{speed:.6}"));
    }
    if cfg.use_frame_blend {
        let r = cfg.frame_blend_ratio.clamp(0.01, 0.1);
        let soft = fixed_fps * (1.0 - r);
        list.push(format!("fps={soft:.3},fps={fixed_fps:.3}"));
    } else if cfg.use_speed || (cfg.use_basic_dedup && cfg.basic_fps) {
        list.push(format!("fps={fixed_fps:.3}"));
    }
    if w > 0 && h > 0 && (cfg.use_zoom || cfg.use_motion_zoom) {
        if cfg.use_motion_zoom {
            let s = cfg.motion_zoom_strength.clamp(0.02, 0.15);
            let period = 6.0 + rng.unit() * 6.0;
            let nw = make_even((w as f64 * (1.0 + s)).round().max(w as f64 + 2.0));
            let nh = make_even((h as f64 * (1.0 + s)).round().max(h as f64 + 2.0));
            list.push(format!(
                "scale={nw}:{nh},crop={w}:{h}:'(iw-{w})/2*(1+sin(2*PI*t/{period:.2}))':'(ih-{h})/2*(1+sin(2*PI*t/{period:.2}))'"
            ));
        } else {
            let z = rng.range(cfg.zoom_min.max(1.0), cfg.zoom_max);
            if z > 1.005 {
                list.push(format!("crop='iw/{z:.4}':'ih/{z:.4}',scale={w}:{h}"));
            }
        }
    }
    if cfg.use_rotate && w > 0 && h > 0 {
        let ang = rng.range(cfg.rotate_min, cfg.rotate_max);
        if ang.abs() > 0.001 {
            let rad = ang.abs() * std::f64::consts::PI / 180.0;
            let (cw, sw_) = (rad.cos(), rad.sin());
            let f1 = w as f64 / (w as f64 * cw + h as f64 * sw_);
            let f2 = h as f64 / (h as f64 * cw + w as f64 * sw_);
            let f = f1.max(f2) * 1.02;
            let nw = make_even((w as f64 * f).ceil());
            let nh = make_even((h as f64 * f).ceil());
            let angr = ang * std::f64::consts::PI / 180.0;
            list.push(format!(
                "scale={nw}:{nh},rotate={angr:.6}:fillcolor=black,crop={w}:{h}:(iw-{w})/2:(ih-{h})/2"
            ));
        }
    }
    if list.is_empty() {
        return None;
    }
    list.push("format=yuv420p".into());
    Some(list.join(","))
}

/// 原版 ResolveFixedFps
fn resolve_fixed_fps(cfg: &WuliCfg, rng: &mut Rng, source_fps: f64) -> f64 {
    if cfg.use_basic_dedup && cfg.basic_fps {
        return rng.range(cfg.fps_min, cfg.fps_max);
    }
    if cfg.use_frame_blend {
        return 30.0;
    }
    let a = if source_fps > 0.0 { source_fps } else { 30.0 };
    a.round()
}

/// 原版 ComputeBitrate
fn compute_bitrate(cfg: &WuliCfg, rng: &mut Rng, src_kbps: f64) -> u32 {
    if cfg.bitrate_mode == 2 {
        return cfg.bitrate_fixed;
    }
    if src_kbps > 0.0 {
        let v = src_kbps * rng.range(cfg.bitrate_mult_min, cfg.bitrate_mult_max);
        return v.round().max(1.0) as u32;
    }
    3000
}

/// 原版 OutputBitrate
fn output_bitrate(cfg: &WuliCfg, rng: &mut Rng, src_kbps: f64) -> u32 {
    if cfg.use_basic_dedup && cfg.basic_bitrate {
        return compute_bitrate(cfg, rng, src_kbps);
    }
    if src_kbps > 0.0 {
        return src_kbps.round() as u32;
    }
    4000
}

/// 原版 BuildPipAlphaExpr（画中画蒙版：圆角矩形 + 羽化）
pub fn pip_alpha_expr(cfg: &WuliCfg, width: u32, height: u32) -> Option<String> {
    let x = cfg.pip_mask_x / 100.0 * width as f64;
    let y = cfg.pip_mask_y / 100.0 * height as f64;
    let w = cfg.pip_mask_w / 100.0 * width as f64;
    let h = cfg.pip_mask_h / 100.0 * height as f64;
    if w <= 0.0 || h <= 0.0 {
        return None;
    }
    let cx = x + w / 2.0;
    let cy = y + h / 2.0;
    let hw = w / 2.0;
    let hh = h / 2.0;
    let rmin = hw.min(hh).max(1.0);
    let feather = (cfg.pip_feather / 100.0 * width.min(height) as f64 * 0.5).max(1.0);
    let inner = format!(
        "max(abs((X-{cx:.2})/{hw:.2}),abs((Y-{cy:.2})/{hh:.2}))"
    );
    Some(format!("255*clip(1-({inner}-1)*{rmin:.2}/{feather:.2},0,1)"))
}

fn is_image(path: &Path) -> bool {
    matches!(
        path.extension().and_then(|x| x.to_str()).unwrap_or("").to_lowercase().as_str(),
        "jpg" | "jpeg" | "png" | "bmp" | "webp" | "gif"
    )
}

/// 生成扫光光带（原版 GenerateSweepBandAsync）
async fn gen_sweep_band(ffmpeg: &Path, work: &Path, w: u32, h: u32, cfg: &WuliCfg) -> Result<PathBuf> {
    let band = work.join("sweep_band.png");
    let c = (std::f64::consts::PI / 4.0).cos();
    let intensity = (100.0 - cfg.sweep_transparency) * 2.55;
    let mut bw = w.min(h) as f64 * (cfg.sweep_width / 100.0);
    if bw < 1.0 {
        bw = 1.0;
    }
    let center = c * (w as f64 + h as f64) / 2.0;
    let geq = format!(
        "format=rgba,geq=r='255':g='255':b='255':a='{intensity:.2}*exp(-pow(({c:.7}*(X+Y)-{center:.2})/{bw:.2},2))'"
    );
    let args: Vec<String> = vec![
        "-hide_banner".into(),
        "-loglevel".into(),
        "error".into(),
        "-y".into(),
        "-f".into(),
        "lavfi".into(),
        "-i".into(),
        format!("color=c=white@0.0:s={w}x{h}"),
        "-vf".into(),
        geq,
        "-frames:v".into(),
        "1".into(),
        band.to_string_lossy().to_string(),
    ];
    sj_media::run_ffmpeg(ffmpeg, &args, 0.0, |_| {})
        .await
        .context("生成扫光光带失败")?;
    Ok(band)
}

/// 生成画中画蒙版（原版 EncodeFinal 内联命令）
async fn gen_pip_mask(ffmpeg: &Path, work: &Path, w: u32, h: u32, expr: &str) -> Result<PathBuf> {
    let mask = work.join("pip_mask.png");
    let args: Vec<String> = vec![
        "-hide_banner".into(),
        "-loglevel".into(),
        "error".into(),
        "-y".into(),
        "-f".into(),
        "lavfi".into(),
        "-i".into(),
        format!("color=c=white:s={w}x{h}"),
        "-vf".into(),
        format!("format=rgb24,geq=r='{expr}':g='{expr}':b='{expr}'"),
        "-frames:v".into(),
        "1".into(),
        mask.to_string_lossy().to_string(),
    ];
    sj_media::run_ffmpeg(ffmpeg, &args, 0.0, |_| {})
        .await
        .context("生成画中画蒙版失败")?;
    Ok(mask)
}

/// 单段重编码（原版 EncodeSegmentAsync）
#[allow(clippy::too_many_arguments)]
async fn encode_segment(
    ffmpeg: &Path,
    input: &Path,
    out: &Path,
    start: f64,
    len: f64,
    vf: Option<&str>,
    af: Option<&str>,
    bitrate: u32,
    has_audio: bool,
    enc: Encoder,
) -> Result<()> {
    let mut a: Vec<String> = vec![
        "-hide_banner".into(),
        "-loglevel".into(),
        "error".into(),
        "-y".into(),
        "-ss".into(),
        format!("{start:.3}"),
        "-i".into(),
        input.to_string_lossy().to_string(),
        "-t".into(),
        format!("{len:.3}"),
    ];
    if let Some(v) = vf {
        a.push("-vf".into());
        a.push(v.to_string());
    }
    if let Some(v) = af {
        a.push("-af".into());
        a.push(v.to_string());
    }
    a.push("-c:v".into());
    a.extend(encoder_args(enc).into_iter().map(|s| s.to_string()));
    a.push("-b:v".into());
    a.push(format!("{bitrate}k"));
    a.push("-pix_fmt".into());
    a.push("yuv420p".into());
    if has_audio {
        a.extend(["-c:a".into(), "aac".into(), "-b:a".into(), "128k".into()]);
    } else {
        a.push("-an".into());
    }
    a.extend(["-movflags".into(), "+faststart".into()]);
    a.push(out.to_string_lossy().to_string());
    sj_media::run_ffmpeg(ffmpeg, &a, len, |_| {}).await?;
    Ok(())
}

/// 合并分段（原版 ConcatSegmentsAsync：视频流拷贝、音频重编）
async fn concat_segments(ffmpeg: &Path, segs: &[PathBuf], has_audio: bool, out: &Path, dur: f64) -> Result<()> {
    let list_path = out.with_file_name("concat_list.txt");
    {
        let mut f = std::fs::File::create(&list_path).context("写 concat 列表失败")?;
        for s in segs {
            // 与原版一致：正斜杠、单引号包裹
            let p = s.to_string_lossy().replace('\\', "/");
            writeln!(f, "file '{p}'")?;
        }
    }
    let mut a: Vec<String> = vec![
        "-hide_banner".into(),
        "-loglevel".into(),
        "error".into(),
        "-y".into(),
        "-f".into(),
        "concat".into(),
        "-safe".into(),
        "0".into(),
        "-i".into(),
        list_path.to_string_lossy().to_string(),
        "-c:v".into(),
        "copy".into(),
    ];
    if has_audio {
        a.extend(["-c:a".into(), "aac".into(), "-b:a".into(), "128k".into()]);
    } else {
        a.push("-an".into());
    }
    a.extend(["-movflags".into(), "+faststart".into()]);
    a.push(out.to_string_lossy().to_string());
    sj_media::run_ffmpeg(ffmpeg, &a, dur, |_| {}).await?;
    Ok(())
}

/// 全局特效（原版 EncodeFinalAsync：分辨率统一 / 边缘模糊 / 扫光 / 画中画）
async fn encode_final(
    ffmpeg: &Path,
    input: &Path,
    out: &Path,
    work: &Path,
    cfg: &WuliCfg,
    rng: &mut Rng,
    w: u32,
    h: u32,
    has_audio: bool,
    src_kbps: f64,
    dur: f64,
    enc: Encoder,
) -> Result<(Vec<String>, u32, u32, u32)> {
    let use_res = cfg.use_basic_dedup && cfg.basic_resolution && w > 0 && h > 0 && (w < 1080 || h < 1920);
    let use_blur = cfg.use_edge_blur && w > 0 && h > 0;
    let use_sweep = cfg.use_sweep_light && w > 0 && h > 0;
    let use_pip = cfg.use_pip_mask && w > 0 && h > 0 && !cfg.pip_materials.is_empty();

    let vw = if use_res { make_even(1080.0) } else { make_even(w as f64) };
    let vh = if use_res { make_even(1920.0) } else { make_even(h as f64) };

    let mut variables: Vec<String> = Vec::new();
    if use_res {
        variables.push("分辨率统一 1080x1920".into());
    }
    if use_blur {
        variables.push("边缘模糊".into());
    }
    if use_sweep {
        variables.push("扫光".into());
    }
    if use_pip {
        variables.push("画中画蒙版".into());
    }

    let mut idx = 1usize;
    let band_idx = if use_sweep {
        let i = idx;
        idx += 1;
        Some(i)
    } else {
        None
    };
    let (mat_idx, mask_idx) = if use_pip {
        (Some(idx), Some(idx + 1))
    } else {
        (None, None)
    };

    let band_path = if use_sweep {
        Some(gen_sweep_band(ffmpeg, work, vw, vh, cfg).await?)
    } else {
        None
    };

    let mut material_path: Option<PathBuf> = None;
    let mut mask_path: Option<PathBuf> = None;
    let mut mat_input_args = String::new();
    if use_pip {
        let pick = cfg.pip_materials[rng.next() as usize % cfg.pip_materials.len()].clone();
        let mp = PathBuf::from(&pick);
        let expr = pip_alpha_expr(cfg, vw, vh).ok_or_else(|| anyhow::anyhow!("画中画蒙版区域无效，请检查蒙版参数。"))?;
        mask_path = Some(gen_pip_mask(ffmpeg, work, vw, vh, &expr).await?);
        mat_input_args = if is_image(&mp) { "-loop 1".into() } else { "-stream_loop -1".into() };
        material_path = Some(mp);
    }

    let mut fc = String::new();
    let mut prev = "0:v".to_string();
    if use_res {
        fc.push_str(&format!("[0:v]scale={vw}:{vh}[vres];"));
        prev = "vres".into();
    }
    if use_blur {
        let r = cfg.edge_blur_strength.max(1.0);
        let keep = 0.9;
        let cw = make_even(vw as f64 * keep);
        let ch = make_even(vh as f64 * keep);
        let lw = make_even((vw as f64 / 4.0).round().max(2.0));
        let lh = make_even((vh as f64 / 4.0).round().max(2.0));
        let rb = (r / 4.0).round().max(1.0) as u32;
        fc.push_str(&format!(
            "[{prev}]split[sharp][soft];[soft]scale={lw}:{lh},boxblur={rb}:1,scale={vw}:{vh}[bg];[sharp]crop={cw}:{ch}[fg];[bg][fg]overlay='(W-w)/2':'(H-h)/2'[vblur];"
        ));
        prev = "vblur".into();
    }
    if use_sweep {
        let mut speed = cfg.sweep_speed;
        if speed < 0.05 {
            speed = 0.05;
        }
        let period = 6.0 / speed;
        let amp = (vw as f64 + vh as f64) / 4.0;
        let bi = band_idx.unwrap();
        fc.push_str(&format!(
            "[{prev}][{bi}:v]overlay=x='{amp:.2}*sin(2*PI*t/{period:.3})':y='{amp:.2}*sin(2*PI*t/{period:.3})':shortest=1:format=auto[vsweep];"
        ));
        prev = "vsweep".into();
    }
    if use_pip {
        let op = cfg.pip_opacity / 100.0;
        let mi = mat_idx.unwrap();
        let ki = mask_idx.unwrap();
        fc.push_str(&format!(
            "[{mi}:v]scale={vw}:{vh},format=rgb24,colorchannelmixer=rr={op:.3}:gg={op:.3}:bb={op:.3}[bg];[{prev}]format=rgba[fg0];[fg0][{ki}:v]alphamerge[fg];[bg][fg]overlay=0:0:shortest=1:format=auto[pip];[pip]format=yuv420p[vout]"
        ));
    } else {
        fc.push_str(&format!("[{prev}]format=yuv420p[vout]"));
    }

    let bitrate = output_bitrate(cfg, rng, src_kbps);
    let mut a: Vec<String> = vec![
        "-hide_banner".into(),
        "-loglevel".into(),
        "error".into(),
        "-y".into(),
        "-i".into(),
        input.to_string_lossy().to_string(),
    ];
    if let Some(b) = &band_path {
        a.extend(["-loop".into(), "1".into(), "-i".into(), b.to_string_lossy().to_string()]);
    }
    if let (Some(mat), Some(_mask)) = (&material_path, &mask_path) {
        a.push(mat_input_args.clone());
        a.push("-i".into());
        a.push(mat.to_string_lossy().to_string());
        a.extend(["-loop".into(), "1".into(), "-i".into(), mask_path.as_ref().unwrap().to_string_lossy().to_string()]);
    }
    a.extend(["-filter_complex".into(), fc]);
    a.extend([
        "-map".into(),
        "[vout]".into(),
        "-map".into(),
        "0:a?".into(),
        "-c:v".into(),
    ]);
    a.extend(encoder_args(enc).into_iter().map(|s| s.to_string()));
    a.extend(["-b:v".into(), format!("{bitrate}k"), "-pix_fmt".into(), "yuv420p".into()]);
    if has_audio {
        a.extend(["-c:a".into(), "copy".into()]);
    } else {
        a.push("-an".into());
    }
    a.extend(["-movflags".into(), "+faststart".into()]);
    a.push(out.to_string_lossy().to_string());
    sj_media::run_ffmpeg(ffmpeg, &a, dur, |_| {})
        .await
        .context("全局特效合成失败")?;
    Ok((variables, vw, vh, bitrate))
}

/// 物理去重主流程（原版 ProcessOneFileAsync）
pub async fn wuli_process(
    ffmpeg: &Path,
    ffprobe: &Path,
    input: &Path,
    out_dir: &Path,
    cfg: &WuliCfg,
    enc: Encoder,
    seed: u64,
) -> Result<WuliResult> {
    if !input.is_file() {
        bail!("文件不存在: {}", input.display());
    }
    if !cfg.any_enabled() {
        bail!("请至少开启一项去重处理");
    }
    let info = sj_media::probe(ffprobe, input)?;
    let mut rng = Rng::new(seed ^ 0x9E37_79B9);
    let stem = input.file_stem().map(|x| x.to_string_lossy().to_string()).unwrap_or_else(|| "视频".into());
    std::fs::create_dir_all(out_dir).ok();
    let out = unique_path(&out_dir.join(format!("{stem}_物理去重.mp4")));
    let src_kbps = source_kbps(info.size_bytes, info.duration);

    let work = sj_core::work_dir().join(format!("wuli-{}-{}", sj_core::timestamp(), seed % 100000));
    let _ = std::fs::create_dir_all(&work);

    let random = cfg.has_random();
    let final_work = cfg.has_final();
    let mut current = input.to_path_buf();
    let mut seg_count = 0usize;
    let mut speed_used = 1.0;
    let mut fps_used = info.fps;

    if random {
        let duration = if info.duration > 0.0 { info.duration } else { 0.0 };
        if duration <= 0.0 {
            bail!("无法获取视频时长。");
        }
        let fixed_fps = resolve_fixed_fps(cfg, &mut rng, info.fps);
        fps_used = fixed_fps;
        let seg_dur = if cfg.segment_duration > 0.0 { cfg.segment_duration } else { 18.0 };
        let count = ((duration / seg_dur).ceil() as usize).max(1);
        let bitrate = if src_kbps > 0.0 { src_kbps.round() as u32 } else { 4000 };
        let mut segs: Vec<PathBuf> = Vec::new();
        for i in 0..count {
            let start = i as f64 * seg_dur;
            let len = seg_dur.min(duration - start);
            if len <= 0.1 {
                break;
            }
            let speed = if cfg.use_speed {
                let s = rng.range(cfg.speed_min, cfg.speed_max);
                speed_used = s;
                s
            } else {
                1.0
            };
            let vf = segment_filter(cfg, &mut rng, info.width, info.height, fixed_fps, speed);
            let af = if info.has_audio && cfg.use_speed && (speed - 1.0).abs() > 0.005 {
                Some(format!("atempo={speed:.6}"))
            } else {
                None
            };
            let seg_out = work.join(format!("seg_{i:03}.mp4"));
            encode_segment(
                ffmpeg,
                input,
                &seg_out,
                start,
                len,
                vf.as_deref(),
                af.as_deref(),
                bitrate,
                info.has_audio,
                enc,
            )
            .await?;
            segs.push(seg_out);
        }
        if segs.is_empty() {
            bail!("未能切分出任何片段。");
        }
        seg_count = segs.len();
        if segs.len() == 1 {
            current = segs[0].clone();
        } else {
            let merged = work.join("merged.mp4");
            concat_segments(ffmpeg, &segs, info.has_audio, &merged, duration).await?;
            current = merged;
        }
    }

    let mut effects: Vec<String> = Vec::new();
    let mut out_w = info.width;
    let mut out_h = info.height;
    let mut out_bitrate = if src_kbps > 0.0 { src_kbps.round() as u32 } else { 4000 };
    if final_work {
        let (vars, w, h, br) = encode_final(
            ffmpeg,
            &current,
            &work.join("final.mp4"),
            &work,
            cfg,
            &mut rng,
            info.width,
            info.height,
            info.has_audio,
            src_kbps,
            info.duration,
            enc,
        )
        .await?;
        effects = vars;
        out_w = w;
        out_h = h;
        out_bitrate = br;
        current = work.join("final.mp4");
    }

    if current == input {
        std::fs::copy(input, &out).with_context(|| format!("复制输出失败: {}", out.display()))?;
    } else {
        std::fs::rename(&current, &out).or_else(|_| {
            std::fs::copy(&current, &out)?;
            std::fs::remove_file(&current)
        })?;
    }
    let _ = std::fs::remove_dir_all(&work);

    Ok(WuliResult {
        output: out.to_string_lossy().to_string(),
        segments: seg_count,
        speed: speed_used,
        fps: fps_used,
        bitrate_kbps: out_bitrate,
        width: out_w,
        height: out_h,
        effects,
    })
}

// ================================================================ 黑科技去重

/// 原版 `HeikejiQuchong.BuildFFmpegArgs`（天宫1号内核固定参数）
pub fn heikeji_encode_args(input: &Path, out: &Path) -> Vec<String> {
    vec![
        "-hide_banner".into(),
        "-loglevel".into(),
        "error".into(),
        "-y".into(),
        "-i".into(),
        input.to_string_lossy().to_string(),
        "-map".into(),
        "0:v:0".into(),
        "-c:v".into(),
        "libx264".into(),
        "-preset".into(),
        "ultrafast".into(),
        "-b:v".into(),
        "8000k".into(),
        "-maxrate".into(),
        "10000k".into(),
        "-bufsize".into(),
        "20000k".into(),
        "-g".into(),
        "9999".into(),
        "-keyint_min".into(),
        "1".into(),
        "-sc_threshold".into(),
        "0".into(),
        "-x264-params".into(),
        "nal_hrd=vbr:ref=6".into(),
        "-profile:v".into(),
        "baseline".into(),
        "-level".into(),
        "5.0".into(),
        "-r".into(),
        "30".into(),
        "-vf".into(),
        "vflip,scale=1080:1922,setsar=1:1".into(),
        "-pix_fmt".into(),
        "yuv420p".into(),
        "-map".into(),
        "0:a:0?".into(),
        "-c:a".into(),
        "aac".into(),
        "-b:a".into(),
        "192k".into(),
        "-ar".into(),
        "44100".into(),
        "-ac".into(),
        "2".into(),
        "-movie_timescale".into(),
        "44100".into(),
        "-video_track_timescale".into(),
        "15360".into(),
        "-metadata:s:v:0".into(),
        "handler_name=VideoHandler".into(),
        "-metadata:s:a:0".into(),
        "handler_name=SoundHandler".into(),
        "-fflags".into(),
        "+bitexact".into(),
        "-flags:v".into(),
        "+bitexact".into(),
        "-flags:a".into(),
        "+bitexact".into(),
        "-movflags".into(),
        "+faststart".into(),
        out.to_string_lossy().to_string(),
    ]
}

/// 原版 `HeikejiQuchong.BuildRemuxArgs`
pub fn heikeji_remux_args(input: &Path, out: &Path) -> Vec<String> {
    vec![
        "-hide_banner".into(),
        "-loglevel".into(),
        "error".into(),
        "-y".into(),
        "-i".into(),
        input.to_string_lossy().to_string(),
        "-c".into(),
        "copy".into(),
        "-movflags".into(),
        "+faststart".into(),
        out.to_string_lossy().to_string(),
    ]
}

fn read_u32_be(data: &[u8], off: usize) -> Option<u32> {
    if off + 4 > data.len() {
        return None;
    }
    Some(((data[off] as u32) << 24) | ((data[off + 1] as u32) << 16) | ((data[off + 2] as u32) << 8) | data[off + 3] as u32)
}

fn match_type(data: &[u8], off: usize, t: &[u8; 4]) -> bool {
    off + 4 <= data.len() && &data[off..off + 4] == t
}

fn find_box(data: &[u8], start: usize, end: usize, t: &[u8; 4]) -> Option<usize> {
    let mut i = start;
    while i + 8 <= end && i + 8 <= data.len() {
        let size = read_u32_be(data, i)? as usize;
        if size < 8 || i + size > end || i + size > data.len() {
            return None;
        }
        if match_type(data, i + 4, t) {
            return Some(i);
        }
        i += size;
    }
    None
}

fn is_video_trak(data: &[u8], start: usize, end: usize) -> bool {
    let Some(mdia) = find_box(data, start, end, b"mdia") else { return false };
    let mdia_end = (mdia + read_u32_be(data, mdia).unwrap_or(0) as usize).min(data.len());
    let Some(hdlr) = find_box(data, mdia + 8, mdia_end, b"hdlr") else { return false };
    match_type(data, hdlr + 16, b"vide")
}

/// 原版 `PatchDisplayMatrixVerticalFlip`：把视频轨 tkhd 的 matrix.d 写成 -1（0xFFFF0000），
/// 画面像素已 vflip，靠显示矩阵再翻回来，播放正常但对指纹工具是翻转后的像素。
/// 返回被改写的绝对偏移。
pub fn patch_matrix_vertical_flip(data: &mut [u8]) -> Option<usize> {
    let moov = find_box(data, 0, data.len(), b"moov")?;
    let moov_end = (moov + read_u32_be(data, moov)? as usize).min(data.len());
    let mut i = moov + 8;
    while i + 8 <= moov_end {
        let size = read_u32_be(data, i)? as usize;
        if size < 8 || i + size > moov_end {
            break;
        }
        let end = i + size;
        if match_type(data, i + 4, b"trak") {
            if let Some(tkhd) = find_box(data, i + 8, end, b"tkhd") {
                if is_video_trak(data, i + 8, end) {
                    let ver = *data.get(tkhd + 8)?;
                    let off = tkhd + 64 + if ver == 1 { 12 } else { 0 };
                    if off + 4 <= data.len() {
                        data[off] = 0xFF;
                        data[off + 1] = 0xFF;
                        data[off + 2] = 0x00;
                        data[off + 3] = 0x00;
                        return Some(off);
                    }
                }
                break;
            }
        }
        i = end;
    }
    None
}

fn patch_file_vertical_flip(path: &Path) -> Result<()> {
    let mut data = std::fs::read(path).with_context(|| format!("读取失败: {}", path.display()))?;
    if patch_matrix_vertical_flip(&mut data).is_some() {
        std::fs::write(path, &data)?;
    }
    Ok(())
}

/// 黑科技去重主流程（原版 StartProcessBtn_Click 单文件分支）
pub async fn heikeji_process(ffmpeg: &Path, ffprobe: &Path, input: &Path, out_dir: &Path) -> Result<PathBuf> {
    if !input.is_file() {
        bail!("文件不存在: {}", input.display());
    }
    let info = sj_media::probe(ffprobe, input)?;
    let stem = input.file_stem().map(|x| x.to_string_lossy().to_string()).unwrap_or_else(|| "视频".into());
    std::fs::create_dir_all(out_dir).ok();
    let out = unique_path(&out_dir.join(format!("{stem}_去重.mp4")));
    let work = sj_core::work_dir().join(format!("heikeji-{}", sj_core::timestamp()));
    let _ = std::fs::create_dir_all(&work);
    let pre = work.join("pre_encoded.mp4");

    let res = async {
        sj_media::run_ffmpeg(ffmpeg, &heikeji_encode_args(input, &pre), info.duration, |_| {})
            .await
            .context("去重处理失败")?;
        sj_media::run_ffmpeg(ffmpeg, &heikeji_remux_args(&pre, &out), 0.0, |_| {})
            .await
            .context("封装失败")?;
        patch_file_vertical_flip(&out)?;
        Ok::<(), anyhow::Error>(())
    }
    .await;
    let _ = std::fs::remove_dir_all(&work);
    res?;
    Ok(out)
}

// ================================================================ 单测

#[cfg(test)]
mod tests {
    use super::*;

    fn boxed(t: &[u8; 4], payload: &[u8]) -> Vec<u8> {
        let mut v = Vec::new();
        let size = (payload.len() + 8) as u32;
        v.extend_from_slice(&size.to_be_bytes());
        v.extend_from_slice(t);
        v.extend_from_slice(payload);
        v
    }

    #[test]
    fn wuli_defaults_match_original_config() {
        let c = WuliCfg::default();
        assert!(c.use_sweep_light && c.use_basic_dedup && c.basic_fps && c.basic_bitrate && c.basic_resolution);
        assert!(c.use_speed && c.use_zoom && c.use_rotate && c.use_frame_blend && c.use_edge_blur && c.use_motion_zoom);
        assert!(!c.use_pip_mask);
        assert_eq!(c.sweep_transparency, 90.0);
        assert_eq!(c.sweep_speed, 0.3);
        assert_eq!(c.sweep_width, 2.0);
        assert_eq!(c.pip_feather, 15.0);
        assert_eq!(c.pip_opacity, 50.0);
        assert_eq!((c.fps_min, c.fps_max), (24.0, 30.0));
        assert_eq!((c.bitrate_mode, c.bitrate_fixed), (1, 3000));
        assert_eq!((c.bitrate_mult_min, c.bitrate_mult_max), (1.0, 1.3));
        assert_eq!(c.segment_duration, 18.0);
        assert_eq!((c.speed_min, c.speed_max), (0.95, 1.1));
        assert_eq!((c.zoom_min, c.zoom_max), (1.0, 1.15));
        assert_eq!((c.rotate_min, c.rotate_max), (-1.5, 1.5));
        assert_eq!(c.frame_blend_ratio, 0.03);
        assert_eq!(c.edge_blur_strength, 8.0);
        assert_eq!(c.motion_zoom_strength, 0.05);
        // 默认全开 → 同时需要逐段随机与全局特效
        assert!(c.any_enabled() && c.has_random() && c.has_final());
    }

    #[test]
    fn segment_filter_matches_original_shape() {
        let mut c = WuliCfg::default();
        c.use_motion_zoom = true;
        c.use_frame_blend = true;
        let mut rng = Rng::new(11);
        let f = segment_filter(&c, &mut rng, 1080, 1920, 27.0, 1.03).expect("应生成滤镜");
        assert!(f.contains("setpts=PTS/1.030000"), "{f}");
        assert!(f.contains("fps=26.190,fps=27.000"), "{f}");
        assert!(f.contains("scale=") && f.contains("crop=1080:1920"), "{f}");
        assert!(f.ends_with("format=yuv420p"), "{f}");
        // 旋转关闭后不再出现 rotate
        c.use_rotate = false;
        let f2 = segment_filter(&c, &mut rng, 1080, 1920, 27.0, 1.0).unwrap();
        assert!(!f2.contains("rotate="), "{f2}");
    }

    #[test]
    fn pip_alpha_expr_rejects_zero_area() {
        let mut c = WuliCfg::default();
        c.pip_mask_w = 0.0;
        assert!(pip_alpha_expr(&c, 1080, 1920).is_none());
        c.pip_mask_w = 80.0;
        let e = pip_alpha_expr(&c, 1080, 1920).unwrap();
        assert!(e.starts_with("255*clip(1-("), "{e}");
    }

    #[test]
    fn heikeji_args_keep_original_fixed_params() {
        let a = heikeji_encode_args(Path::new("C:/in.mp4"), Path::new("C:/out.mp4"));
        let s = a.join(" ");
        for k in [
            "-preset ultrafast",
            "-b:v 8000k",
            "-maxrate 10000k",
            "-bufsize 20000k",
            "-g 9999",
            "-keyint_min 1",
            "-sc_threshold 0",
            "nal_hrd=vbr:ref=6",
            "-profile:v baseline",
            "-level 5.0",
            "vflip,scale=1080:1922,setsar=1:1",
            "-video_track_timescale 15360",
            "-fflags +bitexact",
        ] {
            assert!(s.contains(k), "缺少 {k}: {s}");
        }
        let r = heikeji_remux_args(Path::new("C:/a.mp4"), Path::new("C:/b.mp4")).join(" ");
        assert!(r.contains("-c copy") && r.contains("+faststart"), "{r}");
    }

    #[test]
    fn patch_matrix_rewrites_tkhd_d_component() {
        // tkhd：version=0，payload 长度足够到 matrix 之后
        let mut tkhd_payload = vec![0u8; 84];
        tkhd_payload[0] = 0; // version 0
        let tkhd = boxed(b"tkhd", &tkhd_payload);
        let hdlr_payload = {
            let mut v = vec![0u8; 24];
            v[8..12].copy_from_slice(b"vide");
            v
        };
        let mdia = boxed(b"mdia", &boxed(b"hdlr", &hdlr_payload));
        let mut trak_payload = Vec::new();
        trak_payload.extend_from_slice(&tkhd);
        trak_payload.extend_from_slice(&mdia);
        let moov = boxed(b"moov", &boxed(b"trak", &trak_payload));
        let mut data = moov.clone();
        let off = patch_matrix_vertical_flip(&mut data).expect("应能找到视频轨 tkhd");
        assert_eq!(&data[off..off + 4], &[0xFF, 0xFF, 0x00, 0x00]);
        // 再跑一次仍是同一位置（幂等）
        assert_eq!(patch_matrix_vertical_flip(&mut data), Some(off));
    }

    #[test]
    fn patch_matrix_ignores_non_video_trak() {
        let tkhd = boxed(b"tkhd", &vec![0u8; 84]);
        let hdlr_payload = {
            let mut v = vec![0u8; 24];
            v[8..12].copy_from_slice(b"soun");
            v
        };
        let mdia = boxed(b"mdia", &boxed(b"hdlr", &hdlr_payload));
        let mut trak_payload = Vec::new();
        trak_payload.extend_from_slice(&tkhd);
        trak_payload.extend_from_slice(&mdia);
        let moov = boxed(b"moov", &boxed(b"trak", &trak_payload));
        let mut data = moov;
        assert!(patch_matrix_vertical_flip(&mut data).is_none());
    }

    #[test]
    fn unique_path_appends_index() {
        let dir = std::env::temp_dir().join(format!("sj_unique_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let base = dir.join("a_物理去重.mp4");
        assert_eq!(unique_path(&base), base);
        std::fs::write(&base, b"x").unwrap();
        assert_eq!(unique_path(&base), dir.join("a_物理去重_1.mp4"));
        std::fs::write(dir.join("a_物理去重_1.mp4"), b"x").unwrap();
        assert_eq!(unique_path(&base), dir.join("a_物理去重_2.mp4"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
