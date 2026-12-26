//! sj-core —— 配置、路径、日志、通用工具。
//!
//! 设计原则：所有路径都从环境推导，不写死盘符；配置缺失时自动生成默认值。

use anyhow::{Context, Result};
use chrono::Local;
use serde::{Deserialize, Serialize};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

pub mod services;
pub mod settings;
pub use settings::{
    AiModels, CoverLine, JianyingCfg, ModelSlot, SettingsFile, TaskSettings,
};

pub const APP_NAME: &str = "SujianRust";
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
/// 与原版对齐的软件版本号（界面展示用）
pub const UI_VERSION: &str = "6.2.0";

// ---------------------------------------------------------------- 配置

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct SubtitleStyle {
    /// 字体名（需系统已安装；缺失时 ffmpeg 会回退默认字体）
    pub font: String,
    pub size: u32,
    pub bold: bool,
    /// ASS 颜色，形如 &H00FFFFFF（BGR）
    pub primary: String,
    pub outline_color: String,
    pub outline: f32,
    pub shadow: f32,
    pub margin_v: u32,
}

impl Default for SubtitleStyle {
    fn default() -> Self {
        Self {
            font: "Microsoft YaHei".into(),
            size: 54,
            bold: true,
            primary: "&H00FFFFFF".into(),
            outline_color: "&H00000000".into(),
            outline: 2.0,
            shadow: 1.0,
            margin_v: 72,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    /// ffmpeg/ffprobe 所在目录；空则自动探测
    pub ffmpeg_dir: String,
    pub cosyvoice_url: String,
    pub whisper_url: String,
    /// 本机字幕识别引擎：whisper（large-v3，慢但准）| sensevoice（SenseVoice int8，快一倍）
    pub asr_engine: String,
    /// SenseVoice 服务地址（默认 :6021）
    pub sensevoice_url: String,
    /// OpenAI 兼容接口，例如 https://api.deepseek.com/v1
    pub llm_base: String,
    pub llm_key: String,
    pub llm_model: String,
    /// 声音克隆参考音（3~10 秒人声），空则跳过配音
    pub voice_ref_wav: String,
    pub voice_prompt_text: String,
    pub tts_speed: f32,
    pub out_dir: String,
    pub jianying_dir: String,
    /// auto | nvenc | qsv | amf | cpu
    pub hwaccel: String,
    /// 解码是否走 NVDEC
    pub decode_gpu: bool,
    pub burn_subtitles: bool,
    pub dedup: bool,
    /// 一次最多并行几个任务
    pub max_parallel: usize,
    pub subtitle: SubtitleStyle,
    /// BGM 素材目录；空则用 data_dir/bgm
    pub bgm_dir: String,
    /// 原版 BaseData 目录（含 Whisper / CosyVoice 服务）；空则自动探测
    pub base_data: String,
    /// 启动时是否自动拉起本机字幕/配音服务（原版行为）
    pub autostart_services: bool,
    /// 封面生图模型（走同一个 OpenAI 兼容接口）；留空用内置默认
    pub cover_image_model: String,
    /// 封面生图尺寸档：1080x1920 / 1920x1080
    pub cover_image_size_v: String,
    pub cover_image_size_h: String,
}

impl Default for Config {
    fn default() -> Self {
        let out = default_out_dir();
        Self {
            ffmpeg_dir: String::new(),
            cosyvoice_url: "http://127.0.0.1:6010".into(),
            whisper_url: "http://127.0.0.1:6020".into(),
            asr_engine: "whisper".into(),
            sensevoice_url: "http://127.0.0.1:6021".into(),
            llm_base: String::new(),
            llm_key: String::new(),
            llm_model: "deepseek-chat".into(),
            voice_ref_wav: String::new(),
            voice_prompt_text: String::new(),
            tts_speed: 1.0,
            out_dir: out.to_string_lossy().to_string(),
            jianying_dir: String::new(),
            hwaccel: "auto".into(),
            decode_gpu: false,
            burn_subtitles: true,
            dedup: true,
            max_parallel: 2,
            subtitle: SubtitleStyle::default(),
            bgm_dir: String::new(),
            base_data: String::new(),
            autostart_services: true,
            cover_image_model: "doubao-seedream-5-5-261028".into(),
            cover_image_size_v: "1080x1920".into(),
            cover_image_size_h: "1920x1080".into(),
        }
    }
}

impl Config {
    /// 定位 BaseData：配置优先，其次自动探测
    pub fn base_data_dir(&self) -> Option<PathBuf> {
        if !self.base_data.trim().is_empty() {
            let p = PathBuf::from(self.base_data.trim());
            if p.is_dir() {
                return Some(p);
            }
        }
        services::detect_base_data()
    }

    /// 校验并修正不合法字段，返回被修正的说明
    pub fn sanitize(&mut self) -> Vec<String> {
        let mut notes = Vec::new();
        if self.max_parallel == 0 || self.max_parallel > 16 {
            self.max_parallel = 2;
            notes.push("max_parallel 越界，已重置为 2".into());
        }
        if !(0.5..=2.0).contains(&self.tts_speed) {
            self.tts_speed = 1.0;
            notes.push("tts_speed 越界，已重置为 1.0".into());
        }
        match self.hwaccel.as_str() {
            "auto" | "nvenc" | "qsv" | "amf" | "cpu" => {}
            _ => {
                self.hwaccel = "auto".into();
                notes.push("hwaccel 取值非法，已重置为 auto".into());
            }
        }
        if self.out_dir.trim().is_empty() {
            self.out_dir = default_out_dir().to_string_lossy().to_string();
        }
        match self.asr_engine.as_str() {
            "whisper" | "sensevoice" => {}
            _ => {
                self.asr_engine = "whisper".into();
                notes.push("asr_engine 取值非法，已重置为 whisper".into());
            }
        }
        if self.sensevoice_url.trim().is_empty() {
            self.sensevoice_url = "http://127.0.0.1:6021".into();
        }
        notes
    }

    /// 当前生效的字幕识别地址（按引擎选择）
    pub fn asr_url(&self) -> &str {
        if self.asr_engine == "sensevoice" {
            &self.sensevoice_url
        } else {
            &self.whisper_url
        }
    }
}

// ---------------------------------------------------------------- 路径

pub fn data_dir() -> PathBuf {
    let base = std::env::var("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|_| std::env::temp_dir());
    base.join(APP_NAME)
}

pub fn config_path() -> PathBuf {
    data_dir().join("config.json")
}

pub fn logs_dir() -> PathBuf {
    data_dir().join("logs")
}

pub fn work_dir() -> PathBuf {
    data_dir().join("work")
}

pub fn jobs_path() -> PathBuf {
    data_dir().join("jobs.json")
}

/// 查找本机 python 服务（CosyVoice / Whisper）`BaseData` 的候选根目录
///
/// 原版取程序目录下的 `BaseData`；我们额外允许从「本地样音目录（`PeiYinDemo`）的上级」
/// 和 exe 所在目录推出来，这样把原版运行目录整个拷过来也能直接用。
pub fn local_service_roots(voice_sample_dir: &str) -> Vec<PathBuf> {
    let mut roots: Vec<PathBuf> = Vec::new();
    let mut push = |p: PathBuf| {
        if !roots.contains(&p) {
            roots.push(p);
        }
    };
    let sample = voice_sample_dir.trim();
    if !sample.is_empty() {
        if let Some(parent) = Path::new(sample).parent() {
            push(parent.to_path_buf());
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            push(dir.to_path_buf());
            if let Some(up) = dir.parent() {
                push(up.to_path_buf());
            }
        }
    }
    push(data_dir());
    roots
}

pub fn default_out_dir() -> PathBuf {

    let home = std::env::var("USERPROFILE")
        .map(PathBuf::from)
        .unwrap_or_else(|_| std::env::temp_dir());
    home.join("Videos").join(APP_NAME)
}

pub fn ensure_dirs() -> Result<()> {
    for d in [data_dir(), logs_dir(), work_dir()] {
        fs::create_dir_all(&d).with_context(|| format!("创建目录失败: {}", d.display()))?;
    }
    Ok(())
}

pub fn load_config() -> Config {
    let p = config_path();
    let mut cfg = match fs::read_to_string(&p) {
        Ok(s) => serde_json::from_str::<Config>(&s).unwrap_or_default(),
        Err(_) => Config::default(),
    };
    let notes = cfg.sanitize();
    if !notes.is_empty() {
        log("WARN", &format!("配置修正: {}", notes.join("; ")));
    }
    // 首次运行落盘，方便用户直接编辑
    if !p.exists() {
        let _ = save_config(&cfg);
    }
    cfg
}

pub fn save_config(cfg: &Config) -> Result<()> {
    fs::create_dir_all(data_dir())?;
    let text = serde_json::to_string_pretty(cfg)?;
    fs::write(config_path(), text).with_context(|| "写入 config.json 失败")?;
    Ok(())
}

// ---------------------------------------------------------------- 二进制探测

/// 在 hint 目录、环境变量、PATH 中查找可执行文件
pub fn find_tool(name: &str, hint_dir: &str) -> Option<PathBuf> {
    let exe = if cfg!(windows) && !name.to_lowercase().ends_with(".exe") {
        format!("{name}.exe")
    } else {
        name.to_string()
    };

    if !hint_dir.trim().is_empty() {
        let p = Path::new(hint_dir).join(&exe);
        if p.is_file() {
            return Some(p);
        }
    }
    if let Ok(dir) = std::env::var("SUJIAN_FFMPEG_DIR") {
        let p = Path::new(&dir).join(&exe);
        if p.is_file() {
            return Some(p);
        }
    }
    // 常见相对位置：程序目录 / 上级目录 / 兄弟目录
    if let Ok(exe_path) = std::env::current_exe() {
        let mut cur = exe_path.parent();
        for _ in 0..3 {
            if let Some(dir) = cur {
                for cand in [dir.join(&exe), dir.join("运行版").join(&exe), dir.join("bin").join(&exe)] {
                    if cand.is_file() {
                        return Some(cand);
                    }
                }
                cur = dir.parent();
            }
        }
    }
    if let Ok(paths) = std::env::var("PATH") {
        for p in std::env::split_paths(&paths) {
            let cand = p.join(&exe);
            if cand.is_file() {
                return Some(cand);
            }
        }
    }
    None
}

// ---------------------------------------------------------------- 日志

fn log_file() -> &'static Mutex<Option<fs::File>> {
    static F: OnceLock<Mutex<Option<fs::File>>> = OnceLock::new();
    F.get_or_init(|| Mutex::new(None))
}

/// 写一行日志到 logs/app.log 并回显到 stderr
pub fn log(level: &str, msg: &str) {
    let line = format!("{} [{}] {}\n", Local::now().format("%Y-%m-%d %H:%M:%S"), level, msg);
    eprint!("{line}");
    let mut guard = log_file().lock().unwrap();
    if guard.is_none() {
        let _ = fs::create_dir_all(logs_dir());
        if let Ok(f) = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(logs_dir().join("app.log"))
        {
            *guard = Some(f);
        }
    }
    if let Some(f) = guard.as_mut() {
        let _ = f.write_all(line.as_bytes());
    }
}

pub fn info(msg: &str) {
    log("INFO", msg);
}
pub fn warn(msg: &str) {
    log("WARN", msg);
}
pub fn error(msg: &str) {
    log("ERROR", msg);
}

// ---------------------------------------------------------------- 工具

pub fn now_ms() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0)
}

pub fn timestamp() -> String {
    Local::now().format("%Y%m%d-%H%M%S").to_string()
}

/// 毫秒时间戳 → 本地时间 `yyyy-MM-dd HH:mm`（文件/目录时间用于界面展示）
pub fn fmt_ms(ms: u128) -> String {
    use chrono::TimeZone;
    match Local.timestamp_millis_opt(ms as i64) {
        chrono::LocalResult::Single(d) => d.format("%Y-%m-%d %H:%M").to_string(),
        _ => String::new(),
    }
}

/// 去掉 Windows 文件名非法字符
pub fn safe_name(s: &str) -> String {
    let bad = ['\\', '/', ':', '*', '?', '"', '<', '>', '|', '\r', '\n', '\t'];
    let mut out: String = s.chars().map(|c| if bad.contains(&c) { '_' } else { c }).collect();
    out = out.trim().trim_matches('.').to_string();
    if out.is_empty() {
        out = "output".into();
    }
    if out.chars().count() > 80 {
        out = out.chars().take(80).collect();
    }
    out
}

/// 由文本估算朗读时长（中文约 5.2 字/秒，带标点停顿）
pub fn estimate_seconds(text: &str) -> f64 {
    let chars = text.chars().filter(|c| !c.is_whitespace()).count() as f64;
    let punct = text
        .chars()
        .filter(|c| matches!(c, '。' | '！' | '？' | '；' | '，' | ',' | '.' | '!' | '?' | ';'))
        .count() as f64;
    (chars / 5.2 + punct * 0.18).max(0.6)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn safe_name_strips_illegal() {
        assert_eq!(safe_name("a/b:c*?"), "a_b_c__");
        assert_eq!(safe_name("   "), "output");
    }

    #[test]
    fn estimate_grows_with_text() {
        assert!(estimate_seconds("这是一句十个字左右的测试文案内容") > 1.0);
        assert!(estimate_seconds("短") < estimate_seconds("长很多的一句话内容在这里"));
    }

    #[test]
    fn config_roundtrip() {
        let mut c = Config::default();
        c.max_parallel = 0;
        let notes = c.sanitize();
        assert_eq!(c.max_parallel, 2);
        assert!(!notes.is_empty());
        let s = serde_json::to_string(&c).unwrap();
        let back: Config = serde_json::from_str(&s).unwrap();
        assert_eq!(back.max_parallel, 2);
    }
}
