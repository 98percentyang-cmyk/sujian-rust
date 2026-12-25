//! 原版剪映草稿导出 —— 逐段移植 `XinRuiSuJianAI/ExportJianYing.cs` 的 `BuildDraftContent` / `BuildDraftMetaInfo`。
//!
//! 与原版的对应关系（字段名、结构、时间单位都与原版草稿一致，剪映可直接打开）：
//!   * 画布：按源视频宽高比适配到 1920 长边（偶数化），竖屏 textY=0 / 横屏 textY=-0.73
//!   * 视频素材：按「源文件 | 解说静音版 / 保留原声版」分组，每组一个 video 素材
//!   * 主视频轨：所有片段按 `CalculateSubSegments` 三档变速切成子段（volume=0 静音）
//!   * 原声轨：非解说片段（对白/画面）额外挂一条原声视频轨（volume=1.0）
//!   * 配音轨：每个解说段一条 audio 素材 + audio 段（target = 配音时长 + EndPaddingMs）
//!   * BGM 轨：原版曲库 mp3 循环铺满全长，音量 = 10^(BgmVolumeDb/20)
//!   * 文本轨：解说段文案按标点/最大字数切块（去标点），字数占比分配时间，
//!             剪映文本材料（微软雅黑、字号按索引解析、白字黑边 0.06、关键词高亮）
//!   * 每段附属素材：canvas / speed / sticker_animation / sound_channel_mapping / vocal_separation / beats
//!   * 包装：字体按 cfg.SubFontIndex/KwFontIndex 从资源包 font.json 解析并同步到 LocalAppData；
//!           字幕入场/出场动画按索引从资源包 ruchang_donghua.json / chuchang_donghua.json 解析
//!   * 花字：模板来自资源包 tanchuhuazi.json（in_chang/out_chang 动画、font_size/font_color/shadow_color/
//!           position_x/y、mp3 音效）→ 文本材料（type=text）+ sticker 动画 + 文本段 + 音效素材/音效段
//!   * BGM：按原版 DetectAudioSilences(silencedetect=n=-35dB:d=4) 裁首尾静音后循环铺满
//!   * 封面视频轨：coverVideoPath 插在 videos[0] + 主视频轨开头一段静音段，全片时序整体后移
//!   * draft_meta_info.json：draft_materials 列表、创建/修改时间、总素材体积
//!   * 占位文件：draft_settings / draft_biz_config.json / draft_agency_config.json / draft_cover.jpg
//!
//! 未移植项：
//!   * 草稿加密（原版依赖本机剪映目录里的 lvve dll，取不到时原版本身也是写明文）

use anyhow::{Context, Result};
use serde::Deserialize;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use crate::clips;
use crate::huazi::{HuaziAnimItem, HuaziFontItem, HuaziMatched};
use sj_core::settings::JianyingCfg;

/// 草稿里的一个时间轴条目（对齐原版 Config.PipeiListModel）
#[derive(Debug, Clone)]
pub struct DraftItem {
    /// "narration"（解说，有配音）/ "srt"（对白，保留原声）/ "hua"（画面，保留原声）
    pub kind: String,
    /// 改写后的文案（仅 narration 用）
    pub text: String,
    /// 源视频区间（秒）
    pub sta: f64,
    pub end: f64,
    /// 配音 wav（仅 narration）
    pub audio: Option<PathBuf>,
    /// 配音时长（秒，裁静音后）
    pub audio_dur: f64,
}

/// 源视频素材信息
#[derive(Debug, Clone)]
pub struct DraftVideo {
    pub path: String,
    pub width: u32,
    pub height: u32,
    pub duration: f64,
}

pub struct DraftReq<'a> {
    /// 剪映草稿根目录（其下新建草稿文件夹）
    pub root: &'a Path,
    /// 草稿名（文件夹名 / draft_name）
    pub name: &'a str,
    pub cfg: &'a JianyingCfg,
    pub items: &'a [DraftItem],
    /// 主源视频（画布比例、缺省路径、封面尺寸都按它）
    pub video: &'a DraftVideo,
    /// 逐段源视频（短剧：正片 / 狗血开头素材 / 结尾成片混排）；为空时全部用 `video`
    pub item_videos: Option<&'a [String]>,
    /// BGM 文件（已按原版曲库选好）
    pub bgm: Option<&'a Path>,
    /// BGM 时长（秒）
    pub bgm_dur: f64,
    /// 草稿封面图（jpg）；为空时按原版逻辑用 ffmpeg 抽首帧
    pub cover_jpg: Option<&'a Path>,
    pub ffmpeg: &'a Path,
    /// ffprobe（花字音效/封面视频时长探测用）
    pub ffprobe: &'a Path,
    /// 剪映工程包目录（原版 FindResourcePackPath → BaseData/JyBag）：字体库 font.json、动画库 json
    pub bag: Option<&'a Path>,
    /// 剪映版弹出花字（原版 MatchHuaziFromConfigAsync → HuaziResultItem 列表）
    pub huazi: &'a [HuaziMatched],
    /// 封面视频（原版 GenerateCoverVideoAsync 产出的 cover.mp4 → 主视频轨最前面一段）
    pub cover_video: Option<&'a Path>,
    /// 封面视频时长（秒）
    pub cover_dur: f64,
}

/// 原版 `ExportJianYingAnimItem`（资源包 `ruchang_donghua.json` / `chuchang_donghua.json` 的条目）
#[derive(Debug, Clone, Deserialize, Default)]
pub struct JyAnimItem {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub r#type: String,
    #[serde(default)]
    pub category_id: String,
    #[serde(default)]
    pub category_name: String,
    #[serde(default)]
    pub duration_ms: f64,
    #[serde(default)]
    pub resource_id: String,
    #[serde(default)]
    pub anim_id: String,
}

/// 原版 `JianyingExportHelper.LoadAnimations`：读入场/出场动画库
pub fn load_jy_animations(bag: &Path) -> (Vec<JyAnimItem>, Vec<JyAnimItem>) {
    let read = |name: &str| -> Vec<JyAnimItem> {
        std::fs::read_to_string(bag.join(name))
            .ok()
            .and_then(|t| serde_json::from_str::<Vec<JyAnimItem>>(&t).ok())
            .unwrap_or_default()
    };
    (read("ruchang_donghua.json"), read("chuchang_donghua.json"))
}

fn next_rand(state: &mut u64) -> u64 {
    if *state == 0 {
        *state = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(0x9E37_79B9_7F4A_7C15)
            | 1;
    }
    let mut x = *state;
    x ^= x << 13;
    x ^= x >> 7;
    x ^= x << 17;
    *state = x;
    x
}

/// 原版 `ResolveAnimByIndex`：index==1 → 不加动画（None）；index<=0 随机；index>=2 取 anims[index-2]；否则第一个
pub fn resolve_anim_by_index(anims: &[JyAnimItem], index: i32, rnd: &mut u64) -> Option<JyAnimItem> {
    if index == 1 {
        return None;
    }
    if index <= 0 && !anims.is_empty() {
        return Some(anims[(next_rand(rnd) as usize) % anims.len()].clone());
    }
    if index >= 2 && ((index - 2) as usize) < anims.len() {
        return Some(anims[(index - 2) as usize].clone());
    }
    anims.first().cloned()
}

/// 原版 `JianyingExportHelper.SyncFonts`：把资源包里的字体复制到 LocalAppData 下的 target_path（剪映按该路径找字体）
pub fn sync_fonts(bag: &Path) -> Vec<HuaziFontItem> {
    let mut fonts = crate::huazi::load_font_items(bag);
    let Some(local) = std::env::var_os("LOCALAPPDATA") else { return fonts };
    let local = PathBuf::from(local);
    for font in fonts.iter_mut() {
        if font.target_path.is_empty() {
            continue;
        }
        let dst = local.join(font.target_path.replace('/', "\\"));
        if dst.is_file() {
            font.synced = 1;
            continue;
        }
        let fname = dst.file_name().map(|x| x.to_string_lossy().to_string()).unwrap_or_default();
        let mut src = bag.join("Font").join(&fname);
        if !src.is_file() && !font.local_path.is_empty() {
            let rel = font.local_path.replace("剪映工程包/", "").replace('/', "\\");
            let cand = bag.join("..").join(rel);
            if cand.is_file() {
                src = cand;
            }
        }
        if src.is_file() {
            if let Some(parent) = dst.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            match std::fs::copy(&src, &dst) {
                Ok(_) => font.synced = 1,
                Err(_) => font.synced = 2,
            }
        } else {
            font.synced = 2;
        }
    }
    // 原版同步完把 synced 状态回写 font.json（失败忽略）
    if let Ok(s) = serde_json::to_string_pretty(&fonts) {
        let _ = std::fs::write(bag.join("font.json"), s);
    }
    fonts
}

/// 原版 `BuildTextAnimationEntry` 用的字体路径：LocalAppData/<target_path>，不存在则 msyh
fn font_use_path(font: Option<&HuaziFontItem>) -> String {
    if let Some(f) = font {
        if !f.target_path.is_empty() {
            if let Some(local) = std::env::var_os("LOCALAPPDATA") {
                let p = PathBuf::from(local).join(f.target_path.replace('/', "\\"));
                if p.is_file() {
                    return p.to_string_lossy().to_string();
                }
            }
        }
    }
    "C:/Windows/Fonts/msyh.ttc".to_string()
}

/// 原版 `Tools.DetectAudioSilences` + `BuildDraftContent` BGM 首尾静音裁剪：
/// 用 `ffmpeg -i <bgm> -af silencedetect=n=-35dB:d=4 -f null -` 找首尾静音，返回 (裁掉的开头秒, 裁剪后时长)
/// 首尾都判不出来/异常 → None（按整曲铺）
pub fn detect_bgm_trim(ffmpeg: &Path, bgm: &Path, full_dur: f64) -> Option<(f64, f64)> {
    let out = std::process::Command::new(ffmpeg)
        .args(["-hide_banner", "-nostats", "-i"])
        .arg(bgm)
        .args(["-af", "silencedetect=n=-35dB:d=4", "-f", "null", "-"])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::piped())
        .output()
        .ok()?;
    let text = String::from_utf8_lossy(&out.stderr);
    let mut starts: Vec<f64> = Vec::new();
    let mut ends: Vec<f64> = Vec::new();
    let mut rest = text.as_ref();
    while let Some(p) = rest.find("silence_start:") {
        rest = &rest[p + "silence_start:".len()..];
        let r = rest.trim_start();
        let num: String = r.chars().take_while(|c| c.is_ascii_digit() || *c == '.').collect();
        if let Ok(v) = num.parse::<f64>() {
            starts.push(v);
        }
    }
    let mut rest = text.as_ref();
    while let Some(p) = rest.find("silence_end:") {
        rest = &rest[p + "silence_end:".len()..];
        let r = rest.trim_start();
        let num: String = r.chars().take_while(|c| c.is_ascii_digit() || *c == '.').collect();
        if let Ok(v) = num.parse::<f64>() {
            ends.push(v);
        }
    }
    if starts.is_empty() {
        // 原版：没有任何静音 → 返回 [(0, audioDuration)]，等同等整曲
        return None;
    }
    // 原版 DetectAudioSilences 生成的是「有声区间」列表
    let mut audible: Vec<(f64, f64)> = Vec::new();
    if starts[0] > 0.05 {
        audible.push((0.0, starts[0]));
    }
    let n = starts.len().min(ends.len());
    for i in 0..n.saturating_sub(1) {
        let seg_end = ends[i];
        let next_start = starts[i + 1];
        if next_start - seg_end > 0.1 {
            audible.push((seg_end, next_start));
        }
    }
    if let Some(&last_end) = ends.last() {
        if full_dur > 0.0 && full_dur - last_end > 0.1 {
            audible.push((last_end, full_dur));
        }
    }
    if audible.is_empty() {
        return None;
    }
    let start = audible[0].0;
    let end = audible[audible.len() - 1].1;
    let dur = end - start;
    if dur <= 0.0 {
        None
    } else {
        Some((start, dur))
    }
}

// ---------------------------------------------------------------- id / 时间工具

static SEQ: AtomicU64 = AtomicU64::new(1);

fn splitmix(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let mut z = x;
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// 原版 `Guid.NewGuid().ToString("D").ToUpper()`
fn new_id() -> String {
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let t = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0);
    let a = splitmix(t ^ n.wrapping_mul(0x9E37_79B9_7F4A_7C15));
    let b = splitmix(a ^ (n << 17) ^ 0xA5A5_5A5A_1234_5678);
    format!(
        "{:08X}-{:04X}-{:04X}-{:04X}-{:012X}",
        (a >> 32) as u32,
        ((a >> 16) & 0xFFFF) as u16,
        (a & 0xFFFF) as u16,
        ((b >> 48) & 0xFFFF) as u16,
        b & 0xFFFF_FFFF_FFFF
    )
}

/// 秒 → 微秒（原版都是 `(long)Math.Round(sec * 1000000.0)`）
fn us(sec: f64) -> u64 {
    if !sec.is_finite() || sec <= 0.0 {
        0
    } else {
        (sec * 1_000_000.0).round() as u64
    }
}

fn round6(v: f64) -> f64 {
    (v * 1_000_000.0).round() / 1_000_000.0
}

fn path_fwd(p: &str) -> String {
    p.replace('\\', "/")
}

/// 原版 `JianyingExportHelper.ResolveFontSizeByIndex`：index>0 时字号 = index+4（5..=20），否则 12
pub fn resolve_jy_font_size(cfg: &JianyingCfg) -> u32 {
    resolve_size_index(cfg.sub_font_size_index)
}

/// 关键词字号：原版 `ResolveFontSizeByIndex(saved.KwFontSizeIndex)`
pub fn resolve_kw_font_size(cfg: &JianyingCfg) -> u32 {
    resolve_size_index(cfg.kw_font_size_index)
}

fn resolve_size_index(idx: u32) -> u32 {
    if idx > 0 {
        let n = idx + 4;
        if (5..=20).contains(&n) {
            return n;
        }
    }
    12
}

fn hex_rgb(hex: &str) -> [f64; 3] {
    let h = hex.trim().trim_start_matches('#');
    if h.len() < 6 {
        return [1.0, 1.0, 1.0];
    }
    let r = u8::from_str_radix(&h[0..2], 16).unwrap_or(255) as f64 / 255.0;
    let g = u8::from_str_radix(&h[2..4], 16).unwrap_or(255) as f64 / 255.0;
    let b = u8::from_str_radix(&h[4..6], 16).unwrap_or(255) as f64 / 255.0;
    [r, g, b]
}

/// 原版 `HexToBgrHex`：border_color 在剪映里是 BGR 顺序的十六进制
fn hex_bgr(hex: &str) -> String {
    let h = hex.trim().trim_start_matches('#');
    if h.len() < 6 {
        return "#000000".into();
    }
    match (
        u8::from_str_radix(&h[0..2], 16),
        u8::from_str_radix(&h[2..4], 16),
        u8::from_str_radix(&h[4..6], 16),
    ) {
        (Ok(r), Ok(g), Ok(b)) => format!("#{b:02X}{g:02X}{r:02X}"),
        _ => "#000000".into(),
    }
}

// ---------------------------------------------------------------- 素材构建（原版 BuildXxx 一一对应）

fn build_video_material(id: &str, video: &DraftVideo) -> Value {
    let name = Path::new(&video.path)
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "video".into());
    json!({
        "aigc_type": "none",
        "audio_fade": null,
        "cartoon_path": "",
        "category_id": "",
        "category_name": "local",
        "check_flag": 63487,
        "crop": {
            "lower_left_x": 0.0, "lower_left_y": 1.0,
            "lower_right_x": 1.0, "lower_right_y": 1.0,
            "upper_left_x": 0.0, "upper_left_y": 0.0,
            "upper_right_x": 1.0, "upper_right_y": 0.0
        },
        "crop_ratio": "free",
        "crop_scale": 1.0,
        "duration": us(video.duration),
        "extra_type_option": 0,
        "formula_id": "",
        "freeze": null,
        "has_audio": true,
        "height": video.height,
        "id": id,
        "intensifies_audio_path": "",
        "intensifies_path": "",
        "is_ai_generate_content": false,
        "is_copyright": false,
        "is_text_edit_overdub": false,
        "is_unified_beauty_mode": false,
        "local_id": "",
        "local_material_id": new_id(),
        "material_id": "",
        "material_name": name,
        "material_url": "",
        "matting": {
            "flag": 0, "has_use_quick_brush": false, "has_use_quick_eraser": false,
            "interactiveTime": [], "path": "", "strokes": []
        },
        "media_path": "",
        "object_locked": null,
        "origin_material_id": "",
        "path": path_fwd(&video.path),
        "picture_from": "none",
        "picture_set_category_id": "",
        "picture_set_category_name": "",
        "request_id": "",
        "reverse_intensifies_path": "",
        "reverse_path": "",
        "smart_motion": null,
        "source": 0,
        "source_platform": 0,
        "stable": {"matrix_path": "", "stable_level": 0, "time_range": {"duration": 0, "start": 0}},
        "team_id": "",
        "type": "video",
        "video_algorithm": {
            "algorithms": [], "complement_frame_config": null, "deflicker": null,
            "gameplay_configs": [], "motion_blur_config": null, "noise_reduction": null,
            "path": "", "quality_enhance": null, "time_range": null
        },
        "width": video.width
    })
}

fn build_audio_material(id: &str, path: &str, duration_sec: f64) -> Value {
    let name = Path::new(path)
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "audio".into());
    json!({
        "app_id": 0,
        "category_id": "",
        "category_name": "local",
        "check_flag": 1,
        "copyright_limit_type": "none",
        "duration": us(duration_sec),
        "effect_id": "",
        "formula_id": "",
        "id": id,
        "intensifies_path": "",
        "is_ai_clone_tone": false,
        "is_text_edit_overdub": false,
        "is_ugc": false,
        "local_material_id": new_id(),
        "music_id": new_id(),
        "name": name,
        "path": path_fwd(path),
        "query": "",
        "request_id": "",
        "resource_id": "",
        "search_id": "",
        "source_from": "",
        "source_platform": 0,
        "team_id": "",
        "text_id": "",
        "tone_category_id": "",
        "tone_category_name": "",
        "tone_effect_id": "",
        "tone_effect_name": "",
        "tone_platform": "",
        "tone_second_category_id": "",
        "tone_second_category_name": "",
        "tone_speaker": "",
        "tone_type": "",
        "type": "extract_music",
        "video_id": "",
        "wave_points": []
    })
}

/// 原版 `FindKeywordSegments`：把文本切成 普通/关键词 片段（互不重叠、按出现顺序）
fn find_keyword_segments(text: &str, keywords: &[String]) -> Vec<(usize, usize, bool)> {
    // 原版用 .NET string.IndexOf（UTF-16 code unit 下标）；中文 BMP 字符两者一致
    let chars: Vec<char> = text.chars().collect();
    if chars.is_empty() || keywords.is_empty() {
        return vec![(0, chars.len(), false)];
    }
    let s: String = chars.iter().collect();
    let mut spans: Vec<(usize, usize)> = Vec::new();
    for kw in keywords {
        if kw.is_empty() {
            continue;
        }
        let klen = kw.chars().count();
        let mut from = 0usize; // 字符下标
        while from <= chars.len() {
            let sub: String = chars[from..].iter().collect();
            match sub.find(kw.as_str()) {
                Some(byte_pos) => {
                    let cpos = sub[..byte_pos].chars().count();
                    let st = from + cpos;
                    if st + klen <= chars.len() {
                        spans.push((st, st + klen));
                        from = st + klen;
                    } else {
                        break;
                    }
                }
                None => break,
            }
        }
    }
    let _ = s;
    if spans.is_empty() {
        return vec![(0, chars.len(), false)];
    }
    spans.sort_by_key(|x| x.0);
    let mut merged: Vec<(usize, usize)> = Vec::new();
    for sp in spans {
        if merged.is_empty() || sp.0 > merged[merged.len() - 1].1 {
            merged.push(sp);
        } else if sp.1 > merged[merged.len() - 1].1 {
            let last = merged.len() - 1;
            merged[last].1 = sp.1;
        }
    }
    let mut out = Vec::new();
    let mut cur = 0usize;
    for (a, b) in merged {
        if a > cur {
            out.push((cur, a, false));
        }
        out.push((a, b, true));
        cur = b;
    }
    if cur < chars.len() {
        out.push((cur, chars.len(), false));
    }
    out
}

/// 原版 `BuildTextMaterial`：剪映文本材料（含 content JSON 的 styles 分段）
/// 原版字体/字号/颜色：
///   * UsePackaging=false → 字号 15、字体 msyh、白字黑边 / 关键词黄字黑边
///   * UsePackaging=true  → 字体 = cfg.SubFont/KwFont（LocalAppData 下的 target_path，缺失回落 msyh），
///                          字号 = ResolveFontSizeByIndex（index+4，否则 12），颜色取 cfg
fn build_text_material(
    id: &str,
    text: &str,
    cfg: &JianyingCfg,
    keywords: &[String],
    sub_font: &str,
    kw_font: &str,
    sub_size: u32,
    kw_size: u32,
) -> Value {
    let sub_color = if cfg.use_packaging && !cfg.sub_text_color.trim().is_empty() { cfg.sub_text_color.as_str() } else { "#FFFFFF" };
    let sub_border = if cfg.use_packaging && !cfg.sub_border_color.trim().is_empty() { cfg.sub_border_color.as_str() } else { "#000000" };
    let kw_color = if cfg.use_packaging && !cfg.kw_text_color.trim().is_empty() { cfg.kw_text_color.as_str() } else { "#FFFF00" };
    let kw_border = if cfg.use_packaging && !cfg.kw_border_color.trim().is_empty() { cfg.kw_border_color.as_str() } else { "#000000" };
    let use_kw = cfg.use_keyword && !keywords.is_empty();
    let segs: Vec<(usize, usize, bool)> = if use_kw {
        find_keyword_segments(text, keywords)
    } else {
        vec![(0, text.chars().count(), false)]
    };
    let mut styles: Vec<Value> = Vec::new();
    let mut top_font = sub_font.to_string();
    let mut top_color = sub_color.to_string();
    for (si, (a, b, is_kw)) in segs.iter().enumerate() {
        let c = if *is_kw { kw_color } else { sub_color };
        let bc = if *is_kw { kw_border } else { sub_border };
        let sz = if *is_kw { kw_size } else { sub_size };
        let fpath = path_fwd(if *is_kw { kw_font } else { sub_font });
        let rgb = hex_rgb(c);
        let brgb = hex_rgb(bc);
        let mut st = json!({
            "fill": {"content": {"solid": {"color": rgb}}},
            "font": {"path": fpath, "id": ""},
            "size": sz,
            "range": [a, b]
        });
        if !bc.is_empty() {
            st["strokes"] = json!([{
                "content": {"solid": {"color": brgb}},
                "width": if *is_kw { 0.1 } else { 0.06 }
            }]);
        }
        if *is_kw {
            st["bold_width"] = json!(0.12);
        }
        styles.push(st);
        if *is_kw || si == 0 {
            top_font = if *is_kw { kw_font } else { sub_font }.to_string();
            top_color = c.to_string();
        }
    }
    let content_obj = json!({"text": text, "styles": styles});
    let content = serde_json::to_string(&content_obj).unwrap_or_default();

    json!({
        "add_type": 2,
        "alignment": 1,
        "background_alpha": 1.0,
        "background_color": "",
        "background_height": 0.14,
        "background_horizontal_offset": 0.0,
        "background_round_radius": 0.0,
        "background_style": 0,
        "background_vertical_offset": 0.0,
        "background_width": 0.14,
        "base_content": "",
        "bold_width": 0.0,
        "border_alpha": 1.0,
        "border_color": hex_bgr(sub_border),
        "border_width": 0.06,
        "caption_template_info": {
            "category_id": "", "category_name": "", "effect_id": "", "is_new": false,
            "path": "", "request_id": "", "resource_id": "", "resource_name": "", "source_platform": 0
        },
        "check_flag": 7,
        "combo_info": {"text_templates": []},
        "content": content,
        "fixed_height": -1.0,
        "fixed_width": -1.0,
        "font_category_id": "",
        "font_category_name": "",
        "font_id": "",
        "font_name": "",
        "font_path": path_fwd(&top_font),
        "font_resource_id": "",
        "font_size": 5.0,
        "font_source_platform": 0,
        "font_team_id": "",
        "font_title": "none",
        "font_url": "",
        "fonts": [],
        "force_apply_line_max_width": false,
        "global_alpha": 1.0,
        "group_id": "",
        "has_shadow": false,
        "id": id,
        "initial_scale": 1.0,
        "inner_padding": -1.0,
        "is_rich_text": false,
        "italic_degree": 0,
        "ktv_color": "",
        "language": "",
        "layer_weight": 1,
        "letter_spacing": 0.0,
        "line_feed": 1,
        "line_max_width": 0.82,
        "line_spacing": 0.02,
        "multi_language_current": "none",
        "name": "",
        "original_size": [],
        "preset_category": "",
        "preset_category_id": "",
        "preset_has_set_alignment": false,
        "preset_id": "",
        "preset_index": 0,
        "preset_name": "",
        "recognize_task_id": "",
        "recognize_type": 0,
        "relevance_segment": [],
        "shadow_alpha": 0.9,
        "shadow_angle": -45.0,
        "shadow_color": "",
        "shadow_distance": 5.0,
        "shadow_point": {"x": 0.6363961030678928, "y": -0.6363961030678928},
        "shadow_smoothing": 0.45,
        "shape_clip_x": false,
        "shape_clip_y": false,
        "source_from": "",
        "style_name": "",
        "sub_type": 0,
        "subtitle_keywords": null,
        "subtitle_template_original_fontsize": 0.0,
        "text_alpha": 1.0,
        "text_color": top_color,
        "text_curve": null,
        "text_preset_resource_id": "",
        "text_size": 30,
        "text_to_audio_ids": [],
        "tts_auto_update": false,
        "type": "subtitle",
        "typesetting": 0,
        "underline": false,
        "underline_offset": 0.22,
        "underline_width": 0.05,
        "use_effect_default_color": true,
        "words": {"end_time": [], "start_time": [], "text": []}
    })
}

fn build_speed_entry(id: &str, speed: f64) -> Value {
    json!({"curve_speed": null, "id": id, "mode": 0, "speed": round6(speed), "type": "speed"})
}

fn build_canvas_entry(id: &str) -> Value {
    json!({
        "album_image": "", "blur": 0.0, "color": "", "id": id, "image": "", "image_id": "",
        "image_name": "", "source_platform": 0, "team_id": "", "type": "canvas_color"
    })
}

fn build_anim_entry(id: &str) -> Value {
    json!({"animations": [], "id": id, "multi_language_current": "none", "type": "sticker_animation"})
}

/// 原版 `BuildTextAnimationEntry`：字幕入场/出场动画（UsePackaging 且有解析出的动画才加）
fn build_text_anim_entry(id: &str, use_packaging: bool, sub_in: Option<&JyAnimItem>, sub_out: Option<&JyAnimItem>) -> Value {
    let mut arr: Vec<Value> = Vec::new();
    if use_packaging {
        if let Some(a) = sub_in {
            if !a.anim_id.is_empty() {
                arr.push(json!({
                    "anim_adjust_params": null,
                    "category_id": if a.category_id.is_empty() { "ruchang" } else { a.category_id.as_str() },
                    "category_name": if a.category_name.is_empty() { "入场" } else { a.category_name.as_str() },
                    "duration": (a.duration_ms * 1000.0) as i64,
                    "id": a.anim_id,
                    "material_type": "text",
                    "name": a.name,
                    "panel": "",
                    "path": "",
                    "platform": "all",
                    "request_id": "",
                    "resource_id": a.resource_id,
                    "start": 0,
                    "type": "in"
                }));
            }
        }
        if let Some(a) = sub_out {
            if !a.anim_id.is_empty() {
                arr.push(json!({
                    "anim_adjust_params": null,
                    "category_id": if a.category_id.is_empty() { "chuchang" } else { a.category_id.as_str() },
                    "category_name": if a.category_name.is_empty() { "出场" } else { a.category_name.as_str() },
                    "duration": (a.duration_ms * 1000.0) as i64,
                    "id": a.anim_id,
                    "material_type": "text",
                    "name": a.name,
                    "panel": "",
                    "path": "",
                    "platform": "all",
                    "request_id": "",
                    "resource_id": a.resource_id,
                    "start": 0,
                    "type": "out"
                }));
            }
        }
    }
    json!({"animations": Value::Array(arr), "id": id, "multi_language_current": "none", "type": "sticker_animation"})
}

/// 原版 `BuildHuaziAnimationEntry`：花字模板自带的入场/出场动画（material_type = sticker）
fn build_huazi_anim_entry(id: &str, tpl_in: Option<&HuaziAnimItem>, tpl_out: Option<&HuaziAnimItem>) -> Value {
    let mut arr: Vec<Value> = Vec::new();
    let mk = |a: &HuaziAnimItem, typ: &str, def_cat: &str, def_name: &str| -> Value {
        json!({
            "anim_adjust_params": null,
            "category_id": if a.category_id.is_empty() { def_cat } else { a.category_id.as_str() },
            "category_name": if a.category_name.is_empty() { def_name } else { a.category_name.as_str() },
            "duration": (a.duration_ms * 1000.0) as i64,
            "id": a.anim_id,
            "material_type": "sticker",
            "name": a.name,
            "panel": "",
            "path": "",
            "platform": "all",
            "request_id": "",
            "resource_id": a.resource_id,
            "start": 0,
            "type": typ
        })
    };
    if let Some(a) = tpl_in {
        if !a.anim_id.is_empty() {
            arr.push(mk(a, "in", "ruchang", "入场"));
        }
    }
    if let Some(a) = tpl_out {
        if !a.anim_id.is_empty() {
            arr.push(mk(a, "out", "chuchang", "出场"));
        }
    }
    json!({"animations": Value::Array(arr), "id": id, "multi_language_current": "none", "type": "sticker_animation"})
}

/// 原版 `BuildHuaziTextMaterial`：花字文本材料（type="text"、check_flag=39、带阴影、按模板颜色/字号）
fn build_huazi_text_material(id: &str, text: &str, tpl: &crate::huazi::HuaziTemplate, font_path: &str) -> Value {
    let fc = if tpl.font_color.trim().is_empty() { "#FFFFFF" } else { tpl.font_color.as_str() };
    let sc = if tpl.shadow_color.trim().is_empty() { "#000000" } else { tpl.shadow_color.as_str() };
    let rgb = hex_rgb(fc);
    let srgb = hex_rgb(sc);
    let length = text.chars().count();
    let size = if tpl.font_size > 0.0 { tpl.font_size } else { 15.0 };
    let fp = path_fwd(font_path);
    let content_obj = json!({
        "text": text,
        "styles": [{
            "fill": {"content": {"solid": {"color": rgb}}},
            "font": {"path": fp, "id": ""},
            "size": size,
            "useLetterColor": true,
            "shadows": [{
                "diffuse": 0.025,
                "alpha": 0.6,
                "distance": 5.0,
                "content": {"solid": {"color": srgb}},
                "angle": -45
            }],
            "range": [0, length]
        }]
    });
    let content = serde_json::to_string(&content_obj).unwrap_or_default();
    json!({
        "add_type": 0,
        "alignment": 1,
        "background_alpha": 1.0,
        "background_color": "",
        "background_height": 0.14,
        "background_horizontal_offset": 0.0,
        "background_round_radius": 0.0,
        "background_style": 0,
        "background_vertical_offset": 0.0,
        "background_width": 0.14,
        "base_content": "",
        "bold_width": 0.0,
        "border_alpha": 1.0,
        "border_color": "",
        "border_width": 0.08,
        "caption_template_info": {
            "category_id": "", "category_name": "", "effect_id": "", "is_new": false,
            "path": "", "request_id": "", "resource_id": "", "resource_name": "", "source_platform": 0
        },
        "check_flag": 39,
        "combo_info": {"text_templates": []},
        "content": content,
        "fixed_height": -1.0,
        "fixed_width": -1.0,
        "font_category_id": "",
        "font_category_name": "",
        "font_id": "",
        "font_name": "",
        "font_path": fp,
        "font_resource_id": "",
        "font_size": size,
        "font_source_platform": 0,
        "font_team_id": "",
        "font_title": "none",
        "font_url": "",
        "fonts": [],
        "force_apply_line_max_width": false,
        "global_alpha": 1.0,
        "group_id": "",
        "has_shadow": true,
        "id": id,
        "initial_scale": 1.0,
        "inner_padding": -1.0,
        "is_rich_text": false,
        "italic_degree": 0,
        "ktv_color": "",
        "language": "",
        "layer_weight": 1,
        "letter_spacing": 0.0,
        "line_feed": 1,
        "line_max_width": 0.82,
        "line_spacing": 0.02,
        "multi_language_current": "none",
        "name": "",
        "original_size": [],
        "preset_category": "",
        "preset_category_id": "",
        "preset_has_set_alignment": false,
        "preset_id": "",
        "preset_index": 0,
        "preset_name": "",
        "recognize_task_id": "",
        "recognize_type": 0,
        "relevance_segment": [],
        "shadow_alpha": 0.6,
        "shadow_angle": -45.0,
        "shadow_color": sc,
        "shadow_distance": 5.0,
        "shadow_point": {"x": 0.6363961030678928, "y": -0.6363961030678928},
        "shadow_smoothing": 0.45,
        "shape_clip_x": false,
        "shape_clip_y": false,
        "source_from": "",
        "style_name": "",
        "sub_type": 0,
        "subtitle_keywords": null,
        "subtitle_template_original_fontsize": 0.0,
        "text_alpha": 1.0,
        "text_color": fc,
        "text_curve": null,
        "text_preset_resource_id": "",
        "text_size": 30,
        "text_to_audio_ids": [],
        "tts_auto_update": false,
        "type": "text",
        "typesetting": 0,
        "underline": false,
        "underline_offset": 0.22,
        "underline_width": 0.05,
        "use_effect_default_color": false,
        "words": {"end_time": [], "start_time": [], "text": []}
    })
}

/// 原版 `BuildHuaziTextSegment`：花字段（transform 用模板的 position_x/y，render_index=14000，track_render_index=1）
fn build_huazi_segment(id: &str, mat_id: &str, t_start: u64, t_dur: u64, refs: Value, pos_x: f64, pos_y: f64) -> Value {
    clip_base(json!({
        "clip": {
            "alpha": 1.0,
            "flip": {"horizontal": false, "vertical": false},
            "rotation": 0.0,
            "scale": {"x": 1.0, "y": 1.0},
            "transform": {"x": pos_x, "y": pos_y}
        },
        "enable_adjust": false,
        "enable_color_correct_adjust": false,
        "enable_color_curves": true,
        "enable_color_match_adjust": false,
        "enable_color_wheels": true,
        "enable_lut": false,
        "enable_smart_color_adjust": false,
        "extra_material_refs": refs,
        "hdr_settings": null,
        "id": id,
        "material_id": mat_id,
        "render_index": 14000,
        "source_timerange": null,
        "speed": 1.0,
        "target_timerange": {"duration": t_dur, "start": t_start},
        "track_render_index": 1,
        "uniform_scale": {"on": true, "value": 1.0},
        "volume": 1.0
    }))
}

fn build_scm_entry(id: &str) -> Value {
    json!({"audio_channel_mapping": 0, "id": id, "is_config_open": false, "type": ""})
}

fn build_vs_entry(id: &str) -> Value {
    json!({"choice": 0, "id": id, "production_path": "", "time_range": null, "type": "vocal_separation"})
}

fn build_beats_entry(id: &str) -> Value {
    json!({
        "ai_beats": {
            "beat_speed_infos": [], "beats_path": "", "beats_url": "", "melody_path": "",
            "melody_percents": [0.0], "melody_url": ""
        },
        "enable_ai_beats": false,
        "gear": 404,
        "gear_count": 0,
        "id": id,
        "mode": 404,
        "type": "beats",
        "user_beats": [],
        "user_delete_ai_beats": null
    })
}

fn clip_base(extra: Value) -> Value {
    let mut o = json!({
        "caption_info": null,
        "cartoon": false,
        "clip": null,
        "common_keyframes": [],
        "group_id": "",
        "hdr_settings": null,
        "intensifies_audio": false,
        "is_placeholder": false,
        "is_tone_modify": false,
        "keyframe_refs": [],
        "last_nonzero_volume": 1.0,
        "render_index": 0,
        "responsive_layout": {
            "enable": false, "horizontal_pos_layout": 0, "size_layout": 0,
            "target_follow": "", "vertical_pos_layout": 0
        },
        "reverse": false,
        "template_id": "",
        "template_scene": "default",
        "track_attribute": 0,
        "track_render_index": 0,
        "visible": true
    });
    if let (Some(a), Some(b)) = (o.as_object_mut(), extra.as_object()) {
        for (k, v) in b {
            a.insert(k.clone(), v.clone());
        }
    }
    o
}

fn build_video_segment(
    id: &str,
    mat_id: &str,
    t_start: u64,
    t_dur: u64,
    s_start: u64,
    s_dur: u64,
    speed: f64,
    vol: f64,
    refs: Value,
) -> Value {
    clip_base(json!({
        "clip": {
            "alpha": 1.0,
            "flip": {"horizontal": false, "vertical": false},
            "rotation": 0.0,
            "scale": {"x": 1.0, "y": 1.0},
            "transform": {"x": 0.0, "y": 0.0}
        },
        "enable_adjust": true,
        "enable_color_correct_adjust": false,
        "enable_color_curves": true,
        "enable_color_match_adjust": false,
        "enable_color_wheels": true,
        "enable_lut": true,
        "enable_smart_color_adjust": false,
        "extra_material_refs": refs,
        "hdr_settings": {"intensity": 1.0, "mode": 1, "nits": 1000},
        "id": id,
        "material_id": mat_id,
        "source_timerange": {"duration": s_dur, "start": s_start},
        "speed": round6(speed),
        "target_timerange": {"duration": t_dur, "start": t_start},
        "uniform_scale": {"on": true, "value": 1.0},
        "volume": vol
    }))
}

#[allow(clippy::too_many_arguments)]
fn build_audio_segment(id: &str, mat_id: &str, t_start: u64, t_dur: u64, s_start: u64, s_dur: u64, refs: Value, vol: f64) -> Value {
    clip_base(json!({
        "clip": null,
        "enable_adjust": false,
        "enable_color_correct_adjust": false,
        "enable_color_curves": true,
        "enable_color_match_adjust": false,
        "enable_color_wheels": true,
        "enable_lut": false,
        "enable_smart_color_adjust": false,
        "extra_material_refs": refs,
        "hdr_settings": null,
        "id": id,
        "material_id": mat_id,
        "source_timerange": {"duration": s_dur, "start": s_start},
        "speed": 1.0,
        "target_timerange": {"duration": t_dur, "start": t_start},
        "uniform_scale": null,
        "volume": vol
    }))
}

fn build_text_segment(id: &str, mat_id: &str, t_start: u64, t_dur: u64, refs: Value, text_y: f64) -> Value {
    clip_base(json!({
        "clip": {
            "alpha": 1.0,
            "flip": {"horizontal": false, "vertical": false},
            "rotation": 0.0,
            "scale": {"x": 1.0, "y": 1.0},
            "transform": {"x": 0.0, "y": text_y}
        },
        "enable_adjust": false,
        "enable_color_correct_adjust": false,
        "enable_color_curves": true,
        "enable_color_match_adjust": false,
        "enable_color_wheels": true,
        "enable_lut": false,
        "enable_smart_color_adjust": false,
        "extra_material_refs": refs,
        "hdr_settings": null,
        "id": id,
        "material_id": mat_id,
        "render_index": 14000,
        "source_timerange": null,
        "speed": 1.0,
        "target_timerange": {"duration": t_dur, "start": t_start},
        "track_render_index": 1,
        "uniform_scale": {"on": true, "value": 1.0},
        "volume": 1.0
    }))
}

fn build_track(segments: Vec<Value>, kind: &str, id: &str) -> Value {
    json!({"attribute": 0, "flag": 0, "id": id, "is_default_name": true, "name": "", "segments": segments, "type": kind})
}

/// 原版 `CalculateSubSegments`：返回 (源起点秒, 源时长秒, 目标时长秒, 速度)
fn calc_sub_segment(sta: f64, end: f64, audio_dur: f64, target_dur: f64, raw_speed: f64, next_sta: Option<f64>) -> (f64, f64, f64, f64) {
    let src_len = end - sta;
    if src_len <= 0.0 || audio_dur <= 0.0 {
        return (sta, src_len, target_dur, 1.0);
    }
    if (0.8..=1.2).contains(&raw_speed) {
        return (sta, src_len, target_dur, raw_speed);
    }
    if raw_speed > 1.2 {
        let s = sta + (src_len - target_dur) / 2.0;
        return (s, target_dur, target_dur, 1.0);
    }
    // 放慢档：借用下一段前的停顿（到下一段开始前 0.1s）
    let mut end2 = end;
    if let Some(ns) = next_sta {
        if ns > end + 0.001 {
            let cand = ns - 0.1;
            if cand > end {
                end2 = cand;
            }
        }
    }
    let src2 = end2 - sta;
    let sp = src2 / target_dur;
    if sp > 1.2 {
        let s = sta + (src2 - target_dur) / 2.0;
        (s, target_dur, target_dur, 1.0)
    } else {
        (sta, src2, target_dur, sp)
    }
}

// ---------------------------------------------------------------- 主入口

pub fn export(req: &DraftReq<'_>) -> Result<PathBuf> {
    let cfg = req.cfg;
    let dir = req.root.join(req.name);
    std::fs::create_dir_all(&dir).with_context(|| format!("创建剪映草稿目录失败: {}", dir.display()))?;

    let pad_sec = cfg.end_padding_ms.max(0) as f64 / 1000.0;
    // 画布（原版 BuildDraftContent 46-195 行）
    let (cw, ch) = {
        let (vw, vh) = (req.video.width.max(1) as f64, req.video.height.max(1) as f64);
        let ratio = vw / vh;
        let (mut w, mut h) = if ratio >= 1.0 { (1920i64, (1920.0 / ratio).round() as i64) } else { ((1920.0 * ratio).round() as i64, 1920i64) };
        if w % 2 != 0 {
            w += 1;
        }
        if h % 2 != 0 {
            h += 1;
        }
        (w, h)
    };
    let portrait = req.video.width < req.video.height;
    let text_y = if portrait { 0.0 } else { -0.73 };
    let keywords: Vec<String> = if cfg.use_keyword && cfg.use_packaging {
        cfg.keywords.iter().filter(|k| !k.trim().is_empty()).cloned().collect()
    } else {
        Vec::new()
    };

    // 包装（原版 BuildExportConfigFromSaved + BuildTextMaterial/BuildTextAnimationEntry）：
    // 字体按索引从资源包 font.json 解析并同步到 LocalAppData；动画按索引从入场/出场动画库解析
    let packaging = cfg.use_packaging;
    let mut rnd: u64 = 0;
    let fonts: Vec<HuaziFontItem> = match req.bag {
        Some(bag) if packaging && bag.join("font.json").is_file() => sync_fonts(bag),
        _ => Vec::new(),
    };
    let sub_font_item = if packaging { crate::huazi::resolve_font_by_index(&fonts, cfg.sub_font_index as i32, &mut rnd) } else { None };
    let kw_font_item = if packaging { crate::huazi::resolve_font_by_index(&fonts, cfg.kw_font_index as i32, &mut rnd) } else { None };
    let sub_font_path = font_use_path(sub_font_item);
    let kw_font_path = font_use_path(kw_font_item);
    let (sub_font_size, kw_font_size) = if packaging { (resolve_jy_font_size(cfg), resolve_kw_font_size(cfg)) } else { (15, 15) };
    let (sub_in_anim, sub_out_anim): (Option<JyAnimItem>, Option<JyAnimItem>) = if packaging {
        match req.bag {
            Some(bag) => {
                let (in_a, out_a) = load_jy_animations(bag);
                (
                    resolve_anim_by_index(&in_a, cfg.sub_in_anim_index as i32, &mut rnd),
                    resolve_anim_by_index(&out_a, cfg.sub_out_anim_index as i32, &mut rnd),
                )
            }
            None => (None, None),
        }
    } else {
        (None, None)
    };

    let max_chars = cfg.max_chars();
    let n = req.items.len();

    // 给每个 item 预生成 id（对齐原版字典）
    struct ItemIds {
        canvas: String,
        speed: String,
        anim: String,
        scm: String,
        vs: String,
        beat: String,
    }
    let ids: Vec<ItemIds> = (0..n)
        .map(|_| ItemIds {
            canvas: new_id(),
            speed: new_id(),
            anim: new_id(),
            scm: new_id(),
            vs: new_id(),
            beat: new_id(),
        })
        .collect();

    // 解说段 → 音频素材 id
    let mut audio_mat_ids: Vec<Option<String>> = vec![None; n];
    struct Chunk {
        item: usize,
        text: String,
        mat_id: String,
        anim_id: String,
    }
    let mut chunks: Vec<Chunk> = Vec::new();
    for (i, it) in req.items.iter().enumerate() {
        let is_narr = it.kind == "narration";
        if is_narr && it.audio.is_some() {
            audio_mat_ids[i] = Some(new_id());
        }
        if is_narr && !it.text.trim().is_empty() {
            let target_sec = it.audio_dur.max(0.0) + pad_sec;
            let subs = clips::subtitle_segments(&it.text, 0.0, target_sec.max(0.2), max_chars);
            for s in subs {
                if s.text.trim().is_empty() {
                    continue;
                }
                chunks.push(Chunk {
                    item: i,
                    text: s.text,
                    mat_id: new_id(),
                    anim_id: new_id(),
                });
            }
        }
    }

    // 视频素材分组：path|mute / path|keep（短剧多源：每段可以来自不同源视频）
    let item_path = |i: usize| -> String {
        req.item_videos
            .and_then(|v| v.get(i))
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| req.video.path.clone())
    };
    let mut video_mats: Vec<(String, bool, String)> = Vec::new(); // (源路径, 解说段?, 素材 id)
    for (i, it) in req.items.iter().enumerate() {
        let narr = it.kind == "narration";
        let p = item_path(i);
        if !video_mats.iter().any(|(pp, nn, _)| pp == &p && *nn == narr) {
            let id = new_id();
            video_mats.push((p, narr, id));
        }
    }

    // 多源时逐源探测宽高/时长（原版 ExportJianYing 的素材信息同样取自各自源文件）
    let src_video = |p: &str| -> DraftVideo {
        if p == req.video.path {
            return req.video.clone();
        }
        if let Ok(i) = sj_media::probe(req.ffprobe, Path::new(p)) {
            DraftVideo { path: p.to_string(), width: i.width, height: i.height, duration: i.duration }
        } else {
            DraftVideo { path: p.to_string(), ..req.video.clone() }
        }
    };
    let mut materials_videos: Vec<Value> = Vec::new();
    for (p, _, mid) in &video_mats {
        materials_videos.push(build_video_material(mid, &src_video(p)));
    }
    // 封面视频轨（原版 coverVideoPath：videos 最前面插一条视频素材 + 主视频轨开头一段静音段）
    struct CoverIds {
        canvas: String,
        speed: String,
        anim: String,
        scm: String,
        vs: String,
    }
    let cover_path = req.cover_video.filter(|p| p.is_file());
    let cover_mat_id: Option<String> = cover_path.map(|_| new_id());
    let cover_ids: Option<CoverIds> = cover_path.map(|_| CoverIds {
        canvas: new_id(),
        speed: new_id(),
        anim: new_id(),
        scm: new_id(),
        vs: new_id(),
    });
    if let (Some(cv), Some(cid)) = (cover_path, &cover_mat_id) {
        let cdv = DraftVideo {
            path: cv.to_string_lossy().to_string(),
            width: req.video.width,
            height: req.video.height,
            duration: if req.cover_dur > 0.0 { req.cover_dur } else { 1.0 / 30.0 },
        };
        materials_videos.insert(0, build_video_material(cid, &cdv));
    }
    let mut materials_audios: Vec<Value> = Vec::new();
    for (i, it) in req.items.iter().enumerate() {
        if let (Some(mid), true) = (&audio_mat_ids[i], it.kind == "narration") {
            if let Some(a) = &it.audio {
                let dur = it.audio_dur.max(0.05) + pad_sec;
                materials_audios.push(build_audio_material(mid, &a.to_string_lossy(), dur));
            }
        }
    }
    // BGM 素材（有就加；素材顺序：解说音频在前，BGM 在最后）
    let bgm_on = cfg.use_bgm && req.bgm.is_some();
    let bgm_ids = if bgm_on { Some((new_id(), new_id(), new_id(), new_id(), new_id())) } else { None };
    // (音频素材 id, speed id, beats id, scm id, vs id)
    let _ = &bgm_ids;
    let (bgm_aid, bgm_speed, bgm_beat, bgm_scm, bgm_vs) = match &bgm_ids {
        Some((a, b, c, d, e)) => (Some(a.clone()), Some(b.clone()), Some(c.clone()), Some(d.clone()), Some(e.clone())),
        None => (None, None, None, None, None),
    };
    if let (Some(aid), Some(bpath)) = (&bgm_aid, req.bgm) {
        let dur = if req.bgm_dur > 0.0 { req.bgm_dur } else { 1.0 };
        materials_audios.push(build_audio_material(aid, &bpath.to_string_lossy(), dur));
    }

    // 文本素材与附属素材
    let mut materials_texts: Vec<Value> = Vec::new();
    for c in &chunks {
        materials_texts.push(build_text_material(
            &c.mat_id,
            &c.text,
            cfg,
            &keywords,
            &sub_font_path,
            &kw_font_path,
            sub_font_size,
            kw_font_size,
        ));
    }
    let mut materials_speeds: Vec<Value> = Vec::new();
    let mut materials_canvases: Vec<Value> = Vec::new();
    let mut materials_anims: Vec<Value> = Vec::new();
    let mut materials_scm: Vec<Value> = Vec::new();
    let mut materials_vs: Vec<Value> = Vec::new();
    let mut materials_beats: Vec<Value> = Vec::new();
    for (i, it) in req.items.iter().enumerate() {
        materials_canvases.push(build_canvas_entry(&ids[i].canvas));
        materials_anims.push(build_anim_entry(&ids[i].anim));
        materials_scm.push(build_scm_entry(&ids[i].scm));
        materials_vs.push(build_vs_entry(&ids[i].vs));
        if audio_mat_ids[i].is_some() && it.kind == "narration" {
            materials_speeds.push(build_speed_entry(&format!("{}_a", ids[i].speed), 1.0));
            let scm_a = format!("{}_a", ids[i].scm);
            let vs_a = format!("{}_a", ids[i].vs);
            materials_beats.push(build_beats_entry(&ids[i].beat));
            materials_scm.push(build_scm_entry(&scm_a));
            materials_vs.push(build_vs_entry(&vs_a));
        }
    }
    for c in &chunks {
        materials_anims.push(build_text_anim_entry(
            &c.anim_id,
            packaging,
            sub_in_anim.as_ref(),
            sub_out_anim.as_ref(),
        ));
    }
    if let (Some(s), Some(b), Some(m), Some(v)) = (&bgm_speed, &bgm_beat, &bgm_scm, &bgm_vs) {
        materials_speeds.push(build_speed_entry(s, 1.0));
        materials_beats.push(build_beats_entry(b));
        materials_scm.push(build_scm_entry(m));
        materials_vs.push(build_vs_entry(v));
    }
    if let Some(c) = &cover_ids {
        materials_canvases.push(build_canvas_entry(&c.canvas));
        materials_speeds.push(build_speed_entry(&c.speed, 1.0));
        materials_anims.push(build_anim_entry(&c.anim));
        materials_scm.push(build_scm_entry(&c.scm));
        materials_vs.push(build_vs_entry(&c.vs));
    }

    // 轨道段
    let mut seg_main_video: Vec<Value> = Vec::new();
    let mut seg_orig_video: Vec<Value> = Vec::new();
    let mut seg_text: Vec<Value> = Vec::new();
    let mut seg_audio: Vec<Value> = Vec::new();
    let mut seg_bgm: Vec<Value> = Vec::new();
    let mut cursor: u64 = 0;

    // 封面视频段（原版：主视频轨最前、静音 vol=0，占 num8 时长）
    if let (Some(cid), Some(c)) = (&cover_mat_id, &cover_ids) {
        let cover_us = us(if req.cover_dur > 0.0 { req.cover_dur } else { 1.0 / 30.0 }).max(1);
        let refs = json!([
            c.canvas.clone(),
            c.speed.clone(),
            c.anim.clone(),
            c.scm.clone(),
            c.vs.clone()
        ]);
        seg_main_video.push(build_video_segment(&new_id(), cid, 0, cover_us, 0, cover_us, 1.0, 0.0, refs));
        cursor = cover_us;
    }

    for (i, it) in req.items.iter().enumerate() {
        let narr = it.kind == "narration";
        let src_len = it.end - it.sta;
        // 解说段只有在真的有配音时才用「配音时长 + 留白」；没有配音的解说段退回原片区间时长，
        // 否则在 EndPaddingMs=0 时会生成 0 时长段（剪映里表现为空段/占位）。
        let has_voice = narr && it.audio.is_some() && it.audio_dur > 0.0;
        let target_sec = if has_voice { it.audio_dur + pad_sec } else { src_len };
        let raw_speed = if narr && src_len > 0.0 && target_sec > 0.0 { src_len / target_sec } else { 1.0 };
        let num13 = us(target_sec);
        let next_sta = req.items.get(i + 1).map(|x| x.sta);
        let (s_start, s_dur, t_dur, speed) = calc_sub_segment(it.sta, it.end, it.audio_dur, target_sec, raw_speed, next_sta);
        let _ = t_dur;
        let mat_id = {
            let p = item_path(i);
            video_mats
                .iter()
                .find(|(pp, nn, _)| pp == &p && *nn == narr)
                .map(|(_, _, id)| id.clone())
                .or_else(|| video_mats.first().map(|(_, _, id)| id.clone()))
                .unwrap_or_default()
        };
        let refs = json!([
            ids[i].canvas.clone(),
            ids[i].speed.clone(),
            ids[i].anim.clone(),
            ids[i].scm.clone(),
            ids[i].vs.clone()
        ]);
        // 该段视频的变速条目（原版 BuildSpeedEntry(speed_id, speed)，三档算出来的实际倍速）
        materials_speeds.push(build_speed_entry(&ids[i].speed, speed));
        // 主视频轨（静音）
        seg_main_video.push(build_video_segment(&new_id(), &mat_id, cursor, num13, us(s_start), us(s_dur), speed, 0.0, refs.clone()));
        // 原声轨（非解说段额外挂一条原声）
        if !narr {
            seg_orig_video.push(build_video_segment(&new_id(), &mat_id, cursor, num13, us(s_start), us(s_dur), speed, 1.0, refs.clone()));
        }
        if narr {
            if let Some(mid) = &audio_mat_ids[i] {
                let scm_a = format!("{}_a", ids[i].scm);
                let vs_a = format!("{}_a", ids[i].vs);
                let arefs = json!([
                    format!("{}_a", ids[i].speed),
                    ids[i].beat.clone(),
                    scm_a,
                    vs_a
                ]);
                seg_audio.push(build_audio_segment(&new_id(), mid, cursor, num13, 0, num13, arefs, 1.0));
            }
        }
        // 文本段（字数占比分配，原版 else 分支）
        let my_chunks: Vec<&Chunk> = chunks.iter().filter(|c| c.item == i).collect();
        if !my_chunks.is_empty() {
            let total_chars: usize = my_chunks.iter().map(|c| c.text.chars().count().max(1)).sum();
            let mut acc: u64 = 0;
            for c in &my_chunks {
                let frac = c.text.chars().count().max(1) as f64 / total_chars.max(1) as f64;
                let mut d = (num13 as f64 * frac).round() as u64;
                if d == 0 {
                    d = 1;
                }
                seg_text.push(build_text_segment(&new_id(), &c.mat_id, cursor + acc, d, json!([c.anim_id.clone()]), text_y));
                acc += d;
            }
        }
        cursor += num13;
    }

    // BGM 段：按原版循环铺满总长；原版 BuildDraftContent 用 DetectAudioSilences 裁掉曲首尾静音
    // （silencedetect=n=-35dB:d=4 → sStart=首静音结束? 实际取 list[0].Item1=开头静音段起点、list[last].Item2=末尾静音段终点）
    let total = cursor;
    if let (Some(aid), Some(bpath)) = (&bgm_aid, req.bgm) {
        let bgm_dur = if req.bgm_dur > 0.0 { req.bgm_dur } else { total as f64 / 1e6 };
        let (trim_start, trim_dur) = detect_bgm_trim(req.ffmpeg, bpath, bgm_dur).unwrap_or((0.0, bgm_dur));
        let s_start = us(trim_start);
        let bgm_us = us(trim_dur).max(1);
        let vol = 10f64.powf(cfg.bgm_volume_db as f64 / 20.0);
        let refs = json!([bgm_speed.clone(), bgm_beat.clone(), bgm_scm.clone(), bgm_vs.clone()]);
        let mut pos = 0u64;
        let mut remain = total;
        while remain > 0 {
            let d = remain.min(bgm_us);
            seg_bgm.push(build_audio_segment(&new_id(), aid, pos, d, s_start, bgm_us, refs.clone(), vol));
            pos += d;
            remain -= d;
        }
        let _ = bpath;
    }

    // 花字段（原版 BuildDraftContent 542-583：文案/动画/文本段 + 模板 mp3 音效段与音效素材）
    let mut seg_huazi_text: Vec<Value> = Vec::new();
    let mut seg_huazi_audio: Vec<Value> = Vec::new();
    for h in req.huazi.iter() {
        let text = h.text.trim();
        if text.is_empty() {
            continue;
        }
        let dur = (text.chars().count() as f64 / 4.0).max(0.5);
        let t_start = us(h.sta);
        let t_dur = us(dur).max(1);
        let fpath = match &h.font_path {
            Some(p) => p.to_string_lossy().to_string(),
            None => "C:/Windows/Fonts/msyh.ttc".to_string(),
        };
        let hz_mat = new_id();
        materials_texts.push(build_huazi_text_material(&hz_mat, text, &h.template, &fpath));
        let hz_anim = new_id();
        materials_anims.push(build_huazi_anim_entry(
            &hz_anim,
            h.template.in_chang.as_ref(),
            h.template.out_chang.as_ref(),
        ));
        seg_huazi_text.push(build_huazi_segment(
            &new_id(),
            &hz_mat,
            t_start,
            t_dur,
            json!([hz_anim]),
            h.template.position_x,
            h.template.position_y,
        ));
        if let Some(mp3) = &h.template.mp3_abs {
            if mp3.is_file() {
                let mut ad = sj_media::probe(req.ffprobe, mp3).map(|i| i.duration).unwrap_or(0.0);
                if ad <= 0.0 {
                    ad = 0.5;
                }
                let sfx_mat = new_id();
                materials_audios.push(build_audio_material(&sfx_mat, &mp3.to_string_lossy(), ad));
                let sfx_dur = us(ad).max(1);
                seg_huazi_audio.push(build_audio_segment(&new_id(), &sfx_mat, t_start, sfx_dur, 0, sfx_dur, json!([]), 1.0));
            }
        }
    }

    // 轨道（顺序同原版 BuildTracks：主视频 → 原声 → 字幕文本 → 花字文本 → 配音 → 花字音效 → BGM）
    let mut tracks: Vec<Value> = Vec::new();
    tracks.push(build_track(seg_main_video, "video", &new_id()));
    if !seg_orig_video.is_empty() {
        tracks.push(build_track(seg_orig_video, "video", &new_id()));
    }
    if !seg_text.is_empty() {
        tracks.push(build_track(seg_text, "text", &new_id()));
    }
    if !seg_huazi_text.is_empty() {
        tracks.push(build_track(seg_huazi_text, "text", &new_id()));
    }
    // 原版 BuildTracks 无条件加配音轨（即使空）
    tracks.push(build_track(seg_audio, "audio", &new_id()));
    if !seg_huazi_audio.is_empty() {
        tracks.push(build_track(seg_huazi_audio, "audio", &new_id()));
    }
    if !seg_bgm.is_empty() {
        tracks.push(build_track(seg_bgm, "audio", &new_id()));
    }

    let draft_id = new_id();
    let empty_mat_keys = [
        "ai_translates", "audio_balances", "audio_effects", "audio_fades", "audio_track_indexes",
        "chromas", "color_curves", "digital_humans", "drafts", "effects", "flowers", "green_screens",
        "handwrites", "hsl", "images", "log_color_wheels", "loudnesses", "manual_deformations", "masks",
        "material_colors", "multi_language_refs", "placeholders", "plugin_effects", "primary_color_wheels",
        "realtime_denoises", "shapes", "smart_crops", "smart_relights", "stickers", "tail_leaders",
        "text_templates", "time_marks", "transitions", "video_effects", "video_trackings",
        "vocal_beautifys",
    ];
    let mut materials = serde_json::Map::new();
    materials.insert("audios".into(), Value::Array(materials_audios.clone()));
    materials.insert("beats".into(), Value::Array(materials_beats));
    materials.insert("canvases".into(), Value::Array(materials_canvases));
    materials.insert("material_animations".into(), Value::Array(materials_anims));
    materials.insert("sound_channel_mappings".into(), Value::Array(materials_scm));
    materials.insert("speeds".into(), Value::Array(materials_speeds));
    materials.insert("texts".into(), Value::Array(materials_texts));
    materials.insert("videos".into(), Value::Array(materials_videos.clone()));
    materials.insert("vocal_separations".into(), Value::Array(materials_vs));
    for k in empty_mat_keys {
        materials.insert(k.into(), Value::Array(vec![]));
    }

    let draft = json!({
        "canvas_config": {"width": cw, "height": ch, "ratio": "original"},
        "color_space": 0,
        "config": {
            "adjust_max_index": 1,
            "attachment_info": [],
            "combination_max_index": 1,
            "export_range": null,
            "extract_audio_last_index": 1,
            "lyrics_recognition_id": "",
            "lyrics_sync": true,
            "lyrics_taskinfo": [],
            "maintrack_adsorb": true,
            "material_save_mode": 0,
            "multi_language_current": "none",
            "multi_language_list": [],
            "multi_language_main": "none",
            "multi_language_mode": "none",
            "original_sound_last_index": 1,
            "record_audio_last_index": 1,
            "sticker_max_index": 1,
            "subtitle_keywords_config": null,
            "subtitle_recognition_id": "",
            "subtitle_sync": true,
            "subtitle_taskinfo": [],
            "system_font_list": [],
            "video_mute": false,
            "zoom_info_params": null
        },
        "cover": null,
        "create_time": 0,
        "duration": total,
        "extra_info": null,
        "fps": 30.0,
        "free_render_index_mode_on": false,
        "group_container": null,
        "id": draft_id,
        "keyframe_graph_list": [],
        "keyframes": {
            "adjusts": [], "audios": [], "effects": [], "filters": [],
            "handwrites": [], "stickers": [], "texts": [], "videos": []
        },
        "last_modified_platform": build_platform(),
        "materials": Value::Object(materials),
        "mutable_config": null,
        "name": "",
        "new_version": "110.0.0",
        "platform": build_platform(),
        "relationships": [],
        "render_index_track_mode_on": true,
        "retouch_cover": null,
        "source": "default",
        "static_cover_image_path": "",
        "time_marks": null,
        "tracks": tracks,
        "update_time": 0,
        "version": 360000
    });

    std::fs::write(dir.join("draft_content.json"), serde_json::to_string(&draft)?)
        .context("写入 draft_content.json 失败")?;

    // ---- draft_meta_info.json
    let now_us = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_micros() as u64)
        .unwrap_or(0);
    let now_sec = now_us / 1_000_000;
    let meta = build_meta_info(req, &dir, &materials_videos, &materials_audios, total, now_us, now_sec);
    std::fs::write(dir.join("draft_meta_info.json"), serde_json::to_string(&meta)?)
        .context("写入 draft_meta_info.json 失败")?;

    // ---- 占位文件
    if !dir.join("draft_settings").exists() {
        let s = format!(
            "[General]\ndraft_create_time={now_sec}\ndraft_last_edit_time={now_sec}\nreal_edit_seconds=0\nreal_edit_keys=1\n"
        );
        std::fs::write(dir.join("draft_settings"), s).ok();
    }
    if !dir.join("draft_biz_config.json").exists() {
        std::fs::write(dir.join("draft_biz_config.json"), b"").ok();
    }
    if !dir.join("draft_agency_config.json").exists() {
        let agency = json!({"marterials": null, "use_converter": false, "video_resolution": req.video.width.min(req.video.height).max(1)});
        std::fs::write(dir.join("draft_agency_config.json"), serde_json::to_string(&agency)?).ok();
    }
    // ---- 封面图：优先用外部给的 jpg，否则按原版抽首帧
    let cover_out = dir.join("draft_cover.jpg");
    let mut cover_done = false;
    if let Some(c) = req.cover_jpg {
        if c.is_file() && std::fs::copy(c, &cover_out).is_ok() {
            cover_done = true;
        }
    }
    if !cover_done && !req.video.path.is_empty() {
        // 原版：ffmpeg -y -ss 0 -i <video> -vf scale=720:-2 -vframes 1 -q:v 3 draft_cover.jpg
        let st = std::process::Command::new(req.ffmpeg)
            .args([
                "-y",
                "-ss",
                "0",
                "-i",
                &req.video.path,
                "-vf",
                "scale=720:-2",
                "-vframes",
                "1",
                "-q:v",
                "3",
            ])
            .arg(&cover_out)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status();
        if !matches!(st, Ok(s) if s.success()) {
            // 抽帧失败不影响草稿本身（原版同样 try/catch 忽略）
        }
    }

    Ok(dir)
}

fn build_platform() -> Value {
    json!({
        "app_id": 3704,
        "app_source": "lv",
        "app_version": "5.9.0",
        "device_id": "d90e84564ba62b0eae81668627827d22",
        "hard_disk_id": "",
        "mac_address": "445ba41e698c0a02e596cc248bea4626",
        "os": "windows",
        "os_version": "10.0.19045"
    })
}

fn build_meta_info(
    req: &DraftReq<'_>,
    dir: &Path,
    videos: &[Value],
    audios: &[Value],
    total_us: u64,
    now_us: u64,
    now_sec: u64,
) -> Value {
    let mut mats: Vec<Value> = Vec::new();
    let mut total_size: u64 = 0;
    for v in videos {
        let path = v["path"].as_str().unwrap_or_default().to_string();
        let as_abs = Path::new(&path);
        let mut create_time = now_sec;
        let mut dur_us = v["duration"].as_u64().unwrap_or(0);
        let mut w = v["width"].as_u64().unwrap_or(0);
        let mut h = v["height"].as_u64().unwrap_or(0);
        if let Ok(md) = std::fs::metadata(as_abs) {
            total_size += md.len();
            if let Ok(ct) = md.created() {
                if let Ok(d) = ct.duration_since(std::time::UNIX_EPOCH) {
                    create_time = d.as_secs();
                }
            }
        }
        if dur_us == 0 {
            dur_us = us(req.video.duration);
            w = req.video.width as u64;
            h = req.video.height as u64;
        }
        mats.push(json!({
            "create_time": create_time,
            "duration": dur_us,
            "extra_info": Path::new(&path).file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default(),
            "file_Path": path,
            "height": h,
            "id": v["id"],
            "import_time": now_sec,
            "import_time_ms": now_us,
            "item_source": 1,
            "md5": "",
            "metetype": "video",
            "roughcut_time_range": {"duration": dur_us, "start": 0},
            "sub_time_range": {"duration": -1, "start": -1},
            "type": 0,
            "width": w
        }));
    }
    for a in audios {
        let path = a["path"].as_str().unwrap_or_default().to_string();
        let mut create_time = now_sec;
        let dur_us = a["duration"].as_u64().unwrap_or(0);
        if let Ok(md) = std::fs::metadata(Path::new(&path)) {
            total_size += md.len();
            if let Ok(ct) = md.created() {
                if let Ok(d) = ct.duration_since(std::time::UNIX_EPOCH) {
                    create_time = d.as_secs();
                }
            }
        }
        mats.push(json!({
            "create_time": create_time,
            "duration": dur_us,
            "extra_info": Path::new(&path).file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default(),
            "file_Path": path,
            "height": 0,
            "id": a["id"],
            "import_time": now_sec,
            "import_time_ms": now_us,
            "item_source": 1,
            "md5": "",
            "metetype": "music",
            "roughcut_time_range": {"duration": dur_us, "start": 0},
            "sub_time_range": {"duration": -1, "start": -1},
            "type": 0,
            "width": 0
        }));
    }
    let fold = path_fwd(&dir.to_string_lossy());
    let root = dir.parent().map(|p| path_fwd(&p.to_string_lossy())).unwrap_or_else(|| fold.clone());
    let dev = dir
        .components()
        .next()
        .map(|c| c.as_os_str().to_string_lossy().trim_end_matches(['\\', '/']).to_string())
        .unwrap_or_default();
    let draft_id = new_id();
    json!({
        "cloud_package_completed_time": "",
        "draft_cloud_capcut_purchase_info": "",
        "draft_cloud_last_action_download": false,
        "draft_cloud_materials": [],
        "draft_cloud_purchase_info": "",
        "draft_cloud_template_id": "",
        "draft_cloud_tutorial_info": "",
        "draft_cloud_videocut_purchase_info": "",
        "draft_cover": "draft_cover.jpg",
        "draft_deeplink_url": "",
        "draft_enterprise_info": {
            "draft_enterprise_extra": "", "draft_enterprise_id": "",
            "draft_enterprise_name": "", "enterprise_material": []
        },
        "draft_fold_path": fold,
        "draft_id": draft_id,
        "draft_is_ai_packaging_used": false,
        "draft_is_ai_shorts": false,
        "draft_is_ai_translate": false,
        "draft_is_article_video_draft": false,
        "draft_is_from_deeplink": "false",
        "draft_is_invisible": false,
        "draft_materials": [
            {"type": 0, "value": mats},
            {"type": 1, "value": []},
            {"type": 2, "value": []},
            {"type": 3, "value": []},
            {"type": 6, "value": []},
            {"type": 7, "value": []}
        ],
        "draft_materials_copied_info": [],
        "draft_name": req.name,
        "draft_new_version": "",
        "draft_removable_storage_device": dev,
        "draft_root_path": root,
        "draft_segment_extra_info": [],
        "draft_timeline_materials_size_": total_size,
        "draft_type": "",
        "tm_draft_cloud_completed": "",
        "tm_draft_cloud_modified": 0,
        "tm_draft_create": now_us,
        "tm_draft_modified": now_us,
        "tm_draft_removed": 0,
        "tm_duration": total_us
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg0() -> JianyingCfg {
        let mut c = JianyingCfg::default();
        c.use_bgm = false;
        c.end_padding_ms = 0;
        c
    }

    #[test]
    fn font_size_uses_index() {
        let mut c = cfg0();
        c.sub_font_size_index = 7; // 7+4 = 11
        assert_eq!(resolve_jy_font_size(&c), 11);
        c.sub_font_size_index = 0;
        c.sub_font_size = 12;
        assert_eq!(resolve_jy_font_size(&c), 12);
    }

    #[test]
    fn keyword_ranges_cover_text() {
        let kw = vec!["面包".to_string()];
        let src = "他不过是代买面包时选错了口味";
        let segs = find_keyword_segments(src, &kw);
        assert!(segs.iter().any(|(_, _, k)| *k));
        assert_eq!(segs.last().unwrap().1, src.chars().count());
    }

    #[test]
    fn export_writes_real_draft_fields() {
        let tmp = std::env::temp_dir().join(format!("sj_jy_test_{}", new_id()));
        std::fs::create_dir_all(&tmp).unwrap();
        let wav = tmp.join("v0.wav");
        std::fs::write(&wav, b"RIFF0000WAVE").unwrap();
        let items = vec![
            DraftItem {
                kind: "narration".into(),
                text: "第一句，第二句".into(),
                sta: 0.0,
                end: 4.0,
                audio: Some(wav.clone()),
                audio_dur: 1.5,
            },
            DraftItem {
                kind: "srt".into(),
                text: String::new(),
                sta: 4.0,
                end: 6.0,
                audio: None,
                audio_dur: 0.0,
            },
        ];
        let video = DraftVideo {
            path: tmp.join("source.mp4").to_string_lossy().to_string(),
            width: 1920,
            height: 1080,
            duration: 6.0,
        };
        let cfg = cfg0();
        let req = DraftReq {
            root: &tmp,
            name: "draft_a",
            cfg: &cfg,
            items: &items,
            video: &video,
            item_videos: None,
            bgm: None,
            bgm_dur: 0.0,
            cover_jpg: None,
            ffmpeg: Path::new("ffmpeg"),
            ffprobe: Path::new("ffprobe"),
            bag: None,
            huazi: &[],
            cover_video: None,
            cover_dur: 0.0,
        };
        let dir = export(&req).unwrap();
        let s = std::fs::read_to_string(dir.join("draft_content.json")).unwrap();
        let d: Value = serde_json::from_str(&s).unwrap();
        assert_eq!(d["canvas_config"]["width"], 1920);
        assert_eq!(d["canvas_config"]["height"], 1080);
        assert_eq!(d["materials"]["videos"].as_array().unwrap().len(), 2);
        assert_eq!(d["materials"]["audios"].as_array().unwrap().len(), 1);
        assert_eq!(d["materials"]["texts"].as_array().unwrap().len(), 2);
        let tracks = d["tracks"].as_array().unwrap();
        assert_eq!(tracks.len(), 4); // video + orig video + text + audio
        assert_eq!(tracks[0]["type"], "video");
        assert_eq!(tracks[1]["type"], "video");
        assert_eq!(tracks[2]["type"], "text");
        assert_eq!(tracks[3]["type"], "audio");
        assert_eq!(d["duration"], 3_500_000u64); // narration 1.5s + srt 2.0s
        let meta: Value = serde_json::from_str(&std::fs::read_to_string(dir.join("draft_meta_info.json")).unwrap()).unwrap();
        assert!(meta["draft_materials"][0]["value"].as_array().unwrap().len() >= 2);
        let _ = std::fs::remove_dir_all(&tmp);
    }
}