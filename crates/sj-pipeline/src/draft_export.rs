//! 工具页「导出剪映草稿」（原版 `XinRuiSuJianAI.Gongju\ToolsJianyingExport.cs`）
//!
//! 行为逐条对齐原版：
//! - 扫描草稿根目录的子文件夹，按修改时间**倒序**，每个草稿卡片记名称 / `MM-dd HH:mm` / 是否有 `draft_content.json`；
//! - 解析 `draft_content.json`：`materials.videos` 的 `id → path`，再取 `tracks[type=="video"].segments`
//!   的 `material_id` 与 `source_timerange.{start,duration}`（单位微秒）；
//! - 逐片段 `-ss 起点 -t 时长 -c:v libx264 -preset veryfast -crf 18 -c:a aac -avoid_negative_ts make_zero`
//!   输出到 `<导出目录>\<草稿名>_export\segment_0001.mp4`；
//! - 时长 < 0.1s 的片段跳过（原版直接 continue，不计入成败），源文件不存在的计入失败。

use anyhow::{Context, Result};
use serde::Serialize;
use std::path::{Path, PathBuf};

/// 扫描出来的一个草稿
#[derive(Debug, Clone, Serialize)]
pub struct DraftInfo {
    pub name: String,
    pub path: String,
    /// 卡片上显示的时间，原版格式 `MM-dd HH:mm`
    pub time: String,
    pub has_content: bool,
}

/// 草稿里主轨道的一个视频片段
#[derive(Debug, Clone, PartialEq)]
pub struct Segment {
    pub video_path: String,
    pub start_us: i64,
    pub duration_us: i64,
}

/// 一次导出的结果
#[derive(Debug, Clone, Serialize)]
pub struct ExportReport {
    pub out_dir: String,
    /// 解析出的片段总数（含被跳过的过短片段）
    pub total: usize,
    pub success: usize,
    pub fail: usize,
    pub outputs: Vec<String>,
    pub errors: Vec<String>,
}

/// 扫描草稿根目录（原版 ScanDraftsBtn_Click）
pub fn scan_drafts(dir: &Path) -> Result<Vec<DraftInfo>> {
    if !dir.exists() {
        anyhow::bail!("剪映草稿目录不存在，请检查路径。");
    }
    let mut rows: Vec<(u128, DraftInfo)> = Vec::new();
    for e in std::fs::read_dir(dir).with_context(|| format!("读取目录失败：{}", dir.display()))? {
        let e = match e {
            Ok(v) => v,
            Err(_) => continue,
        };
        let p = e.path();
        if !p.is_dir() {
            continue;
        }
        let ms = std::fs::metadata(&p)
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_millis())
            .unwrap_or(0);
        let full = sj_core::fmt_ms(ms); // yyyy-MM-dd HH:mm
        let time = if full.len() >= 16 { full[5..16].to_string() } else { full };
        rows.push((
            ms,
            DraftInfo {
                name: e.file_name().to_string_lossy().to_string(),
                path: p.to_string_lossy().to_string(),
                time,
                has_content: p.join("draft_content.json").is_file(),
            },
        ));
    }
    // 原版：orderby LastWriteTime descending
    rows.sort_by_key(|r| std::cmp::Reverse(r.0));
    Ok(rows.into_iter().map(|(_, d)| d).collect())
}

/// 解析 draft_content.json（原版 ParseDraft）
pub fn parse_draft(content_path: &Path) -> Result<Vec<Segment>> {
    let txt = std::fs::read_to_string(content_path)
        .with_context(|| format!("读取 draft_content.json 失败：{}", content_path.display()))?;
    let v: serde_json::Value = serde_json::from_str(&txt).context("解析 draft_content.json 失败")?;
    Ok(parse_draft_value(&v))
}

/// 解析已读入的草稿 JSON（抽出来便于单测）
pub fn parse_draft_value(v: &serde_json::Value) -> Vec<Segment> {
    use std::collections::HashMap;
    let mut id2path: HashMap<String, String> = HashMap::new();
    if let Some(videos) = v
        .get("materials")
        .and_then(|m| m.get("videos"))
        .and_then(|x| x.as_array())
    {
        for it in videos {
            let id = it.get("id").and_then(|x| x.as_str()).unwrap_or("");
            let path = it.get("path").and_then(|x| x.as_str()).unwrap_or("");
            if !id.is_empty() && !path.is_empty() {
                id2path.insert(id.to_string(), path.to_string());
            }
        }
    }
    let mut out = Vec::new();
    if let Some(tracks) = v.get("tracks").and_then(|x| x.as_array()) {
        for t in tracks {
            if t.get("type").and_then(|x| x.as_str()) != Some("video") {
                continue;
            }
            let segs = match t.get("segments").and_then(|x| x.as_array()) {
                Some(s) => s,
                None => continue,
            };
            for s in segs {
                let mid = s.get("material_id").and_then(|x| x.as_str()).unwrap_or("");
                let video_path = match id2path.get(mid) {
                    Some(p) => p.clone(),
                    None => continue,
                };
                let (mut start, mut dur) = (0i64, 0i64);
                if let Some(tr) = s.get("source_timerange") {
                    start = json_i64(tr.get("start"));
                    dur = json_i64(tr.get("duration"));
                }
                if dur > 0 {
                    out.push(Segment { video_path, start_us: start, duration_us: dur });
                }
            }
        }
    }
    out
}

/// 草稿 JSON 里的数字可能是 number 也可能是字符串（原版 `??.ToString()` + `long.TryParse`）
fn json_i64(v: Option<&serde_json::Value>) -> i64 {
    match v {
        Some(serde_json::Value::Number(n)) => {
            n.as_i64().or_else(|| n.as_f64().map(|f| f as i64)).unwrap_or(0)
        }
        Some(serde_json::Value::String(s)) => s.trim().parse::<i64>().unwrap_or(0),
        _ => 0,
    }
}

/// 单个片段的 ffmpeg 参数（原版 ExportBtn_Click 内联命令，逐项照抄）
pub fn segment_args(seg: &Segment, out: &Path) -> Vec<String> {
    let start = seg.start_us as f64 / 1_000_000.0;
    let dur = seg.duration_us as f64 / 1_000_000.0;
    vec![
        "-hide_banner".into(),
        "-loglevel".into(),
        "error".into(),
        "-y".into(),
        "-ss".into(),
        format!("{start:.3}"),
        "-i".into(),
        seg.video_path.clone(),
        "-t".into(),
        format!("{dur:.3}"),
        "-c:v".into(),
        "libx264".into(),
        "-preset".into(),
        "veryfast".into(),
        "-crf".into(),
        "18".into(),
        "-c:a".into(),
        "aac".into(),
        "-avoid_negative_ts".into(),
        "make_zero".into(),
        out.to_string_lossy().to_string(),
    ]
}

/// 导出整个草稿（原版 ExportBtn_Click）
pub async fn export_draft(ffmpeg: &Path, draft_dir: &Path, export_dir: &Path) -> Result<ExportReport> {
    let content = draft_dir.join("draft_content.json");
    if !content.is_file() {
        anyhow::bail!("所选草稿中未找到 draft_content.json 文件。");
    }
    let segs = parse_draft(&content)?;
    if segs.is_empty() {
        anyhow::bail!("草稿中没有找到主轨道视频片段。");
    }
    let draft_name = draft_dir
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "draft".to_string());
    let out_dir: PathBuf = export_dir.join(format!("{draft_name}_export"));
    std::fs::create_dir_all(&out_dir)
        .with_context(|| format!("创建导出目录失败：{}", out_dir.display()))?;

    let total = segs.len();
    let mut success = 0usize;
    let mut fail = 0usize;
    let mut outputs = Vec::new();
    let mut errors = Vec::new();
    for (i, seg) in segs.iter().enumerate() {
        if (seg.duration_us as f64) / 1_000_000.0 < 0.1 {
            continue; // 原版：clipDuration < 0.1 直接跳过
        }
        if !Path::new(&seg.video_path).is_file() {
            fail += 1;
            errors.push(format!("源视频不存在：{}", seg.video_path));
            continue;
        }
        let out_file = out_dir.join(format!("segment_{:04}.mp4", i + 1));
        let args = segment_args(seg, &out_file);
        let dur = seg.duration_us as f64 / 1_000_000.0;
        match sj_media::run_ffmpeg(ffmpeg, &args, dur, |_| {}).await {
            Ok(()) => {
                success += 1;
                outputs.push(out_file.to_string_lossy().to_string());
            }
            Err(e) => {
                fail += 1;
                errors.push(format!("片段 {} 失败：{e:#}", i + 1));
            }
        }
    }
    Ok(ExportReport {
        out_dir: out_dir.to_string_lossy().to_string(),
        total,
        success,
        fail,
        outputs,
        errors,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parse_draft_maps_video_track_and_skips_others() {
        let v = json!({
            "materials": { "videos": [
                {"id": "v1", "path": "C:/a.mp4"},
                {"id": "v2", "path": "C:/b.mp4"},
                {"id": "", "path": "C:/c.mp4"}
            ]},
            "tracks": [
                {"type": "audio", "segments": [{"material_id": "v1", "source_timerange": {"start": 0, "duration": 5000000}}]},
                {"type": "video", "segments": [
                    {"material_id": "v1", "source_timerange": {"start": 1000000, "duration": 2500000}},
                    {"material_id": "v2", "source_timerange": {"start": 0, "duration": 0}},
                    {"material_id": "missing", "source_timerange": {"start": 0, "duration": 1000000}},
                    {"material_id": "v2"}
                ]}
            ]
        });
        let segs = parse_draft_value(&v);
        assert_eq!(segs.len(), 1, "只应取 video 轨、时长>0、素材存在的片段");
        assert_eq!(segs[0].video_path, "C:/a.mp4");
        assert_eq!(segs[0].start_us, 1_000_000);
        assert_eq!(segs[0].duration_us, 2_500_000);
    }

    #[test]
    fn parse_draft_accepts_string_timerange() {
        let v = json!({
            "materials": {"videos": [{"id": "v1", "path": "C:/a.mp4"}]},
            "tracks": [{"type": "video", "segments": [
                {"material_id": "v1", "source_timerange": {"start": "2000000", "duration": "3000000"}}
            ]}]
        });
        let segs = parse_draft_value(&v);
        assert_eq!(segs.len(), 1);
        assert_eq!(segs[0].start_us, 2_000_000);
        assert_eq!(segs[0].duration_us, 3_000_000);
    }

    #[test]
    fn segment_args_match_original() {
        let seg = Segment { video_path: "C:/in.mp4".into(), start_us: 1_500_000, duration_us: 2_000_000 };
        let a = segment_args(&seg, Path::new("C:/out/segment_0001.mp4"));
        let s = a.join(" ");
        assert!(s.contains("-ss 1.500 -i C:/in.mp4 -t 2.000"), "{s}");
        assert!(s.contains("-c:v libx264 -preset veryfast -crf 18 -c:a aac -avoid_negative_ts make_zero"), "{s}");
        assert!(s.ends_with("C:/out/segment_0001.mp4"));
    }

    #[test]
    fn scan_drafts_sorted_desc_by_mtime() {
        let root = std::env::temp_dir().join(format!("sj_draft_scan_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("old")).unwrap();
        std::fs::create_dir_all(root.join("new")).unwrap();
        std::fs::write(root.join("new").join("draft_content.json"), "{}").unwrap();
        // 让 old 的时间旧一点
        std::thread::sleep(std::time::Duration::from_millis(20));
        std::fs::create_dir_all(root.join("mid")).unwrap();
        let list = scan_drafts(&root).unwrap();
        assert_eq!(list.len(), 3);
        assert_eq!(list[0].name, "mid");
        assert_eq!(list[2].name, "old");
        let new = list.iter().find(|d| d.name == "new").unwrap();
        assert!(new.has_content);
        assert_eq!(new.time.len(), 11, "MM-dd HH:mm");
        assert!(!list.iter().find(|d| d.name == "old").unwrap().has_content);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn scan_drafts_missing_dir_errors() {
        let p = std::env::temp_dir().join("sj_no_such_draft_dir_xyz");
        let e = scan_drafts(&p).unwrap_err().to_string();
        assert!(e.contains("不存在"), "{e}");
    }
}
