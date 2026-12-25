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
//!   * draft_meta_info.json：draft_materials 列表、创建/修改时间、总素材体积
//!   * 占位文件：draft_settings / draft_biz_config.json / draft_agency_config.json / draft_cover.jpg
//!
//! 未移植项（记录在 docs/功能对齐审计_20261225.md，后续 P1 补）：
//!   * 花字（BuildHuaziTextMaterial / BuildHuaziAnimationEntry / 花字音效轨）
//!   * 入场/出场动画（依赖原版资源包里的动画库 id，cfg 里只有索引）
//!   * 封面视频轨（原版 GenerateCoverVideoAsync）
//!   * 草稿加密（原版依赖本机剪映目录里的 lvve dll，取不到时原版本身也是写明文）

use anyhow::{Context, Result};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use crate::clips;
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
    pub video: &'a DraftVideo,
    /// BGM 文件（已按原版曲库选好）
    pub bgm: Option<&'a Path>,
    /// BGM 时长（秒）
    pub bgm_dur: f64,
    /// 草稿封面图（jpg）；为空时按原版逻辑用 ffmpeg 抽首帧
    pub cover_jpg: Option<&'a Path>,
    pub ffmpeg: &'a Path,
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
    let idx = cfg.sub_font_size_index;
    if idx > 0 {
        let n = idx + 4;
        if (5..=20).contains(&n) {
            n
        } else {
            12
        }
    } else if cfg.sub_font_size > 0 {
        cfg.sub_font_size
    } else {
        12
    }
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
fn build_text_material(id: &str, text: &str, cfg: &JianyingCfg, keywords: &[String]) -> Value {
    let jy_size = resolve_jy_font_size(cfg);
    let sub_font = "C:/Windows/Fonts/msyh.ttc";
    let sub_color = if cfg.sub_text_color.trim().is_empty() { "#FFFFFF" } else { cfg.sub_text_color.as_str() };
    let sub_border = if cfg.sub_border_color.trim().is_empty() { "#000000" } else { cfg.sub_border_color.as_str() };
    let kw_color = if cfg.kw_text_color.trim().is_empty() { "#FFFF00" } else { cfg.kw_text_color.as_str() };
    let kw_border = if cfg.kw_border_color.trim().is_empty() { "#000000" } else { cfg.kw_border_color.as_str() };
    let kw_size = if cfg.kw_font_size > 0 { cfg.kw_font_size } else { 12 };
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
        let sz = if *is_kw { kw_size } else { jy_size };
        let rgb = hex_rgb(c);
        let brgb = hex_rgb(bc);
        let mut st = json!({
            "fill": {"content": {"solid": {"color": rgb}}},
            "font": {"path": sub_font, "id": ""},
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
            top_font = sub_font.to_string();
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

    // 视频素材分组：video_path|mute / video_path|keep
    let vkey = |narr: bool| format!("{}|{}", path_fwd(&req.video.path), if narr { "mute" } else { "keep" });
    let mut video_mats: Vec<(String, String, bool)> = Vec::new(); // (key, mat_id, narr)
    for it in req.items.iter() {
        let narr = it.kind == "narration";
        let k = vkey(narr);
        if !video_mats.iter().any(|(kk, _, _)| kk == &k) {
            video_mats.push((k, new_id(), narr));
        }
    }

    let mut materials_videos: Vec<Value> = Vec::new();
    for (_, mid, _) in &video_mats {
        materials_videos.push(build_video_material(mid, req.video));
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
        materials_texts.push(build_text_material(&c.mat_id, &c.text, cfg, &keywords));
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
        materials_anims.push(build_anim_entry(&c.anim_id));
    }
    if let (Some(s), Some(b), Some(m), Some(v)) = (&bgm_speed, &bgm_beat, &bgm_scm, &bgm_vs) {
        materials_speeds.push(build_speed_entry(s, 1.0));
        materials_beats.push(build_beats_entry(b));
        materials_scm.push(build_scm_entry(m));
        materials_vs.push(build_vs_entry(v));
    }

    // 轨道段
    let mut seg_main_video: Vec<Value> = Vec::new();
    let mut seg_orig_video: Vec<Value> = Vec::new();
    let mut seg_text: Vec<Value> = Vec::new();
    let mut seg_audio: Vec<Value> = Vec::new();
    let mut seg_bgm: Vec<Value> = Vec::new();
    let mut cursor: u64 = 0;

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
        let mat_id = video_mats
            .iter()
            .find(|(k, _, _)| k == &vkey(narr))
            .map(|(_, id, _)| id.clone())
            .or_else(|| video_mats.first().map(|(_, id, _)| id.clone()))
            .unwrap_or_default();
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

    // BGM 段：按原版循环铺满总长（原版还会去掉曲首尾静音，这里先用整曲）
    let total = cursor;
    if let (Some(aid), Some(bpath)) = (&bgm_aid, req.bgm) {
        let bgm_dur = if req.bgm_dur > 0.0 { req.bgm_dur } else { total as f64 / 1e6 };
        let bgm_us = us(bgm_dur).max(1);
        let vol = 10f64.powf(cfg.bgm_volume_db as f64 / 20.0);
        let refs = json!([bgm_speed.clone(), bgm_beat.clone(), bgm_scm.clone(), bgm_vs.clone()]);
        let mut pos = 0u64;
        let mut remain = total;
        while remain > 0 {
            let d = remain.min(bgm_us);
            seg_bgm.push(build_audio_segment(&new_id(), aid, pos, d, 0, bgm_us, refs.clone(), vol));
            pos += d;
            remain -= d;
        }
        let _ = bpath;
    }

    // 轨道（顺序同原版 BuildTracks：主视频 → 原声 → 文本 → 配音 → BGM）
    let mut tracks: Vec<Value> = Vec::new();
    tracks.push(build_track(seg_main_video, "video", &new_id()));
    if !seg_orig_video.is_empty() {
        tracks.push(build_track(seg_orig_video, "video", &new_id()));
    }
    if !seg_text.is_empty() {
        tracks.push(build_track(seg_text, "text", &new_id()));
    }
    if !seg_audio.is_empty() {
        tracks.push(build_track(seg_audio, "audio", &new_id()));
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
            bgm: None,
            bgm_dur: 0.0,
            cover_jpg: None,
            ffmpeg: Path::new("ffmpeg"),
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