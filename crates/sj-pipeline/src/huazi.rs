//! 弹出花字匹配 —— 逐段移植原版 `JianyingExportHelper.MatchHuaziAsync`（L381-458）、
//! `LoadHuaziTemplates`（L306）、`LoadFonts`（L55）、`RefineHuaziStart`（L507）、`ComputeKeywordTime`（L528）。
//!
//! 直出页调用参数固定为 `fontMode=0, fixedFontName=null, timeRangeMode=2, endPaddingMs=0`：
//!   * `timeRangeMode=2` → 阈值 `double.MaxValue`（全片解说都送进提示词）
//!   * 花字模板来自资源包 `JyBag/tanchuhuazi.json`（mp3 在 `JyBag/audio/` 下）
//!   * 提示词里 `{{HUAZI_LIST}}` / `{{NARRATION}}` / `{{FONT_LIST}}` 与原文一致

use anyhow::Result;
use serde::Deserialize;
use std::path::{Path, PathBuf};

use crate::direct::{DirectItem, HuaziItem};

/// 原版 `HuaziAnimItem`（模板里的入场/出场动画）
#[derive(Debug, Clone, Deserialize, Default)]
pub struct HuaziAnimItem {
    #[serde(default)]
    pub anim_id: String,
    #[serde(default)]
    pub resource_id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub category_id: String,
    #[serde(default)]
    pub category_name: String,
    #[serde(default)]
    pub duration_ms: f64,
}

/// 原版 `HuaziTemplateItem`（字段与资源包 `tanchuhuazi.json` 一一对应）
#[derive(Debug, Clone, Deserialize, Default)]
pub struct HuaziTemplate {
    #[serde(default)]
    pub sort: i32,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub mp3_path: Vec<String>,
    #[serde(default)]
    pub in_chang: Option<HuaziAnimItem>,
    #[serde(default)]
    pub out_chang: Option<HuaziAnimItem>,
    #[serde(default)]
    pub font_size: f64,
    #[serde(default)]
    pub font_color: String,
    #[serde(default)]
    pub shadow_color: String,
    #[serde(default)]
    pub position_x: f64,
    #[serde(default)]
    pub position_y: f64,
    #[serde(default)]
    pub scene_details: String,
    #[serde(skip)]
    pub mp3_abs: Option<PathBuf>,
}

/// 原版 `ExportJianYingFontItem`
#[derive(Debug, Clone, Deserialize, serde::Serialize, Default)]
pub struct HuaziFontItem {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub local_path: String,
    #[serde(default)]
    pub target_path: String,
    #[serde(default)]
    pub synced: i32,
}

/// 剪映版花字匹配结果（原版 `HuaziResultItem` + 解析出的模板/字体）
#[derive(Debug, Clone, Default)]
pub struct HuaziMatched {
    pub text: String,
    pub sta: f64,
    pub template: HuaziTemplate,
    pub font_path: Option<PathBuf>,
}

/// 原版 `LoadFonts(resourcePackPath)`：读 `font.json` 全部字段（name/local_path/target_path）
pub fn load_font_items(bag: &Path) -> Vec<HuaziFontItem> {
    let p = bag.join("font.json");
    let Ok(txt) = std::fs::read_to_string(&p) else { return Vec::new() };
    serde_json::from_str::<Vec<HuaziFontItem>>(&txt).unwrap_or_default()
}

/// 原版 `ResolveFontByIndex`：index<=0 随机、>0 取 index-1、越界取第一个
pub fn resolve_font_by_index<'a>(fonts: &'a [HuaziFontItem], index: i32, rnd: &mut u64) -> Option<&'a HuaziFontItem> {
    if fonts.is_empty() {
        return None;
    }
    if index <= 0 {
        return Some(&fonts[(next_rand(rnd) as usize) % fonts.len()]);
    }
    let i = (index - 1) as usize;
    if i < fonts.len() {
        Some(&fonts[i])
    } else {
        fonts.first()
    }
}

/// 原版 `ResolveFontFilePath`：优先 LocalAppData 下的 target_path，其次资源包 local_path
pub fn resolve_font_file_path(font: &HuaziFontItem, bag: &Path) -> Option<PathBuf> {
    if !font.target_path.is_empty() {
        if let Some(local) = std::env::var_os("LOCALAPPDATA") {
            let p = PathBuf::from(local).join(font.target_path.replace('/', "\\"));
            if p.is_file() {
                return Some(p);
            }
        }
    }
    if !font.local_path.is_empty() {
        let rel = font.local_path.replace("剪映工程包/", "").replace('/', "\\");
        let p = bag.join(rel);
        if p.is_file() {
            return Some(p);
        }
    }
    None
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

/// 原版 `LoadHuaziTemplates(resourcePackPath)`：读 `tanchuhuazi.json`，给每个模板解析第一条 mp3 的绝对路径
pub fn load_templates(bag: &Path) -> Vec<HuaziTemplate> {
    let p = bag.join("tanchuhuazi.json");
    let Ok(txt) = std::fs::read_to_string(&p) else { return Vec::new() };
    let Ok(mut list) = serde_json::from_str::<Vec<HuaziTemplate>>(&txt) else { return Vec::new() };
    for t in list.iter_mut() {
        if let Some(first) = t.mp3_path.first() {
            let rel = first.replace('/', "\\");
            let abs = bag.join(rel);
            if abs.is_file() {
                t.mp3_abs = Some(abs);
            }
        }
    }
    list
}

/// 直出页 `templates.FirstOrDefault(t => !string.IsNullOrEmpty(t.mp3_abs_path))`：花字音效用的第一个带 mp3 的模板
pub fn first_sfx(templates: &[HuaziTemplate]) -> Option<PathBuf> {
    templates.iter().find_map(|t| t.mp3_abs.clone())
}

/// 原版 `LoadFonts(resourcePackPath)`：只取字体名列表（`{{FONT_LIST}}`）
pub fn load_fonts(bag: &Path) -> Vec<String> {
    let p = bag.join("font.json");
    let Ok(txt) = std::fs::read_to_string(&p) else { return Vec::new() };
    let Ok(v) = serde_json::from_str::<Vec<serde_json::Value>>(&txt) else { return Vec::new() };
    v.iter()
        .filter_map(|f| f.get("name").and_then(|x| x.as_str()).map(|s| s.to_string()))
        .collect()
}

#[derive(Debug, Clone)]
struct Narr {
    id: usize,
    sta: f64,
    end: f64,
    text: String,
    duration: f64,
}

#[derive(Debug, Clone, Deserialize, Default)]
struct HuaziResult {
    #[serde(default)]
    text: String,
    #[serde(default)]
    sta: f64,
    #[serde(default)]
    sort: i32,
    #[serde(default)]
    font: String,
}

fn round2(x: f64) -> f64 {
    (x * 100.0).round() / 100.0
}

/// 同 `task.rs::clean_json`：剥 ``` 围栏并截取首尾括号之间的 JSON
fn clean_json(raw: &str) -> String {
    let mut t = raw.trim().to_string();
    if t.starts_with("```") {
        if let Some(p) = t.find('\n') {
            t = t[p + 1..].to_string();
        }
        if let Some(p) = t.rfind("```") {
            t.truncate(p);
        }
    }
    let t = t.trim();
    let start = t.find(|c| c == '{' || c == '[');
    let end = t.rfind(|c| c == '}' || c == ']');
    match (start, end) {
        (Some(a), Some(b)) if b >= a => t[a..=b].to_string(),
        _ => t.to_string(),
    }
}

/// 原版 `RefineHuaziStart`：按花字文本回落到所在解说句，再用 `ComputeKeywordTime` 算精确弹出时刻
fn refine_huazi_start(narration: &[Narr], text: &str, sta: f64) -> f64 {
    let kw = text.trim();
    if narration.is_empty() || kw.is_empty() {
        return sta;
    }
    let list: Vec<&Narr> = narration.iter().filter(|n| !n.text.is_empty() && n.text.contains(kw)).collect();
    let hit: Option<&Narr> = if list.len() == 1 {
        Some(list[0])
    } else if list.is_empty() {
        narration.iter().find(|n| (n.sta - sta).abs() < 0.05)
    } else {
        list.iter().find(|n| (n.sta - sta).abs() < 0.05).copied().or(Some(list[0]))
    };
    match hit {
        Some(s) => compute_keyword_time(s, kw),
        None => sta,
    }
}

/// 原版 `ComputeKeywordTime`：sta + duration * IndexOf(kw) / text.Length
fn compute_keyword_time(s: &Narr, keyword: &str) -> f64 {
    if s.text.is_empty() || keyword.is_empty() {
        return s.sta;
    }
    let Some(bp) = s.text.find(keyword) else { return s.sta };
    let idx = s.text[..bp].chars().count() as f64;
    let total = s.text.chars().count() as f64;
    let dur = if s.duration > 0.0 { s.duration } else { s.end - s.sta };
    if dur <= 0.0 || total <= 0.0 {
        return s.sta;
    }
    s.sta + dur * idx / total
}

/// 原版 `MatchHuaziAsync` 的公共前半段：组装解说切片 → 提示词 → LLM → 解析 JSON
async fn ask_huazi(
    cfg: &sj_core::Config,
    model: &str,
    narration: &[Narr],
    templates: &[HuaziTemplate],
    font_names: &[String],
) -> Result<Vec<HuaziResult>> {
    let huazi_list: Vec<serde_json::Value> = templates
        .iter()
        .map(|t| serde_json::json!({"sort": t.sort, "name": t.name, "scene_details": t.scene_details}))
        .collect();
    let narr_json: Vec<serde_json::Value> = narration
        .iter()
        .map(|n| serde_json::json!({"id": n.id, "sta": n.sta, "end": n.end, "text": n.text}))
        .collect();
    let hl = serde_json::to_string(&huazi_list).unwrap_or_else(|_| "[]".into());
    let nj = serde_json::to_string(&narr_json).unwrap_or_else(|_| "[]".into());
    let fj = serde_json::to_string(font_names).unwrap_or_else(|_| "[]".into());
    let prompt = "你是短视频\"弹出花字\"的匹配专家。请根据解说字幕内容，挑选最适合做弹出花字的词语或短句，并为每个花字匹配一个花字模板。\n\n【花字模板列表】（sort=模板编号，name=模板名称，scene_details=适用场景说明）：\n{{HUAZI_LIST}}\n\n【解说字幕数据】（id=句id，sta=开始秒，end=结束秒，text=字幕文本）：\n{{NARRATION}}\n\n【可用字体列表】：\n{{FONT_LIST}}\n\n挑选要求：\n1. 花字的 text 必须是字幕原文中真实连续出现的文字片段（感叹词、关键动作、情绪爆发点、人名、数字等最适合）\n2. 从花字模板列表里为每个花字选一个最匹配的 sort 编号\n3. sta 填写该文字所在字幕片段的开始秒数\n4. font 从字体列表里选一个合适的字体名称（可选，没把握可省略）\n5. 全片挑选 3~8 个花字即可，宁缺毋滥\n6. 只返回JSON数组，每个元素格式为：{\"text\":\"花字文字\",\"sta\":开始秒,\"sort\":模板编号,\"font\":\"字体名\"}\n7. 不要输出任何解释、注释或多余文字，只要这个JSON数组";
    let final_prompt = prompt
        .replace("{{HUAZI_LIST}}", &hl)
        .replace("{{NARRATION}}", &nj)
        .replace("{{FONT_LIST}}", &fj);
    let o = sj_ai::ChatOpts {
        base: cfg.llm_base.clone(),
        key: cfg.llm_key.clone(),
        model: if model.trim().is_empty() { cfg.llm_model.clone() } else { model.to_string() },
        system: "你是短视频弹出花字的匹配专家，只返回 JSON 数组。".into(),
        user: final_prompt,
        temperature: 0.2,
    };
    let raw = sj_ai::chat(&o).await?;
    let c = clean_json(&raw);
    Ok(serde_json::from_str::<Vec<HuaziResult>>(&c).unwrap_or_default())
}

/// 原版 `MatchHuaziAsync` 的解说切片（`accumulated` 按各条目标时长累加）
fn build_narration(items: &[(bool, f64, f64, String, f64)], threshold: f64, end_padding_ms: f64) -> Vec<Narr> {
    let mut accumulated = 0.0f64;
    let mut narration: Vec<Narr> = Vec::new();
    for (i, (is_narr, sta0, end0, text, audio_dur)) in items.iter().enumerate() {
        let target_dur = if *is_narr { audio_dur + end_padding_ms / 1000.0 } else { end0 - sta0 };
        if *is_narr && !text.trim().is_empty() {
            let sta = round2(accumulated);
            if sta < threshold {
                narration.push(Narr {
                    id: i,
                    sta,
                    end: round2(accumulated + target_dur),
                    text: text.trim().to_string(),
                    duration: *audio_dur,
                });
            }
        }
        accumulated += target_dur;
    }
    narration
}

/// 直出页：`fontMode=0, fixedFontName=null, timeRangeMode=2, endPaddingMs=0`
pub async fn match_huazi(
    cfg: &sj_core::Config,
    model: &str,
    items: &[DirectItem],
    templates: &[HuaziTemplate],
    fonts: &[String],
) -> Result<Vec<HuaziItem>> {
    if templates.is_empty() {
        return Ok(Vec::new());
    }
    let flat: Vec<(bool, f64, f64, String, f64)> = items
        .iter()
        .map(|it| (it.kind == "narration", it.sta, it.end, it.text.clone(), it.audio_dur))
        .collect();
    let narration = build_narration(&flat, f64::MAX, 0.0);
    if narration.is_empty() {
        return Ok(Vec::new());
    }
    let results = ask_huazi(cfg, model, &narration, templates, fonts).await?;
    let mut out: Vec<HuaziItem> = Vec::new();
    for r in results {
        let sta = refine_huazi_start(&narration, &r.text, r.sta);
        if r.text.trim().is_empty() {
            continue;
        }
        out.push(HuaziItem { text: r.text.trim().to_string(), sta });
    }
    Ok(out)
}

/// 剪映版：原版 `JianyingExportHelper.MatchHuaziFromConfigAsync` + `MatchHuaziAsync`（完整版）：
///   * `fontSel`（cfg.huazi_font_index）：<=1 → fontMode=fontSel（0 随机 / 1 AI 选）；>=2 → fontMode=2 + 固定字体 fonts[fontSel-2].name
///   * `timeMode`（cfg.huazi_time_index）：0 → 前 60s；1 → 前 180s；其它 → 全片
///   * 返回带模板与字体绝对路径的花字（`HuaziMatched`），供 `jianying_draft` 写花字材料/动画/音效轨
pub async fn match_huazi_jianying(
    cfg: &sj_core::Config,
    model: &str,
    items: &[crate::jianying_draft::DraftItem],
    templates: &[HuaziTemplate],
    fonts: &[HuaziFontItem],
    bag: &Path,
    font_sel: i32,
    time_mode: i32,
    end_padding_ms: i32,
) -> Result<Vec<HuaziMatched>> {
    if templates.is_empty() {
        return Ok(Vec::new());
    }
    let font_sel = if font_sel < 0 { 0 } else { font_sel };
    let font_mode = if font_sel <= 1 { font_sel } else { 2 };
    let fixed_font_name: Option<String> = if font_sel >= 2 {
        fonts.get((font_sel - 2) as usize).map(|f| f.name.clone())
    } else {
        None
    };
    let threshold = match time_mode {
        1 => 180.0,
        0 => 60.0,
        _ => f64::MAX,
    };
    let flat: Vec<(bool, f64, f64, String, f64)> = items
        .iter()
        .map(|it| (it.kind == "narration", it.sta, it.end, it.text.clone(), it.audio_dur))
        .collect();
    let narration = build_narration(&flat, threshold, end_padding_ms as f64);
    if narration.is_empty() {
        return Ok(Vec::new());
    }
    let font_names: Vec<String> = fonts.iter().map(|f| f.name.clone()).collect();
    let results = ask_huazi(cfg, model, &narration, templates, &font_names).await?;
    let mut rnd: u64 = 0;
    let mut out: Vec<HuaziMatched> = Vec::new();
    for r in results {
        let Some(tpl) = templates.iter().find(|t| t.sort == r.sort).cloned() else { continue };
        let font = resolve_huazi_font(fonts, font_mode, &r.font, fixed_font_name.as_deref(), &mut rnd);
        let font_path = font.and_then(|f| resolve_font_file_path(f, bag));
        let sta = refine_huazi_start(&narration, &r.text, r.sta);
        out.push(HuaziMatched { text: r.text.trim().to_string(), template: tpl, font_path, sta });
    }
    Ok(out)
}

/// 剪映版 `ResolveHuaziFont`（fontMode：0 随机 / 1 用 AI 给的字体名 / 2 固定字体名）
fn resolve_huazi_font<'a>(
    fonts: &'a [HuaziFontItem],
    font_mode: i32,
    ai_font_name: &str,
    fixed_font_name: Option<&str>,
    rnd: &mut u64,
) -> Option<&'a HuaziFontItem> {
    if font_mode == 2 {
        if let Some(name) = fixed_font_name {
            if !name.is_empty() {
                return fonts.iter().find(|f| f.name == name).or_else(|| fonts.first());
            }
        }
    }
    if font_mode == 1 && !ai_font_name.is_empty() {
        if let Some(f) = fonts.iter().find(|f| f.name == ai_font_name) {
            return Some(f);
        }
    }
    if !fonts.is_empty() {
        return Some(&fonts[(next_rand(rnd) as usize) % fonts.len()]);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn n(id: usize, sta: f64, end: f64, text: &str, dur: f64) -> Narr {
        Narr { id, sta, end, text: text.into(), duration: dur }
    }

    #[test]
    fn refine_start_accepts_prefix_utf16_units() {
        // 原版 `IndexOf` 是 UTF-16 下标、`Length` 是 UTF-16 长度；BMP 中文两者一致
        let ns = vec![n(0, 10.0, 13.0, "前面好你好呀", 3.0)];
        // "你好" 起始 char 下标 3，总长 6 → 10 + 3*3/6 = 11.5
        assert!((refine_huazi_start(&ns, "你好", 0.0) - 11.5).abs() < 1e-9);
        // 找不到文本时回落原 sta
        assert_eq!(refine_huazi_start(&ns, "不存在", 7.7), 7.7);
    }

    #[test]
    fn refine_start_by_sta_when_multiple_or_none() {
        let ns = vec![
            n(0, 0.0, 2.0, "好戏开场", 2.0),
            n(1, 2.0, 4.0, "真的好戏", 2.0),
        ];
        // 两条都含 "好戏"：取 sta 接近 2.0 的那条 → 2.0 + 2*2/4 = 3.0
        assert!((refine_huazi_start(&ns, "好戏", 2.0) - 3.0).abs() < 1e-9);
        // 都不含："绝对" 找不到 → 回落 sta 匹配（按 sta 取句但文本不含 → 返回句 sta）
        assert_eq!(refine_huazi_start(&ns, "绝对", 5.0), 5.0);
    }
}