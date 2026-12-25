//! 短剧/影视解说深度能力核心（逐函数对齐原版 `XinRuiSuJianAI.Views\DuanJuJieshuo.cs`）。
//!
//! 已移植的确定性逻辑（无 IO，可单测）：
//!   * `parse_scene_groups` / `clean_json` / `clean_json_object`            —— 原版 `ParseSceneGroups` / `CleanJson` / `CleanJsonObject`
//!   * `parse_time_seconds`                                                  —— 原版 `ParseTimeSeconds`（MM:SS / HH:MM:SS）
//!   * `split_event_text`                                                    —— 原版 `SplitEventText`（拆 `[人物]台词[画面:]描述`）
//!   * `build_scenes_from_groups`                                            —— 原版 `BuildScenesFromGroups`
//!   * `build_scenes_from_srt` / `find_group_at`                             —— 原版 `BuildScenesFromSrt` / `AddHua` / `FindGroupAt`
//!   * `parse_juqing` / `parse_kandian_list` / `format_kandian_list`         —— 原版 `AnalyzeScenesJuqingAsync` 解析部分
//!   * `build_compress_desc`                                                 —— 原版 `BuildCompressDesc`（压缩档位描述）
//!
//! 提示词原文：`prompts/duanju/DuanJuVideoFenxi.txt`、`DuanjuFenxiJuqing.txt`、`DuanjuRanjian.txt`、
//! `DuanjuXuanzeJingtou.txt`、`DuanjuSendWen.txt`、`DuanjuShenheWenan*.txt`、`DuanjuGouXueKaitou.txt`、
//! `DuanjuKaitouGaoguang.txt`（`crate::prompts` 中已暴露为常量）。

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::Path;

/// 原版 `DuanjuSceneGroupResult`：AI 返回的场景分组。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SceneGroupRaw {
    #[serde(default)]
    pub scene: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub start: String,
    #[serde(default)]
    pub end: String,
    #[serde(default)]
    pub events: Vec<EventRaw>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct EventRaw {
    #[serde(default)]
    pub sta: String,
    #[serde(default)]
    pub end: String,
    #[serde(default, rename = "type")]
    pub kind: String,
    #[serde(default)]
    pub text: String,
}

/// 原版 `DuanjuEventModel`（秒数已换算）
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct DuanjuEvent {
    pub sta: f64,
    pub end: f64,
    #[serde(rename = "type")]
    pub kind: String,
    pub text: String,
}

/// 原版 `DuanjuSceneGroupModel`
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SceneGroup {
    pub id: i32,
    #[serde(rename = "SceneName")]
    pub scene_name: String,
    #[serde(rename = "Description")]
    pub description: String,
    pub sta: f64,
    pub end: f64,
    #[serde(rename = "Events")]
    pub events: Vec<DuanjuEvent>,
}

/// 原版 `DuanjuSceneModel`（子片段/场景行）
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct DuanjuScene {
    pub id: i32,
    #[serde(rename = "GroupId")]
    pub group_id: i32,
    pub title: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub sta: f64,
    pub end: f64,
    pub text: String,
    pub hua: String,
}

/// 原版 `JuqingData`
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct JuqingData {
    pub fenxi_juqing: String,
    pub kandian_list: Vec<String>,
    pub kandian_data: String,
    pub jianjia_json: String,
    pub jiewei_text: String,
}

fn round2(x: f64) -> f64 {
    (x * 100.0).round() / 100.0
}

/// 原版 `CleanJson`：去 markdown 代码块包裹后截取首个 `[` 到末个 `]`。
pub fn clean_json(content: &str) -> String {
    let mut t = content.trim();
    if let Some(rest) = t.strip_prefix("```json") {
        t = rest;
    } else if let Some(rest) = t.strip_prefix("```") {
        t = rest;
    }
    if let Some(rest) = t.strip_suffix("```") {
        t = rest;
    }
    let t = t.trim();
    match (t.find('['), t.rfind(']')) {
        (Some(a), Some(b)) if b > a => t[a..=b].to_string(),
        _ => t.to_string(),
    }
}

/// 原版 `CleanJsonObject`：去 markdown 代码块包裹后截取首个 `{` 到末个 `}`。
pub fn clean_json_object(content: &str) -> String {
    let mut t = content.trim();
    if let Some(rest) = t.strip_prefix("```json") {
        t = rest;
    } else if let Some(rest) = t.strip_prefix("```") {
        t = rest;
    }
    if let Some(rest) = t.strip_suffix("```") {
        t = rest;
    }
    let t = t.trim();
    match (t.find('{'), t.rfind('}')) {
        (Some(a), Some(b)) if b > a => t[a..=b].to_string(),
        _ => t.to_string(),
    }
}

/// 原版 `ParseTimeSeconds`：`MM:SS`、`HH:MM:SS` 或纯秒；非法片段按 0 计。
pub fn parse_time_seconds(time: &str) -> f64 {
    let time = time.trim();
    if time.is_empty() {
        return 0.0;
    }
    let mut acc = 0.0;
    for part in time.split(':') {
        let v: f64 = part.trim().parse().unwrap_or(0.0);
        acc = acc * 60.0 + v;
    }
    acc
}

/// 原版 `JsonConvert.ToString` 语义：字符串取原文，其它取 JSON 文本。
fn json_text(v: &Value) -> String {
    match v {
        Value::Null => String::new(),
        Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}

/// 原版 `ParseKandianList`
pub fn parse_kandian_list(v: Option<&Value>) -> Vec<String> {
    let mut out = Vec::new();
    match v {
        None | Some(Value::Null) => {}
        Some(Value::Array(arr)) => {
            for it in arr {
                let s = json_text(it);
                if !s.trim().is_empty() {
                    out.push(s.trim().to_string());
                }
            }
        }
        Some(other) => {
            let s = json_text(other);
            if !s.trim().is_empty() {
                out.push(s.trim().to_string());
            }
        }
    }
    out
}

/// 原版 `FormatKandianList`：`1. xxx\n2. yyy`
pub fn format_kandian_list(list: &[String]) -> String {
    list.iter()
        .enumerate()
        .map(|(i, k)| format!("{}. {}", i + 1, k))
        .collect::<Vec<_>>()
        .join("\n")
}

/// 原版 `AnalyzeScenesJuqingAsync` 的响应解析（`fenxi_juqing`/`kandian_data`/`jianjia_json`/`jiewei_text`）。
pub fn parse_juqing(content: &str) -> Result<JuqingData, String> {
    let cleaned = clean_json_object(content);
    let v: Value = serde_json::from_str(&cleaned).map_err(|e| format!("剧情分析 JSON 解析失败: {e}"))?;
    let list = parse_kandian_list(v.get("kandian_data"));
    Ok(JuqingData {
        fenxi_juqing: json_text(v.get("fenxi_juqing").unwrap_or(&Value::Null)),
        kandian_data: format_kandian_list(&list),
        kandian_list: list,
        jianjia_json: json_text(v.get("jianjia_json").unwrap_or(&Value::Null)),
        jiewei_text: json_text(v.get("jiewei_text").unwrap_or(&Value::Null)),
    })
}

/// 原版 `ParseSceneGroups`：AI 返回 JSON 数组 → 场景分组（空/解析失败返回 None）。
pub fn parse_scene_groups(content: &str) -> Option<Vec<SceneGroup>> {
    let cleaned = clean_json(content);
    let list: Vec<SceneGroupRaw> = serde_json::from_str(&cleaned).ok()?;
    if list.is_empty() {
        return None;
    }
    let mut out = Vec::with_capacity(list.len());
    for (i, item) in list.into_iter().enumerate() {
        let name = if item.scene.trim().is_empty() {
            "（未命名场景）".to_string()
        } else {
            item.scene.trim().to_string()
        };
        let desc = if item.description.trim().is_empty() {
            String::new()
        } else {
            item.description.trim().to_string()
        };
        let events = item
            .events
            .into_iter()
            .map(|e| DuanjuEvent {
                sta: parse_time_seconds(&e.sta),
                end: parse_time_seconds(&e.end),
                kind: e.kind,
                text: e.text,
            })
            .collect();
        out.push(SceneGroup {
            id: i as i32 + 1,
            scene_name: name,
            description: desc,
            sta: parse_time_seconds(&item.start),
            end: parse_time_seconds(&item.end),
            events,
        });
    }
    Some(out)
}

/// 原版 `SplitEventText`：拆 `[人物]台词[画面:]画面描述` → (台词, 画面描述)。
pub fn split_event_text(raw: &str) -> (String, String) {
    if raw.trim().is_empty() {
        return (String::new(), String::new());
    }
    let mut line_part = raw;
    let mut hua_desc = "";
    if let Some(pos) = raw.find("[画面") {
        line_part = &raw[..pos];
        hua_desc = &raw[pos..];
    }
    if !hua_desc.is_empty() {
        let mut t = hua_desc.trim();
        if let Some(rest) = t.strip_prefix("[画面") {
            t = rest;
            t = t.trim_start_matches(|c| matches!(c, ':' | '：' | ']' | ' ' | '\t'));
        }
        hua_desc = t.trim();
    }
    let mut t = line_part.trim();
    if t.starts_with('[') {
        if let Some(pos) = t.find(']') {
            t = t[pos + 1..].trim();
        }
    }
    (t.to_string(), hua_desc.to_string())
}

/// 原版 `BuildScenesFromGroups`
pub fn build_scenes_from_groups(groups: &[SceneGroup]) -> Vec<DuanjuScene> {
    let mut out = Vec::new();
    let mut id = 1;
    for g in groups {
        if g.events.is_empty() {
            out.push(DuanjuScene {
                id,
                group_id: g.id,
                title: g.scene_name.clone(),
                kind: "hua".into(),
                sta: g.sta,
                end: g.end,
                text: String::new(),
                hua: g.description.clone(),
            });
            id += 1;
            continue;
        }
        for ev in &g.events {
            if !(ev.sta >= ev.end) {
                let is_hua = ev.kind.eq_ignore_ascii_case("hua");
                let (line, hua_desc) = split_event_text(&ev.text);
                out.push(DuanjuScene {
                    id,
                    group_id: g.id,
                    title: g.scene_name.clone(),
                    kind: if is_hua { "hua".into() } else { "srt".into() },
                    sta: ev.sta,
                    end: ev.end,
                    text: if is_hua { String::new() } else { line },
                    hua: if hua_desc.trim().is_empty() { g.description.clone() } else { hua_desc },
                });
                id += 1;
            }
        }
    }
    out
}

/// 原版 `FindGroupAt`：命中区间 [sta,end] 直接返回，否则取端点最近的分组。
pub fn find_group_at<'a>(seconds: f64, groups: &'a [SceneGroup]) -> Option<&'a SceneGroup> {
    if groups.is_empty() {
        return None;
    }
    for g in groups {
        if seconds >= g.sta && seconds <= g.end {
            return Some(g);
        }
    }
    let mut best: Option<&SceneGroup> = None;
    let mut min = f64::MAX;
    for g in groups {
        let d = (seconds - g.sta).abs().min((seconds - g.end).abs());
        if d < min {
            min = d;
            best = Some(g);
        }
    }
    best
}

#[allow(clippy::too_many_arguments)]
fn add_hua(out: &mut Vec<DuanjuScene>, sta: f64, end: f64, g: Option<&SceneGroup>, id: &mut i32) {
    if end - sta < 0.01 {
        return;
    }
    out.push(DuanjuScene {
        id: *id,
        group_id: g.map(|x| x.id).unwrap_or(0),
        title: g.map(|x| x.scene_name.clone()).unwrap_or_default(),
        kind: "hua".into(),
        sta: round2(sta),
        end: round2(end),
        text: String::new(),
        hua: g.map(|x| x.description.clone()).unwrap_or_default(),
    });
    *id += 1;
}

/// 原版 `BuildScenesFromSrt` + `AddHua`：以识别出的字幕为骨架，空隙 ≥0.4s 补画面段。
pub fn build_scenes_from_srt(srt: &[(f64, f64, String)], groups: &[SceneGroup]) -> Vec<DuanjuScene> {
    let mut out = Vec::new();
    if srt.is_empty() {
        return out;
    }
    let mut items: Vec<&(f64, f64, String)> = srt.iter().collect();
    items.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
    let mut total_end = items.last().map(|x| x.1).unwrap_or(0.0);
    if let Some(mx) = groups.iter().map(|g| g.end).fold(None, |a: Option<f64>, x| Some(a.map_or(x, |v| v.max(x)))) {
        total_end = total_end.max(mx);
    }
    let mut id = 1;
    if items[0].0 >= 0.4 {
        add_hua(&mut out, 0.0, items[0].0, find_group_at(items[0].0 / 2.0, groups), &mut id);
    }
    for i in 0..items.len() {
        let (st, en, tx) = items[i];
        let g = find_group_at(*st, groups);
        out.push(DuanjuScene {
            id,
            group_id: g.map(|x| x.id).unwrap_or(0),
            title: g.map(|x| x.scene_name.clone()).unwrap_or_default(),
            kind: "srt".into(),
            sta: round2(*st),
            end: round2(*en),
            text: tx.clone(),
            hua: g.map(|x| x.description.clone()).unwrap_or_default(),
        });
        id += 1;
        if i + 1 < items.len() {
            let end_time = *en;
            let next_start = items[i + 1].0;
            if next_start - end_time >= 0.4 {
                add_hua(&mut out, end_time, next_start, find_group_at((end_time + next_start) / 2.0, groups), &mut id);
            }
        } else if total_end - *en >= 0.4 {
            add_hua(&mut out, *en, total_end, find_group_at(total_end - 0.01, groups), &mut id);
        }
    }
    out
}

/// 原版 `BuildCompressDesc`：压缩档位描述（供 `DuanjuXuanzeJingtou` 提示词使用）。
pub fn build_compress_desc(mode: &str) -> &'static str {
    match mode {
        "auto" => "自动精简剧情：由你判断保留量，通常应保留约50%~60%的剧情内容（keep_ids 数量约为输入子片段总数的50%~60%），从核心冲突点切入，跳过铺垫性前因与冗余支线，只保留主线冲突推进与关键高光；以完整台词为单位取舍，绝不从一句话中间切断，也绝不允许把全部子片段都保留。",
        "30" | "to30" => "精简到约30%：只保留最核心的剧情骨架与关键冲突，删减冗余对话、支线与过渡；以完整台词为单位取舍，绝不从一句话中间切断。",
        "50" | "to50" => "精简到约50%：保留核心剧情与重要细节，删减冗余与次要支线；以完整台词为单位取舍，绝不从一句话中间切断。",
        "80" | "to80" => "精简到约80%：适当删减冗余与过渡片段，保留绝大部分剧情；以完整台词为单位取舍，绝不从一句话中间切断。",
        "retell" => "自动重述剧情：对正片画面进行重述式重排，可删除冗余支线、铺垫与拖节奏片段，也可打乱画面顺序（把最高能、最能钩住观众的片段前置，再按因果/情绪重排）。重排后的片段直接连播时（暂无解说），整个剧情节奏必须完整、流畅、连贯，让观众不依赖解说也能看懂前因后果。硬性约束：1. 每个子片段 id 只能出现一次，绝不重复保留同一个画面；2. 以完整台词为单位取舍，绝不从一句话中间切断，对话不能断；3. 不得东一个画面、西一个画面地乱跳，相邻保留片段之间必须有时间或因果衔接，直接播放原片要连续。",
        _ => "不精简：保留全部片段。",
    }
}

/// 原版 `AnalyzeScenesJuqingAsync` 的输入：场景数组 JSON（`[{id,title,type,sta,end,text,hua}]`）。
pub fn scenes_input_json(scenes: &[DuanjuScene]) -> String {
    serde_json::to_string(scenes).unwrap_or_else(|_| "[]".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn time_and_clean_json() {
        assert_eq!(parse_time_seconds("01:23"), 83.0);
        assert_eq!(parse_time_seconds("1:02:03"), 3723.0);
        assert_eq!(parse_time_seconds("12.5"), 12.5);
        assert_eq!(clean_json("```json\n[{\"a\":1}]\n```"), "[{\"a\":1}]");
        assert_eq!(clean_json_object("先说两句 {\"x\":1} 结束"), "{\"x\":1}");
    }

    #[test]
    fn split_event_text_matches_original() {
        let (line, hua) = split_event_text("[张猛]你再唱[画面:]张猛攥紧拳头，神情愤怒");
        assert_eq!(line, "你再唱");
        assert_eq!(hua, "张猛攥紧拳头，神情愤怒");
        let (line, hua) = split_event_text("[画面:]一个男人护住小女孩");
        assert_eq!(line, "");
        assert_eq!(hua, "一个男人护住小女孩");
    }

    #[test]
    fn parse_groups_and_build_scenes() {
        let raw = r#"```json
        [{"scene":"餐厅","description":"灯光昏暗","start":"00:01","end":"00:10","events":[
          {"sta":"00:01","end":"00:04","type":"srt","text":"[李娜]你回来了[画面:]李娜推门"},
          {"sta":"00:04","end":"00:06","type":"hua","text":"[画面:]镜头特写项链"},
          {"sta":"00:05","end":"00:05","type":"srt","text":"无效事件"}
        ]}]
        ```"#;
        let groups = parse_scene_groups(raw).unwrap();
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].scene_name, "餐厅");
        let scenes = build_scenes_from_groups(&groups);
        assert_eq!(scenes.len(), 2);
        assert_eq!(scenes[0].kind, "srt");
        assert_eq!(scenes[0].text, "你回来了");
        assert_eq!(scenes[0].hua, "李娜推门");
        assert_eq!(scenes[1].kind, "hua");
        assert_eq!(scenes[1].text, "");
        assert_eq!(scenes[1].hua, "镜头特写项链");
    }

    #[test]
    fn srt_scenes_fill_hua_gaps() {
        let groups = vec![SceneGroup {
            id: 1,
            scene_name: "客厅".into(),
            description: "客厅".into(),
            sta: 0.0,
            end: 10.0,
            events: vec![],
        }];
        let srt = vec![(1.0, 3.0, "你好".to_string()), (5.0, 9.0, "再见".to_string())];
        let scenes = build_scenes_from_srt(&srt, &groups);
        // 0-1 前置画面 + 1-3 字幕 + 3-5 间隙画面 + 5-9 字幕 + 9-10 尾画面
        assert_eq!(scenes.len(), 5);
        assert_eq!(scenes[0].kind, "hua");
        assert_eq!((scenes[0].sta, scenes[0].end), (0.0, 1.0));
        assert_eq!(scenes[1].kind, "srt");
        assert_eq!(scenes[2].kind, "hua");
        assert_eq!((scenes[2].sta, scenes[2].end), (3.0, 5.0));
        assert_eq!(scenes[4].kind, "hua");
        assert_eq!((scenes[4].sta, scenes[4].end), (9.0, 10.0));
        assert!(scenes.iter().all(|s| s.group_id == 1));
        assert!(scenes.iter().all(|s| s.title == "客厅"));
    }

    #[test]
    fn parse_juqing_fields() {
        let raw = "```json\n{\"fenxi_juqing\":\"完整剧情\",\"kandian_data\":[\"高光1\",\"高光2\",\"高光3\"],\"jianjia_json\":\"剪辑顺序\",\"jiewei_text\":\"看全集\"}\n```";
        let j = parse_juqing(raw).unwrap();
        assert_eq!(j.fenxi_juqing, "完整剧情");
        assert_eq!(j.kandian_list.len(), 3);
        assert_eq!(j.kandian_data, "1. 高光1\n2. 高光2\n3. 高光3");
        assert_eq!(j.jianjia_json, "剪辑顺序");
        assert_eq!(j.jiewei_text, "看全集");
    }
}
// ──────────────────────────── 异步阶段（对照原版 ParseVideoAsync / AnalyzeScenesJuqingAsync）────────────────────────────

async fn llm_text(cfg: &sj_core::Config, model: &str, system: &str, user: String, temperature: f32) -> Result<String, String> {
    let o = sj_ai::ChatOpts {
        base: cfg.llm_base.clone(),
        key: cfg.llm_key.clone(),
        model: if model.trim().is_empty() { cfg.llm_model.clone() } else { model.to_string() },
        system: system.to_string(),
        user,
        temperature,
    };
    sj_ai::chat(&o).await.map_err(|e| format!("{e:#}"))
}

/// 原版 `ParseVideoAsync` 的 AI 部分：可选拼接识别字幕 → 多模态识别视频 → `ParseSceneGroups`。
pub async fn recognize_scene_groups(
    model_code: &str,
    api_key: &str,
    video: &Path,
    srt_text: Option<&str>,
) -> anyhow::Result<Vec<SceneGroup>> {
    let mut prompt = crate::prompts::DUANJU_VIDEO_FENXI.to_string();
    if let Some(s) = srt_text {
        if !s.trim().is_empty() {
            prompt.push_str("\n\n【识别字幕（SRT）】\n");
            prompt.push_str(s);
        }
    }
    let content = sj_ai::fenxi_video_file(model_code, api_key, video, &prompt).await?;
    let groups = parse_scene_groups(&content).ok_or_else(|| anyhow::anyhow!("视频识别结果解析失败。"))?;
    Ok(groups)
}

/// 原版 `AnalyzeScenesJuqingAsync`：场景 JSON + `DuanjuFenxiJuqing` 提示词 → 解析剧情分析。
pub async fn analyze_juqing_llm(cfg: &sj_core::Config, model: &str, scenes: &[DuanjuScene]) -> Result<JuqingData, String> {
    if scenes.is_empty() {
        return Ok(JuqingData::default());
    }
    let user = format!(
        "{}\n【场景数据（JSON）】\n{}",
        crate::prompts::DUANJU_FENXI_JUQING,
        scenes_input_json(scenes)
    );
    let raw = llm_text(cfg, model, "你是一名资深短剧内容分析师，只输出 JSON。", user, 0.3).await?;
    parse_juqing(&raw)
}
