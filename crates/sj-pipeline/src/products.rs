//! 作品列表 + 新建作品 —— 原版 `Views/ProductListPage.cs` 与 `Views/CreateProductPage.cs` 的等价实现。
//!
//! 对齐原版行为：
//!   * 任务目录 `Tools.GetTaskDirectory()` = 程序目录/`Task`；Rust 版落在数据目录/`Task`
//!     （原版整目录连同程序一起分发，数据目录是 Rust 版既定的可写位置，语义一致）
//!   * 每个子目录 = 一个作品；子目录内 `config.txt`（UTF-8 JSON，`Config.ProjectConfig`）
//!     且 `product_name` 非空才算作品；缺 `config.txt` 的目录直接忽略
//!   * 卡片字段：名称=目录名、分类=`video_type_name`（缺省「其他」）、创建时间=目录创建时间、
//!     进度=0（原版写死 0）；按创建时间倒序；关键词按名称忽略大小写过滤
//!   * 新建：`Directory.CreateDirectory` + 写 `config.txt` + 三个空文件
//!     `background.json / wenan.json / pipei.json`，随后
//!     `VideoDatabase.ImportSiblingIfNew` + `RestoreFromCache`（把已有识别缓存/同名
//!     `<视频名>_srt.json` 恢复进项目）+ `TryImportBackground`（导入 `<视频名>_background.json`）
//!   * 删除：`Directory.Delete(path, recursive: true)`

use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// 原版 `Config.ProjectConfig`，字段名与顺序保持一致（写回 config.txt 时按此序列化）
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ProjectConfig {
    pub product_name: String,
    pub video_path: String,
    pub video_type_code: String,
    pub video_type_name: String,
    pub srt_path: String,
    pub hua_path: String,
    pub background_path: String,
    pub juqinglist_path: String,
    pub wenan_path: String,
    pub pipei_path: String,
}

/// 原版 `Config.Video_Type` + `Config.GetVideoTypeList()` 固定的六种类型
pub const VIDEO_TYPES: [(&str, &str); 6] = [
    ("dianying", "电影"),
    ("duanju", "短剧/漫剧"),
    ("dianshiju", "电视剧"),
    ("jilupian", "记录片"),
    ("wusheng", "无声视频"),
    ("gaixie", "一键改写"),
];

pub fn type_name_of(code: &str) -> &'static str {
    VIDEO_TYPES
        .iter()
        .find(|(c, _)| *c == code)
        .map(|(_, n)| *n)
        .unwrap_or("其他")
}

pub fn products_dir() -> PathBuf {
    sj_core::data_dir().join("Task")
}

/// 单个作品卡片（原版 `ProjectItem`：Name / Category / CreateTime / Thumbnail / Progress / FilePaths）
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProductItem {
    pub name: String,
    pub category: String,
    pub created_ms: u64,
    pub created: String,
    pub progress: u8,
    pub video_path: String,
    pub dir: String,
}

fn created_ms(p: &Path) -> u64 {
    std::fs::metadata(p)
        .and_then(|m| m.created().or_else(|_| m.modified()))
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn fmt_created(ms: u64) -> String {
    if ms == 0 {
        return String::new();
    }
    sj_core::fmt_ms(ms as u128)
}

fn read_config(dir: &Path) -> Option<ProjectConfig> {
    let p = dir.join("config.txt");
    let raw = std::fs::read_to_string(&p).ok()?;
    serde_json::from_str(raw.trim_start_matches('\u{feff}')).ok()
}

/// 原版 `RefreshProjectList`：扫描任务目录，读 config.txt，product_name 非空即算作品
pub fn list() -> Vec<ProductItem> {
    let root = products_dir();
    let _ = std::fs::create_dir_all(&root);
    let mut out: Vec<ProductItem> = Vec::new();
    let Ok(rd) = std::fs::read_dir(&root) else {
        return out;
    };
    for e in rd.flatten() {
        let dir = e.path();
        if !dir.is_dir() {
            continue;
        }
        let Some(cfg) = read_config(&dir) else { continue };
        if cfg.product_name.trim().is_empty() {
            continue;
        }
        let ms = created_ms(&dir);
        out.push(ProductItem {
            name: dir
                .file_name()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_default(),
            category: if cfg.video_type_name.is_empty() {
                "其他".into()
            } else {
                cfg.video_type_name.clone()
            },
            created_ms: ms,
            created: fmt_created(ms),
            progress: 0,
            video_path: cfg.video_path.clone(),
            dir: dir.to_string_lossy().to_string(),
        });
    }
    out.sort_by_key(|p| std::cmp::Reverse(p.created_ms));
    out
}

fn touch_empty(p: &Path) -> Result<()> {
    if !p.exists() {
        std::fs::write(p, "").with_context(|| format!("写文件失败：{}", p.display()))?;
    }
    Ok(())
}

/// 原版 `VideoDatabase.ImportSiblingIfNew` + `RestoreFromCache` 的等价物：
/// 项目里 `srt.json` 为空则用字幕缓存 / 同名 `_srt.json` 回填；`hua.json` 为空则用归类缓存回填
fn restore_from_cache(video: &Path, project: &Path) -> Vec<String> {
    let mut notes = Vec::new();
    let vp = Path::new(video);

    let srt_out = project.join("srt.json");
    let srt_empty = std::fs::metadata(&srt_out).map(|m| m.len() == 0).unwrap_or(true);
    if srt_empty {
        // 优先项目外的同名 `<视频名>_srt.json`（原版 ImportSiblingIfNew）
        let mut restored = false;
        if let (Some(parent), Some(stem)) = (
            vp.parent(),
            vp.file_stem().map(|s| s.to_string_lossy().to_string()),
        ) {
            let sibling = parent.join(format!("{stem}_srt.json"));
            if let Some(segs) = crate::asr_rec::read_srt_json(&sibling) {
                if crate::asr_rec::write_srt_json(&srt_out, &segs).is_ok() {
                    notes.push("srt.json ← 同名 _srt.json".to_string());
                    restored = true;
                }
            }
        }
        if !restored {
            if let Some(segs) = crate::asr_rec::read_cache(vp) {
                if crate::asr_rec::write_srt_json(&srt_out, &segs).is_ok() {
                    notes.push(format!("srt.json ← 字幕缓存（{} 段）", segs.len()));
                }
            }
        }
    }

    let hua_out = project.join("hua.json");
    let hua_empty = std::fs::metadata(&hua_out).map(|m| m.len() == 0).unwrap_or(true);
    if hua_empty {
        if let Some(segs) = crate::asr_rec::read_gaixie_cache(vp) {
            if crate::asr_rec::write_gaixie_json(&hua_out, &segs).is_ok() {
                notes.push(format!("hua.json ← 归类缓存（{} 段）", segs.len()));
            }
        }
    }
    notes
}

/// 原版 `TryImportBackground`：视频同目录的 `<视频名>_background.json` 导入项目
fn import_background(video: &Path, project: &Path) -> Option<String> {
    let parent = video.parent()?;
    let stem = video.file_stem()?.to_string_lossy().to_string();
    let src = parent.join(format!("{stem}_background.json"));
    if !src.is_file() {
        return None;
    }
    let text = std::fs::read_to_string(&src).ok()?;
    if text.trim().is_empty() {
        return None;
    }
    std::fs::write(project.join("background.json"), text).ok()?;
    Some("background.json ← 同名 _background.json".to_string())
}

/// 原版 `CreateBtn_Click`：建项目目录 + config.txt + 空 json + 缓存恢复
pub fn create(name: &str, video_path: &str, type_code: &str) -> Result<(ProductItem, Vec<String>)> {
    let name = name.trim();
    if name.is_empty() {
        bail!("请输入项目名称");
    }
    if name.contains(['\\', '/', ':', '*', '?', '"', '<', '>', '|']) || name == "." || name == ".." {
        bail!("项目名称不能包含 \\ / : * ? \" < > | 这些字符");
    }
    let root = products_dir();
    std::fs::create_dir_all(&root).context("创建任务目录失败")?;
    let dir = root.join(name);
    if dir.exists() {
        bail!("已存在同名项目，请更换名称");
    }
    let video = Path::new(video_path);
    if video_path.trim().is_empty() || !video.is_file() {
        bail!("请至少选择一个影片文件");
    }

    let type_code = if type_code.trim().is_empty() { "qita" } else { type_code.trim() };
    let cfg = ProjectConfig {
        product_name: name.to_string(),
        video_path: video_path.to_string(),
        video_type_code: type_code.to_string(),
        video_type_name: type_name_of(type_code).to_string(),
        ..Default::default()
    };

    std::fs::create_dir_all(&dir).with_context(|| format!("创建项目目录失败：{}", dir.display()))?;
    std::fs::write(
        dir.join("config.txt"),
        serde_json::to_string_pretty(&cfg)?,
    )
    .context("写 config.txt 失败")?;
    for f in ["background.json", "wenan.json", "pipei.json"] {
        touch_empty(&dir.join(f))?;
    }

    let mut notes = restore_from_cache(video, &dir);
    if let Some(n) = import_background(video, &dir) {
        notes.push(n);
    }

    let ms = created_ms(&dir);
    Ok((
        ProductItem {
            name: name.to_string(),
            category: cfg.video_type_name.clone(),
            created_ms: ms,
            created: fmt_created(ms),
            progress: 0,
            video_path: video_path.to_string(),
            dir: dir.to_string_lossy().to_string(),
        },
        notes,
    ))
}

/// 原版批量删除：逐个 `Directory.Delete(recursive:true)`，返回（成功数, 失败项）
pub fn delete(names: &[String]) -> (usize, Vec<String>) {
    let root = products_dir();
    let mut ok = 0usize;
    let mut errs = Vec::new();
    for n in names {
        let n = n.trim();
        if n.is_empty() || n.contains(['\\', '/']) || n == "." || n == ".." {
            errs.push(format!("{n}: 名称非法"));
            continue;
        }
        let dir = root.join(n);
        if !dir.is_dir() {
            errs.push(format!("{n}: 不存在"));
            continue;
        }
        match std::fs::remove_dir_all(&dir) {
            Ok(()) => ok += 1,
            Err(e) => errs.push(format!("{n}: {e}")),
        }
    }
    (ok, errs)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn type_names_align() {
        assert_eq!(type_name_of("duanju"), "短剧/漫剧");
        assert_eq!(type_name_of("nope"), "其他");
        assert_eq!(VIDEO_TYPES.len(), 6);
    }

    #[test]
    fn config_roundtrip_keeps_field_names() {
        let cfg = ProjectConfig {
            product_name: "测试作品".into(),
            video_path: "C:/a.mp4".into(),
            video_type_code: "dianying".into(),
            video_type_name: "电影".into(),
            ..Default::default()
        };
        let s = serde_json::to_string(&cfg).unwrap();
        for k in [
            "product_name",
            "video_path",
            "video_type_code",
            "video_type_name",
            "srt_path",
            "hua_path",
            "background_path",
            "juqinglist_path",
            "wenan_path",
            "pipei_path",
        ] {
            assert!(s.contains(k), "缺字段 {k}: {s}");
        }
        let back: ProjectConfig = serde_json::from_str(&s).unwrap();
        assert_eq!(back.product_name, "测试作品");
    }

    #[test]
    fn create_rejects_same_name_and_bad_name() {
        let d = sj_core::data_dir();
        let _ = std::fs::create_dir_all(&d);
        // 名称非法直接拦
        assert!(create("../x", "C:/nope.mp4", "dianying").is_err());
        // 视频不存在
        assert!(create("作品甲", "C:/definitely_not_here.mp4", "dianying").is_err());
    }
}
