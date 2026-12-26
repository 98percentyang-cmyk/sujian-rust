//! sj-app —— 程序入口：CLI + 本地 HTTP 服务 + 内嵌界面。
//!
//! 无授权、无联网校验、无自更新。任何机器双击即可运行。
//! 界面与原版 1:1：左侧栏 13 个入口 + 常用工具 14 个卡片 + 4 个配置页。

use anyhow::{bail, Context, Result};
use axum::{
    body::Body,
    extract::{Query, Request, State},
    http::{header, HeaderMap, HeaderValue, StatusCode},
    middleware::{self, Next},
    response::{Html, IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::Duration;

use sj_core::{Config, SettingsFile, SubtitleStyle};
use sj_pipeline::{Reporter, Tools};

const INDEX_HTML: &str = include_str!("../ui/index.html");
const APP_CSS: &str = include_str!("../ui/app.css");
const APP_JS: &str = include_str!("../ui/app.js");

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
struct JobView {
    id: String,
    input: String,
    /// 展示用任务名（批量重命名后的名字，缺省为源文件名）
    #[serde(default)]
    name: String,
    profile: String,
    status: String,
    stage: String,
    pct: f32,
    started_at: String,
    logs: Vec<String>,
    output: String,
    covers: Vec<String>,
    title: String,
    total_ms: u128,
    stages: Vec<sj_pipeline::StageRec2>,
    error: String,
    #[serde(default)]
    draft: String,
    /// 本任务工作目录里的 srt.json（批量页「另存 SRT JSON」）
    #[serde(default)]
    srt_json: String,
    /// 本任务工作目录里的 gaixie_video.json（批量页「另存改写 JSON」）
    #[serde(default)]
    gaixie_json: String,
    /// 审核弹窗内容（仅在 status == "review" 时有值）：逐段解说文案，前端编辑后 POST /api/review
    #[serde(default)]
    review: Vec<sj_pipeline::ReviewItem>,
}

impl Default for JobView {
    fn default() -> Self {
        Self {
            id: String::new(),
            input: String::new(),
            name: String::new(),
            profile: String::new(),
            status: String::new(),
            stage: String::new(),
            pct: 0.0,
            started_at: String::new(),
            logs: Vec::new(),
            output: String::new(),
            covers: Vec::new(),
            title: String::new(),
            total_ms: 0,
            stages: Vec::new(),
            error: String::new(),
            draft: String::new(),
            srt_json: String::new(),
            gaixie_json: String::new(),
            review: Vec::new(),
        }
    }
}

struct App {
    cfg: RwLock<Config>,
    settings: RwLock<SettingsFile>,
    jobs: Mutex<HashMap<String, JobView>>,
    cancel: Mutex<HashMap<String, Arc<AtomicBool>>>,
    /// 等待人工审核的任务：job id → 回传编辑后文案的通道（None = 用户取消）
    reviews: Mutex<HashMap<String, tokio::sync::oneshot::Sender<Option<Vec<String>>>>>,
    tools: RwLock<Option<Tools>>,
    /// 同时处理的视频数上限（批量任务排队执行）
    sem: Arc<tokio::sync::Semaphore>,
}

impl App {
    fn new(cfg: Config, settings: SettingsFile) -> Arc<Self> {
        let permits = std::env::var("SUJIAN_MAX_CONCURRENT")
            .ok()
            .and_then(|v| v.trim().parse::<usize>().ok())
            .filter(|n| *n >= 1)
            .unwrap_or(1);
        // 启动时恢复历史任务：否则每次重启都会把上一个任务的记录冲掉
        let mut jobs: HashMap<String, JobView> = HashMap::new();
        if let Ok(txt) = std::fs::read_to_string(sj_core::jobs_path()) {
            if let Ok(list) = serde_json::from_str::<Vec<JobView>>(&txt) {
                for mut j in list.into_iter().take(200) {
                    if j.status == "running" || j.status == "queued" || j.status == "review" {
                        j.status = "error".into();
                        j.stage = "中断".into();
                        j.error = "上次退出时任务未完成".into();
                        j.review.clear();
                    }
                    if !j.id.is_empty() {
                        jobs.insert(j.id.clone(), j);
                    }
                }
            }
        }
        Arc::new(Self {
            cfg: RwLock::new(cfg),
            settings: RwLock::new(settings),
            jobs: Mutex::new(jobs),
            cancel: Mutex::new(HashMap::new()),
            reviews: Mutex::new(HashMap::new()),
            tools: RwLock::new(None),
            sem: Arc::new(tokio::sync::Semaphore::new(permits)),
        })
    }

    fn cfg(&self) -> Config {
        let mut c = self.cfg.read().unwrap().clone();
        // 设置页里的目录/服务地址即时生效，避免两套配置互相打架
        let s = self.settings.read().unwrap();
        if !s.task.output_path.trim().is_empty() {
            c.out_dir = s.task.output_path.clone();
        }
        if !s.jianying.jianying_dir.trim().is_empty() {
            c.jianying_dir = s.jianying.jianying_dir.clone();
        }
        if !s.whisper_url.trim().is_empty() {
            c.whisper_url = s.whisper_url.clone();
        }
        if !s.asr_engine.trim().is_empty() {
            c.asr_engine = s.asr_engine.clone();
        }
        if !s.sensevoice_url.trim().is_empty() {
            c.sensevoice_url = s.sensevoice_url.clone();
        }
        if !s.tts_url.trim().is_empty() {
            c.cosyvoice_url = s.tts_url.clone();
        }
        if !s.api_base.trim().is_empty() {
            c.llm_base = s.api_base.clone();
        }
        if !s.api_key.trim().is_empty() {
            c.llm_key = s.api_key.clone();
        }
        // 模型名以「AI模型配置」里的填写为准，避免 config.json 的旧模型名一直生效
        if !s.models.script.model.trim().is_empty() {
            c.llm_model = s.models.script.model.trim().to_string();
        }
        c.bgm_dir = s.bgm_dir.clone();
        c.subtitle = SubtitleStyle {
            font: sj_media::font_file(&s.task.sub_font_name),
            size: (s.task.sub_font_size as f32 * 4.2) as u32,
            primary: sj_pipeline::task::hex_to_ass(&s.task.sub_text_color),
            outline_color: sj_pipeline::task::hex_to_ass(&s.task.sub_border_color),
            ..c.subtitle
        };
        c
    }

    fn settings(&self) -> SettingsFile {
        self.settings.read().unwrap().clone()
    }

    fn save_jobs(&self) {
        let list: Vec<JobView> = {
            let g = self.jobs.lock().unwrap();
            let mut v: Vec<JobView> = g.values().cloned().collect();
            v.sort_by(|a, b| b.started_at.cmp(&a.started_at));
            v
        };
        if let Ok(s) = serde_json::to_string_pretty(&list) {
            let _ = std::fs::write(sj_core::jobs_path(), s);
        }
    }
}

struct AppReporter {
    app: Arc<App>,
    id: String,
}

impl Reporter for AppReporter {
    fn stage(&self, _job: &str, stage: &str, pct: f32) {
        if let Some(j) = self.app.jobs.lock().unwrap().get_mut(&self.id) {
            j.stage = stage.to_string();
            j.pct = pct;
            if stage == "完成" {
                j.status = "done".into();
            } else if j.status == "queued" {
                j.status = "running".into();
            }
        }
    }
    fn log(&self, _job: &str, level: &str, msg: &str) {
        let line = format!("[{}] {}", level, msg);
        if let Some(j) = self.app.jobs.lock().unwrap().get_mut(&self.id) {
            j.logs.push(line);
            if j.logs.len() > 500 {
                j.logs.remove(0);
            }
        }
    }
}

async fn ensure_tools(app: &App) -> Result<Tools> {
    if let Some(t) = app.tools.read().unwrap().clone() {
        return Ok(t);
    }
    let cfg = app.cfg();
    let ffmpeg = sj_core::find_tool("ffmpeg", &cfg.ffmpeg_dir)
        .context("找不到 ffmpeg，请在设置里指定 ffmpeg 目录")?;
    let ffprobe = sj_core::find_tool("ffprobe", &cfg.ffmpeg_dir)
        .or_else(|| ffmpeg.parent().map(|p| p.join("ffprobe.exe")))
        .context("找不到 ffprobe")?;
    let enc_text = sj_media::list_encoders(&ffmpeg).unwrap_or_default();
    let mut encoder = sj_media::pick_encoder(&enc_text, &cfg.hwaccel);
    if !sj_media::test_encoder(&ffmpeg, encoder).await {
        encoder = sj_media::Encoder::X264;
    }
    let tools = Tools { ffmpeg, ffprobe, encoder };
    *app.tools.write().unwrap() = Some(tools.clone());
    Ok(tools)
}

// ---------------------------------------------------------------- 基础页与状态

// ---------------------------------------------------------------- 本机服务（字幕识别 / 声音克隆）

/// 我们拉起来的服务进程（key: whisper / cosyvoice）
fn svc_children() -> &'static Mutex<HashMap<String, std::process::Child>> {
    static C: std::sync::OnceLock<Mutex<HashMap<String, std::process::Child>>> = std::sync::OnceLock::new();
    C.get_or_init(|| Mutex::new(HashMap::new()))
}

fn svc_log_path(name: &str) -> PathBuf {
    sj_core::logs_dir().join(format!("svc-{name}.log"))
}

/// 确保某个本机服务在跑；返回 (是否可用, 说明)
fn ensure_service(app: &App, which: &str) -> (bool, String) {
    let cfg = app.cfg();
    // 端口已经在听：不管是谁拉起来的，都算可用（原版也会复用已开的服务）
    let port_first = match which {
        "whisper" => 6020,
        "sensevoice" => 6021,
        _ => 6010,
    };
    if sj_core::services::port_open(port_first) {
        return (true, format!(":{port_first} 已在监听"));
    }
    let base = match cfg.base_data_dir() {
        Some(b) => b,
        None => return (false, "未找到 BaseData 目录（可用 SUJIAN_BASE_DATA 环境变量指定）".into()),
    };
    let spec = match which {
        "whisper" => sj_core::services::whisper_spec(&base),
        "sensevoice" => sj_core::services::sensevoice_spec(&base),
        "cosyvoice" => sj_core::services::cosyvoice_spec(&base),
        _ => None,
    };
    let spec = match spec {
        Some(s) => s,
        None => {
            return (
                false,
                format!("{} 里没有找到 {which} 服务（缺 python 或 service.py）", base.display()),
            )
        }
    };
    if sj_core::services::port_open(spec.port) {
        return (true, format!(":{} 已在监听", spec.port));
    }
    let log = svc_log_path(which);
    match sj_core::services::spawn(&spec, &log) {
        Ok(child) => {
            let pid = child.id();
            svc_children().lock().unwrap().insert(which.to_string(), child);
            sj_core::info(&format!("已拉起 {which} 服务 pid={pid} 日志={}", log.display()));
            (true, format!("已拉起（pid {pid}），首次加载模型需要几十秒，日志：{}", log.display()))
        }
        Err(e) => (false, format!("拉起 {which} 失败：{e}")),
    }
}

async fn api_service(State(app): State<Arc<App>>, Json(body): Json<Value>) -> impl IntoResponse {
    let action = body.get("action").and_then(|v| v.as_str()).unwrap_or("status");
    let which = body.get("name").and_then(|v| v.as_str()).unwrap_or("whisper");
    match action {
        "start" => {
            // 立即返回（拉起进程只要几百毫秒），端口就绪交给后台线程等，
            // 前端轮询 status 看 open 变 true，避免界面卡 90 秒。
            let (ok, msg) = ensure_service(&app, which);
            if !ok {
                return Json(json!({"ok": false, "error": msg}));
            }
            let port = match which {
                "whisper" => 6020,
                "sensevoice" => 6021,
                _ => 6010,
            };
            let name = which.to_string();
            std::thread::spawn(move || {
                let ready = sj_core::services::wait_port(port, Duration::from_secs(180));
                sj_core::info(&format!("{name} 端口 :{port} {}", if ready { "已就绪" } else { "180 秒未就绪" }));
            });
            Json(json!({"ok": true, "detail": msg, "port": port, "pending": true}))
        }
        "stop" => {
            let child = svc_children().lock().unwrap().remove(which);
            if let Some(c) = child {
                sj_core::services::kill(c.id());
                Json(json!({"ok": true, "detail": format!("已停止 {which}")}))
            } else {
                Json(json!({"ok": false, "error": "该服务不是本程序拉起的，未做处理"}))
            }
        }
        _ => {
            let base = app.cfg().base_data_dir();
            Json(json!({"ok": true,
                "base_data": base.as_ref().map(|p| p.to_string_lossy().to_string()),
                "whisper": {"port": 6020, "open": sj_core::services::port_open(6020),
                    "found": base.as_ref().map(|b| sj_core::services::whisper_spec(b).is_some()).unwrap_or(false)},
                "sensevoice": {"port": 6021, "open": sj_core::services::port_open(6021),
                    "found": base.as_ref().map(|b| sj_core::services::sensevoice_spec(b).is_some()).unwrap_or(false)},
                "cosyvoice": {"port": 6010, "open": sj_core::services::port_open(6010),
                    "found": base.as_ref().map(|b| sj_core::services::cosyvoice_spec(b).is_some()).unwrap_or(false)}}))
        }
    }
}

/// 界面资源读取：默认用内嵌的（单 exe 分发）；开发时设 `SUJIAN_UI_DIR`
/// 或把 `ui\` 放在 exe 同级目录，就直接读磁盘文件——改界面不用重新编译，刷新即可。
fn ui_src(name: &str, embedded: &'static str) -> String {
    let mut dirs: Vec<std::path::PathBuf> = Vec::new();
    if let Ok(d) = std::env::var("SUJIAN_UI_DIR") {
        if !d.trim().is_empty() {
            dirs.push(std::path::PathBuf::from(d));
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(p) = exe.parent() {
            dirs.push(p.join("ui"));
            if let Some(p2) = p.parent() {
                dirs.push(p2.join("ui"));
            }
        }
    }
    for d in dirs {
        let f = d.join(name);
        if f.is_file() {
            if let Ok(s) = std::fs::read_to_string(&f) {
                return s;
            }
        }
    }
    embedded.to_string()
}

/// 同源闸门：本服务只监听 127.0.0.1，但任何网页都能向 localhost 发请求，
/// 因此对 /api/* 只看浏览器上报的 Sec-Fetch-Site，跨站一律 403。
/// （本机不带该头的工具/脚本请求放行，行为与原来一致。）
async fn same_origin_guard(req: Request, next: Next) -> Response {
    let site = req
        .headers()
        .get("sec-fetch-site")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    if site == "cross-site" || site == "same-site" {
        return (
            StatusCode::FORBIDDEN,
            [(header::CONTENT_TYPE, HeaderValue::from_static("text/plain; charset=utf-8"))],
            "拒绝跨站请求",
        )
            .into_response();
    }
    next.run(req).await
}

async fn index() -> Html<String> {
    Html(ui_src("index.html", INDEX_HTML))
}

async fn app_css() -> Response {
    (
        [(header::CONTENT_TYPE, "text/css; charset=utf-8"),
         (header::CACHE_CONTROL, "no-store")],
        ui_src("app.css", APP_CSS),
    )
        .into_response()
}

async fn app_js() -> Response {
    (
        [(header::CONTENT_TYPE, "application/javascript; charset=utf-8"),
         (header::CACHE_CONTROL, "no-store")],
        ui_src("app.js", APP_JS),
    )
        .into_response()
}

/// 字体文件（ui/fonts/*）：内置等宽字体，断网也能用
async fn ui_font(axum::extract::Path(name): axum::extract::Path<String>) -> Response {
    let ok_ext = name.ends_with(".woff2") || name.ends_with(".css");
    if !ok_ext || name.contains('/') || name.contains('\\') || name.contains("..") {
        return (StatusCode::NOT_FOUND, "no").into_response();
    }
    let ct = if name.ends_with(".css") { "text/css; charset=utf-8" } else { "font/woff2" };
    let mut dirs: Vec<std::path::PathBuf> = Vec::new();
    if let Ok(d) = std::env::var("SUJIAN_UI_DIR") {
        if !d.trim().is_empty() {
            dirs.push(std::path::PathBuf::from(d).join("fonts"));
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(p) = exe.parent() {
            dirs.push(p.join("ui").join("fonts"));
            if let Some(p2) = p.parent() {
                dirs.push(p2.join("ui").join("fonts"));
            }
        }
    }
    for d in dirs {
        let f = d.join(&name);
        if let Ok(b) = std::fs::read(&f) {
            return (
                [
                    (header::CONTENT_TYPE, ct),
                    (header::CACHE_CONTROL, "public, max-age=604800"),
                ],
                Body::from(b),
            )
                .into_response();
        }
    }
    (StatusCode::NOT_FOUND, "字体未找到").into_response()
}

/// 电脑编号：沿用原版"机器码"的观感，但只做展示，不参与任何校验。
/// 取 计算机名 + 系统盘卷序列号 的稳定哈希，换电脑会变，仅此而已。
fn machine_id() -> String {
    let mut seed = std::env::var("COMPUTERNAME").unwrap_or_else(|_| "PC".into());
    #[cfg(windows)]
    {
        let root = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into());
        if let Ok(out) = std::process::Command::new("cmd")
            .args(["/C", &format!("vol {root}")])
            .output()
        {
            let t = String::from_utf8_lossy(&out.stdout);
            if let Some(line) = t.lines().find(|l| l.contains('-')) {
                seed.push_str(line.trim());
            }
        }
    }
    // FNV-1a 64 → 16 位大写十六进制
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in seed.as_bytes() {
        h ^= *b as u64;
        h = h.wrapping_mul(0x1000_0000_01b3);
    }
    format!("{:016X}", h)
}

async fn api_state(State(app): State<Arc<App>>) -> impl IntoResponse {
    let cfg = app.cfg();
    let s = app.settings();
    let jobs: Vec<JobView> = {
        let g = app.jobs.lock().unwrap();
        let mut v: Vec<JobView> = g.values().cloned().collect();
        v.sort_by(|a, b| b.started_at.cmp(&a.started_at));
        v
    };
    let ff = sj_core::find_tool("ffmpeg", &cfg.ffmpeg_dir);
    Json(json!({
        "ok": true,
        "settings": to_ui(&serde_json::to_value(&s).unwrap_or(json!({}))),
        "jobs": jobs,
        "voices": sj_ai::voice_catalog(),
        "edge_voices": sj_ai::edge_voice_catalog(),
        "aliyun_voices": sj_ai::aliyun_voice_catalog(),
        "tencent_voices": sj_ai::tencent_voice_catalog(),
        "clone_voices": sj_ai::clone_voices(&voice_sample_roots(&s), "CosyVoiceCopy")
            .iter()
            .map(|v| v.to_item("CosyVoiceCopy"))
            .collect::<Vec<_>>(),
        "cloud_clone_voices": sj_ai::clone_voices(&voice_sample_roots(&s), "AliCopy")
            .iter()
            .map(|v| v.to_item("AliCopy"))
            .collect::<Vec<_>>(),
        "machine": machine_id(),
        "base_data": cfg.base_data_dir().map(|p| p.to_string_lossy().to_string()),
        "paths": {
            "data": sj_core::data_dir().to_string_lossy(),
            "logs": sj_core::logs_dir().to_string_lossy(),
            "work": sj_core::work_dir().to_string_lossy(),
        },
        "ffmpeg": ff.map(|p| p.to_string_lossy().to_string()),
        "version": sj_core::UI_VERSION,
    }))
}

/// snake_case → PascalCase（设置文件与界面 JSON 的键名桥）
fn pascal_key(k: &str) -> String {
    match k {
        "cover_ai" => "CoverAI".into(),
        "cover_title_only_ai" => "CoverTitleOnlyAI".into(),
        _ => {
            let mut s = String::with_capacity(k.len() + 2);
            for part in k.split('_') {
                let mut c = part.chars();
                if let Some(f) = c.next() {
                    s.extend(f.to_uppercase());
                    s.push_str(c.as_str());
                }
            }
            s
        }
    }
}

/// PascalCase → snake_case（反向桥，两个 AI 字段单独兜住）
fn snake_key(k: &str) -> String {
    match k {
        "CoverAI" => "cover_ai".into(),
        "CoverTitleOnlyAI" => "cover_title_only_ai".into(),
        _ => {
            let mut s = String::with_capacity(k.len() + 4);
            for (i, ch) in k.chars().enumerate() {
                if ch.is_ascii_uppercase() {
                    if i > 0 {
                        s.push('_');
                    }
                    s.push(ch.to_ascii_lowercase());
                } else {
                    s.push(ch);
                }
            }
            s
        }
    }
}

/// 递归改键名
fn map_keys(v: &Value, f: fn(&str) -> String) -> Value {
    match v {
        Value::Object(m) => {
            let mut o = serde_json::Map::with_capacity(m.len());
            for (k, val) in m {
                o.insert(f(k), map_keys(val, f));
            }
            Value::Object(o)
        }
        Value::Array(a) => Value::Array(a.iter().map(|x| map_keys(x, f)).collect()),
        other => other.clone(),
    }
}

/// 后端设置 → 界面 JSON（snake_case）
fn to_ui(v: &Value) -> Value {
    map_keys(v, snake_key)
}

/// 界面 JSON（snake_case）→ 后端设置键（PascalCase）
fn from_ui(v: &Value) -> Value {
    map_keys(v, pascal_key)
}

/// 深度合并 JSON：used 覆盖 base，对象递归、数组整体替换
fn merge_json(base: &mut Value, patch: &Value) {    match (base, patch) {
        (Value::Object(b), Value::Object(p)) => {
            for (k, v) in p {
                match b.get_mut(k) {
                    Some(bv) => merge_json(bv, v),
                    None => {
                        b.insert(k.clone(), v.clone());
                    }
                }
            }
        }
        (b, p) => *b = p.clone(),
    }
}

async fn api_settings(State(app): State<Arc<App>>, Json(body): Json<Value>) -> impl IntoResponse {
    let mut cur = app.settings();
    let mut val = serde_json::to_value(&cur).unwrap_or(json!({}));
    let body = from_ui(&body);
    merge_json(&mut val, &body);
    match serde_json::from_value::<SettingsFile>(val) {
        Ok(mut next) => {
            next.task.sanitize();
            if let Err(e) = next.save() {
                return Json(json!({"ok": false, "error": format!("{e:#}")}));
            }
            cur = next;
            *app.settings.write().unwrap() = cur.clone();
            *app.tools.write().unwrap() = None;
            Json(json!({"ok": true, "settings": to_ui(&serde_json::to_value(&cur).unwrap_or(json!({})))}))
        }
        Err(e) => Json(json!({"ok": false, "error": format!("设置格式不合法: {e}")})),
    }
}

async fn api_import_task(State(app): State<Arc<App>>, Json(body): Json<Value>) -> impl IntoResponse {
    let path = body.get("path").and_then(|v| v.as_str()).unwrap_or("");
    let mut s = app.settings();
    match s.import_task_file(Path::new(path)) {
        Ok(()) => {
            let _ = s.save();
            *app.settings.write().unwrap() = s.clone();
            Json(json!({"ok": true, "task": to_ui(&serde_json::to_value(&s.task).unwrap_or(json!({})))}))
        }
        Err(e) => Json(json!({"ok": false, "error": format!("{e:#}")})),
    }
}

async fn api_doctor(State(app): State<Arc<App>>) -> impl IntoResponse {
    let cfg = app.cfg();
    let s = app.settings();
    let mut out = Vec::new();

    let ff = sj_core::find_tool("ffmpeg", &cfg.ffmpeg_dir);
    match &ff {
        Some(p) => {
            let ver = std::process::Command::new(p)
                .arg("-version")
                .output()
                .ok()
                .map(|o| String::from_utf8_lossy(&o.stdout).lines().next().unwrap_or("").to_string())
                .unwrap_or_default();
            out.push(json!({"name":"ffmpeg","ok":true,"detail":ver}));
            let enc_text = sj_media::list_encoders(p).unwrap_or_default();
            let mut picked = sj_media::pick_encoder(&enc_text, &cfg.hwaccel);
            let hw_ok = sj_media::test_encoder(p, picked).await;
            if !hw_ok {
                picked = sj_media::Encoder::X264;
            }
            out.push(json!({"name":"编码器","ok":true,
                "detail": format!("{} ({}){}", picked.label(), picked.name(),
                    if hw_ok { "" } else { " · 硬件编码不可用，已回退 CPU" })}));
        }
        None => out.push(json!({"name":"ffmpeg","ok":false,"detail":"未找到"})),
    }
    let asr_name = if cfg.asr_engine == "sensevoice" { "本机字幕识别(SenseVoice)" } else { "本机字幕识别(Whisper)" };
    let wh = sj_ai::check("字幕识别", cfg.asr_url()).await;
    out.push(json!({"name": asr_name, "ok": wh.online, "detail": wh.detail.unwrap_or_default()}));
    let cv = sj_ai::check("本机配音", &cfg.cosyvoice_url).await;
    out.push(json!({"name":"本机配音(CosyVoice)","ok":cv.online,"detail":cv.detail.unwrap_or_default()}));
    let vol = !s.volcano_tts_app_id.trim().is_empty() && !s.volcano_tts_token.trim().is_empty();
    out.push(json!({"name":"火山配音","ok":vol,
        "detail": if vol { "已配置 appid/token".to_string() } else { "未配置（可只用本机 CosyVoice）".into() }}));
    let llm = !cfg.llm_base.trim().is_empty() && !cfg.llm_key.trim().is_empty();
    out.push(json!({"name":"文案模型","ok":llm,
        "detail": if llm { format!("{} @ {}", cfg.llm_model, cfg.llm_base) } else { "未配置（只影响改写文案/标题）".to_string() }}));
    let base = cfg.base_data_dir();
    out.push(json!({"name":"基础数据目录","ok":base.is_some(),
        "detail": base.map(|p| p.to_string_lossy().to_string())
            .unwrap_or_else(|| "未找到 BaseData（可用「字幕提取配置 → 基础数据目录」指定）".into())}));
    let dir_ok = std::fs::create_dir_all(PathBuf::from(&cfg.out_dir)).is_ok();
    out.push(json!({"name":"输出目录","ok":dir_ok,"detail":cfg.out_dir.clone()}));
    out.push(json!({"name":"授权","ok":true,"detail":"已移除（无卡密/无机器码）"}));
    Json(json!({"items": out, "version": sj_core::UI_VERSION}))
}

async fn api_config(State(app): State<Arc<App>>, Json(body): Json<Value>) -> impl IntoResponse {
    let mut cfg = app.cfg();
    if let Some(o) = body.as_object() {
        let s = |k: &str, d: &str| o.get(k).and_then(|v| v.as_str()).unwrap_or(d).to_string();
        if o.contains_key("ffmpeg_dir") { cfg.ffmpeg_dir = s("ffmpeg_dir", ""); }
        if o.contains_key("hwaccel") { cfg.hwaccel = s("hwaccel", "auto"); }
        if o.contains_key("llm_model") { cfg.llm_model = s("llm_model", ""); }
        if o.contains_key("voice_ref_wav") { cfg.voice_ref_wav = s("voice_ref_wav", ""); }
        if o.contains_key("voice_prompt_text") { cfg.voice_prompt_text = s("voice_prompt_text", ""); }
        if o.contains_key("base_data") { cfg.base_data = s("base_data", ""); }
        if o.contains_key("asr_engine") { cfg.asr_engine = s("asr_engine", "whisper"); }
        if o.contains_key("sensevoice_url") { cfg.sensevoice_url = s("sensevoice_url", "http://127.0.0.1:6021"); }
        if let Some(v) = o.get("autostart_services").and_then(|v| v.as_bool()) { cfg.autostart_services = v; }
        if let Some(v) = o.get("decode_gpu").and_then(|v| v.as_bool()) { cfg.decode_gpu = v; }
    }
    cfg.sanitize();
    let _ = sj_core::save_config(&cfg);
    *app.cfg.write().unwrap() = cfg.clone();
    *app.tools.write().unwrap() = None;
    Json(json!({"ok": true, "config": cfg}))
}

async fn api_probe(State(app): State<Arc<App>>, Json(body): Json<Value>) -> impl IntoResponse {
    let path = body.get("path").and_then(|v| v.as_str()).unwrap_or("");
    let tools = match ensure_tools(&app).await {
        Ok(t) => t,
        Err(e) => return Json(json!({"ok": false, "error": e.to_string()})),
    };
    match sj_media::probe(&tools.ffprobe, Path::new(path)) {
        Ok(i) => Json(json!({"ok": true, "info": i, "brief": i.brief()})),
        Err(e) => Json(json!({"ok": false, "error": e.to_string()})),
    }
}

#[derive(Deserialize)]
struct BrowseReq {
    #[serde(default)]
    path: String,
    #[serde(default)]
    kind: String,
}

async fn api_browse(Json(req): Json<BrowseReq>) -> impl IntoResponse {
    let base = if req.path.trim().is_empty() {
        std::env::var("USERPROFILE").unwrap_or_else(|_| "C:\\".into())
    } else {
        req.path.clone()
    };
    let p = PathBuf::from(&base);
    if !p.is_dir() {
        return Json(json!({"ok": false, "error": format!("不是目录: {base}")}));
    }
    let want_image = req.kind == "image";
    let want_audio = req.kind == "audio";
    let want_srt = req.kind == "srt";
    let mut dirs = Vec::new();
    let mut files = Vec::new();
    if let Ok(rd) = std::fs::read_dir(&p) {
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            if name.starts_with('.') {
                continue;
            }
            let is_dir = e.file_type().map(|t| t.is_dir()).unwrap_or(false);
            if is_dir {
                dirs.push(name);
            } else {
                let lower = name.to_lowercase();
                let ok = if want_image {
                    [".jpg", ".jpeg", ".png", ".webp", ".bmp"].iter().any(|x| lower.ends_with(x))
                } else if want_audio {
                    [".mp3", ".wav", ".m4a", ".aac", ".flac"].iter().any(|x| lower.ends_with(x))
                } else if want_srt {
                    [".srt"].iter().any(|x| lower.ends_with(x))
                } else {
                    [".mp4", ".mov", ".mkv", ".avi", ".flv", ".ts", ".webm", ".m4v", ".wmv"]
                        .iter()
                        .any(|x| lower.ends_with(x))
                };
                if ok && files.len() < 300 {
                    let size = e.metadata().map(|m| m.len()).unwrap_or(0);
                    files.push(json!({"name": name, "size": size}));
                }
            }
        }
    }
    dirs.sort();
    files.sort_by(|a, b| a["name"].as_str().cmp(&b["name"].as_str()));
    let parent = p.parent().map(|x| x.to_string_lossy().to_string()).unwrap_or_default();
    Json(json!({
        "ok": true, "path": p.to_string_lossy(), "parent": parent,
        "dirs": dirs, "files": files, "drives": drives(),
    }))
}

/// 扫描目录下的视频文件（批量导入文件夹用）；recursive=true 时递归子目录
fn scan_videos(dir: &Path, recursive: bool) -> Vec<PathBuf> {
    fn is_video(n: &str) -> bool {
        [".mp4", ".mov", ".mkv", ".avi", ".flv", ".ts", ".webm", ".m4v", ".wmv"]
            .iter()
            .any(|x| n.ends_with(x))
    }
    fn walk(dir: &Path, recursive: bool, depth: usize, out: &mut Vec<PathBuf>) {
        let rd = match std::fs::read_dir(dir) {
            Ok(r) => r,
            Err(_) => return,
        };
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().to_lowercase();
            if name.starts_with('.') {
                continue;
            }
            let is_dir = e.file_type().map(|t| t.is_dir()).unwrap_or(false);
            if is_dir {
                if recursive && depth < 6 {
                    walk(&e.path(), recursive, depth + 1, out);
                }
            } else if is_video(&name) && out.len() < 2000 {
                out.push(e.path());
            }
        }
    }
    let mut out = Vec::new();
    if dir.is_dir() {
        walk(dir, recursive, 0, &mut out);
    }
    out.sort();
    out
}

#[derive(Deserialize)]
struct ScanReq {
    path: String,
    #[serde(default)]
    recursive: bool,
}

/// POST /api/scan {path, recursive} → 目录下视频清单（供批量页「导入文件夹」）
async fn api_scan(Json(req): Json<ScanReq>) -> impl IntoResponse {
    let p = PathBuf::from(req.path.trim());
    if !p.is_dir() {
        return Json(json!({"ok": false, "error": "目录不存在"}));
    }
    let v = scan_videos(&p, req.recursive);
    let files: Vec<_> = v
        .iter()
        .map(|x| {
            json!({
                "path": x.to_string_lossy(),
                "name": x.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default(),
                "size": x.metadata().map(|m| m.len()).unwrap_or(0),
            })
        })
        .collect();
    Json(json!({"ok": true, "count": files.len(), "files": files}))
}

fn drives() -> Vec<String> {
    let mut v = Vec::new();
    for c in b'C'..=b'Z' {
        let d = format!("{}:\\", c as char);
        if Path::new(&d).is_dir() {
            v.push(d);
        }
    }
    v
}

// ---------------------------------------------------------------- 任务

#[derive(Deserialize)]
struct JobReq {
    #[serde(default)]
    inputs: Vec<String>,
    /// 与 inputs 一一对应的成片名（批量「批量处理文件名」）；缺省或空串则用源文件名
    #[serde(default)]
    names: Vec<String>,
    #[serde(default)]
    input_dir: String,
    /// 目录是否递归找视频（批量导入文件夹）
    #[serde(default)]
    recursive: bool,
    #[serde(default)]
    profile: String,
    #[serde(default)]
    encoder: String,
    #[serde(default)]
    export_jianying: bool,
    /// 覆盖设置里的「是否修改文案」（批量页的快捷开关）
    #[serde(default)]
    dedup_only: Option<bool>,
    /// 批量页逐任务设置（原版 ZhiChuTaskItem：每条任务独立的原字幕区域 / Logo 形状 / 已识别字幕 JSON）
    #[serde(default)]
    per_input: Vec<InputOverride>,
}

#[derive(Deserialize, Default, Clone)]
struct InputOverride {
    #[serde(default)]
    mask_x: Option<i32>,
    #[serde(default)]
    mask_y: Option<i32>,
    #[serde(default)]
    mask_w: Option<i32>,
    #[serde(default)]
    mask_h: Option<i32>,
    /// None = 沿用全局 logo_shapes；Some(vec![]) = 该任务不遮挡 Logo
    #[serde(default)]
    logo_shapes: Option<Vec<sj_core::settings::LogoShape>>,
    /// 该任务已识别/导入的字幕 JSON（原版 task.SrtPath）
    #[serde(default)]
    srt_json: Option<String>,
}

/// 方案 id 白名单（与前端 PAGES / profileMeta 对齐），非法值回退 quchong_zhichu
fn normalize_profile(p: &str) -> &'static str {
    match p.trim() {
        "duanju" => "duanju",
        "yingshi" => "yingshi",
        "quchong_jianying" => "quchong_jianying",
        "batch_jianying" => "batch_jianying",
        "batch_zhichu" => "batch_zhichu",
        "batch_duanju" => "batch_duanju",
        _ => "quchong_zhichu",
    }
}

async fn api_task(State(app): State<Arc<App>>, Json(req): Json<JobReq>) -> impl IntoResponse {
    // per_input 与 req.inputs 按下标一一对应：过滤掉不存在的文件时一起带上覆盖项，避免错位
    let mut inputs: Vec<(PathBuf, Option<InputOverride>)> = req
        .inputs
        .iter()
        .enumerate()
        .filter_map(|(i, s)| {
            let p = PathBuf::from(s);
            if p.is_file() {
                Some((p, req.per_input.get(i).cloned()))
            } else {
                None
            }
        })
        .collect();
    let mut names: Vec<String> = req.names.clone();
    names.truncate(inputs.len());
    if !req.input_dir.trim().is_empty() {
        let found = scan_videos(Path::new(req.input_dir.trim()), req.recursive);
        let offset = names.len();
        inputs.extend(found.into_iter().map(|p| (p, None)));
        names.resize(offset, String::new());
        names.resize(inputs.len(), String::new());
    }
    if inputs.is_empty() {
        return Json(json!({"ok": false, "error": "没有可处理的视频"}));
    }

    let s = app.settings();
    let mut task = s.task.clone();
    // 方案白名单：非法值一律回退 quchong_zhichu，避免前端传错导致解说风格/流程走偏
    let profile = normalize_profile(&req.profile);
    let mut job = sj_pipeline::TaskJob::new(
        profile,
        task.clone(),
        s.jianying.clone(),
    );
    job.volcano_tts_app_id = s.volcano_tts_app_id.clone();
    job.volcano_tts_token = s.volcano_tts_token.clone();
    job.volcano_cluster = s.volcano_cluster.clone();
    job.volcano_tts_api_key = s.volcano_tts_api_key.clone();
    job.volcano_tts_uid = s.volcano_tts_uid.clone();
    job.models = s.models.clone();
    job.subtitle_source = s.subtitle_source.clone();
    job.zimu_api_key = s.zimu_api_key.clone();
    job.zimu_resource_id = s.zimu_resource_id.clone();
    job.upload_key = s.api_key.clone();
    if let Some(d) = req.dedup_only {
        job.dedup_only = d;
        task.use_modify_wenan = !d;
    }
    if !req.encoder.is_empty() {
        job.encoder = req.encoder.clone();
    }
    job.export_jianying = req.export_jianying;
    job.task = task;

    let mut ids = Vec::new();
    for (idx, (input, ov)) in inputs.iter().enumerate() {
        let id = format!("{}-{}", sj_core::now_ms(), idx);
        let view = JobView {
            id: id.clone(),
            input: input.to_string_lossy().to_string(),
            profile: job.profile.clone(),
            name: {
                let n = names.get(idx).cloned().unwrap_or_default();
                if n.trim().is_empty() {
                    input
                        .file_stem()
                        .map(|s| s.to_string_lossy().to_string())
                        .unwrap_or_else(|| "未命名".into())
                } else {
                    n
                }
            },
            status: "queued".into(),
            stage: "排队".into(),
            pct: 0.0,
            started_at: chrono::Local::now().format("%m-%d %H:%M:%S").to_string(),
            logs: Vec::new(),
            output: String::new(),
            covers: Vec::new(),
            title: String::new(),
            total_ms: 0,
            stages: Vec::new(),
            error: String::new(),
            draft: String::new(),
            srt_json: String::new(),
            gaixie_json: String::new(),
            review: Vec::new(),
        };
        app.jobs.lock().unwrap().insert(id.clone(), view);
        let cancel = Arc::new(AtomicBool::new(false));
        app.cancel.lock().unwrap().insert(id.clone(), cancel.clone());
        ids.push(id.clone());

        let app2 = app.clone();
        let input2 = input.clone();
        let tag = id.rsplit('-').next().unwrap_or("0").to_string();
        let mut job2 = job.clone();
        // 逐任务覆盖（原版批量页每条任务的独立设置）
        if let Some(ov) = ov.as_ref() {
            if let (Some(x), Some(y), Some(w), Some(h)) = (ov.mask_x, ov.mask_y, ov.mask_w, ov.mask_h) {
                if w > 0 && h > 0 {
                    job2.task.mask_region_x = x;
                    job2.task.mask_region_y = y;
                    job2.task.mask_region_w = w;
                    job2.task.mask_region_h = h;
                }
            }
            if let Some(shapes) = &ov.logo_shapes {
                job2.task.logo_shapes = shapes.clone();
                job2.task.logo_mask = !shapes.is_empty();
            }
            if let Some(sj) = &ov.srt_json {
                if !sj.trim().is_empty() {
                    job2.srt_json = sj.clone();
                }
            }
        }
        // 每条任务独立的唯一标记与成片名，批量并发不会撞目录/撞文件名
        job2.tag = tag;
        job2.out_name = names.get(idx).cloned().unwrap_or_default();
        tokio::spawn(async move {
            run_task_job(app2, id, input2, job2, cancel).await;
        });
    }
    app.save_jobs();
    trim_jobs(&app);
    Json(json!({"ok": true, "ids": ids, "count": inputs.len()}))
}

/// 人工审核闸门（原版 ReviewCheck：改写后弹窗逐段编辑文案，确认后再继续配音）
struct AppReviewGate {
    app: Arc<App>,
    id: String,
    cancel: Arc<AtomicBool>,
}

impl sj_pipeline::ReviewGate for AppReviewGate {
    fn ask<'a>(
        &'a self,
        items: Vec<sj_pipeline::ReviewItem>,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = anyhow::Result<Option<Vec<String>>>> + Send + 'a>> {
        let app = self.app.clone();
        let id = self.id.clone();
        let cancel = self.cancel.clone();
        Box::pin(async move {
            let (tx, mut rx) = tokio::sync::oneshot::channel::<Option<Vec<String>>>();
            {
                let mut jobs = app.jobs.lock().unwrap();
                if let Some(j) = jobs.get_mut(&id) {
                    j.status = "review".into();
                    j.stage = "等待审核文案".into();
                    j.review = items.clone();
                }
            }
            app.reviews.lock().unwrap().insert(id.clone(), tx);
            app.save_jobs();
            let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(3600);
            let res: Option<Option<Vec<String>>> = loop {
                tokio::select! {
                    r = &mut rx => break r.ok(),
                    _ = tokio::time::sleep(std::time::Duration::from_millis(300)) => {
                        if cancel.load(Ordering::SeqCst) {
                            app.reviews.lock().unwrap().remove(&id);
                            break None;
                        }
                        if tokio::time::Instant::now() >= deadline {
                            // 超过 1 小时没人确认：按取消处理，不无限挂住并发闸门
                            if let Some(c) = app.cancel.lock().unwrap().get(&id) {
                                c.store(true, Ordering::SeqCst);
                            }
                            app.reviews.lock().unwrap().remove(&id);
                            break None;
                        }
                    }
                }
            };
            {
                let mut jobs = app.jobs.lock().unwrap();
                if let Some(j) = jobs.get_mut(&id) {
                    j.review.clear();
                    if j.status == "review" {
                        j.status = "running".into();
                        j.stage = "继续".into();
                    }
                }
            }
            app.save_jobs();
            match res {
                Some(Some(v)) => Ok(Some(v)),
                _ => Ok(None),
            }
        })
    }
}

#[derive(serde::Deserialize)]
struct ReviewReq {
    id: String,
    /// 与 JobView.review 顺序一致的最终文案
    #[serde(default)]
    texts: Vec<String>,
    /// true = 取消任务（原版关掉弹窗=不再继续）
    #[serde(default)]
    cancel: bool,
}

/// POST /api/review {id, texts?, cancel?} —— 提交/取消人工审核
async fn api_review(State(app): State<Arc<App>>, Json(req): Json<ReviewReq>) -> impl IntoResponse {
    let tx = app.reviews.lock().unwrap().remove(&req.id);
    let Some(tx) = tx else {
        return Json(json!({"ok": false, "error": "该任务当前不在等待审核"}));
    };
    if req.cancel {
        if let Some(c) = app.cancel.lock().unwrap().get(&req.id) {
            c.store(true, Ordering::SeqCst);
        }
        let _ = tx.send(None);
    } else {
        let _ = tx.send(Some(req.texts));
    }
    Json(json!({"ok": true}))
}

async fn run_task_job(app: Arc<App>, id: String, input: PathBuf, job: sj_pipeline::TaskJob, cancel: Arc<AtomicBool>) {
    // 并发闸门：Whisper / CosyVoice 本机各只有一个实例，多个视频同时跑只会互相抢 CPU
    // 实测 2 个 5s 视频并发 276s，串行各 33s，所以默认同一时刻只跑 1 个，其余排队
    let _permit = match app.sem.clone().acquire_owned().await {
        Ok(p) => p,
        Err(_) => return,
    };
    if cancel.load(Ordering::SeqCst) {
        // 排队期间就被取消了：拿到许可后直接结束，不要白跑一遍
        if let Some(j) = app.jobs.lock().unwrap().get_mut(&id) {
            j.status = "cancelled".into();
            j.stage = "已取消".into();
            j.logs.push("[WARN] 排队中被取消".into());
        }
        app.cancel.lock().unwrap().remove(&id);
        app.save_jobs();
        return;
    }
    if let Some(j) = app.jobs.lock().unwrap().get_mut(&id) {
        if j.status == "queued" {
            j.status = "running".into();
            j.stage = "启动".into();
        }
    }
    app.save_jobs();
    let cfg = app.cfg();
    let rep = AppReporter { app: app.clone(), id: id.clone() };
    let tools = match ensure_tools(&app).await {
        Ok(t) => t,
        Err(e) => {
            if let Some(j) = app.jobs.lock().unwrap().get_mut(&id) {
                j.status = "error".into();
                j.error = format!("{e:#}");
            }
            return;
        }
    };
    let gate = AppReviewGate { app: app.clone(), id: id.clone(), cancel: cancel.clone() };
    let ctx = sj_pipeline::Ctx2 {
        cfg: &cfg,
        tools: &tools,
        cancel: cancel.clone(),
        reporter: &rep,
        job_id: &id,
        review: Some(&gate),
    };
    let res = sj_pipeline::run_task(&ctx, &input, &job).await;
    let was_cancelled = cancel.load(Ordering::SeqCst);
    if let Some(j) = app.jobs.lock().unwrap().get_mut(&id) {
        match res {
            Ok(r) => {
                if was_cancelled {
                    // 取消后跑完的残余结果不要盖成“完成”
                    j.status = "cancelled".into();
                    j.stage = "已取消".into();
                    j.output = r.output;
                    j.covers = r.covers;
                    j.title = r.title;
                    j.draft = r.draft.clone();
                    j.srt_json = r.srt_json.clone();
                    j.gaixie_json = r.gaixie_json.clone();
                    j.logs.push("[WARN] 任务已取消".into());
                } else {
                    j.status = if r.ok { "done".into() } else { "error".into() };
                    j.pct = 1.0;
                    j.stage = "完成".into();
                    j.output = r.output;
                    j.covers = r.covers;
                    j.title = r.title;
                    j.total_ms = r.total_ms;
                    j.stages = r.stages;
                    j.draft = r.draft.clone();
                    j.srt_json = r.srt_json.clone();
                    j.gaixie_json = r.gaixie_json.clone();
                }
            }
            Err(e) => {
                if was_cancelled {
                    j.status = "cancelled".into();
                    j.stage = "已取消".into();
                    j.logs.push("[WARN] 任务已取消".into());
                } else {
                    j.status = "error".into();
                    j.error = format!("{e:#}");
                    j.logs.push(format!("[ERROR] {e:#}"));
                }
            }
        }
    }
    // 任务结束后释放取消位，避免 cancel 表随任务数无限增长
    app.cancel.lock().unwrap().remove(&id);
    app.save_jobs();
}

/// 任务列表只保留最近 200 条，防止长时间运行内存与 jobs.json 无限膨胀
fn trim_jobs(app: &Arc<App>) {
    const KEEP: usize = 200;
    let mut g = app.jobs.lock().unwrap();
    if g.len() <= KEEP {
        return;
    }
    let mut keys: Vec<(u64, String)> = g
        .keys()
        .map(|k| {
            // id 形如 <毫秒时间戳>-<序号>，按前缀排序即时间序
            let t = k.split('-').next().and_then(|x| x.parse::<u64>().ok()).unwrap_or(0);
            (t, k.clone())
        })
        .collect();
    keys.sort();
    let drop_n = keys.len() - KEEP;
    for (_, k) in keys.into_iter().take(drop_n) {
        if let Some(v) = g.get(&k) {
            if v.status == "running" || v.status == "queued" {
                continue; // 在跑的不删
            }
        }
        g.remove(&k);
    }
}

/// 清理历史：删掉已结束（完成/失败/取消）的任务记录，正在跑和排队的保留
async fn api_jobs_clear(State(app): State<Arc<App>>) -> impl IntoResponse {
    let dropped = {
        let mut g = app.jobs.lock().unwrap();
        let before = g.len();
        g.retain(|_, j| j.status == "running" || j.status == "queued");
        before - g.len()
    };
    app.save_jobs();
    Json(json!({"ok": true, "dropped": dropped}))
}

async fn api_cancel(State(app): State<Arc<App>>, Json(body): Json<Value>) -> impl IntoResponse {
    let id = body.get("id").and_then(|v| v.as_str()).unwrap_or("");
    if let Some(c) = app.cancel.lock().unwrap().get(id) {
        c.store(true, Ordering::SeqCst);
        if let Some(j) = app.jobs.lock().unwrap().get_mut(id) {
            j.status = "cancelled".into();
        }
        return Json(json!({"ok": true}));
    }
    Json(json!({"ok": false, "error": "任务不存在"}))
}

// ---------------------------------------------------------------- 配音试听 / 字幕识别

/// 文案模型连通性测试：不改配置也能测表单里刚填的值
async fn api_ai_test(State(app): State<Arc<App>>, Json(body): Json<Value>) -> impl IntoResponse {
    let s = app.settings();
    let pick = |k: &str| body.get(k).and_then(|v| v.as_str()).map(|x| x.trim().to_string());
    let base = pick("api_base").filter(|x| !x.is_empty()).unwrap_or_else(|| s.api_base.clone());
    let key = pick("api_key").filter(|x| !x.is_empty()).unwrap_or_else(|| s.api_key.clone());
    let model = pick("model")
        .filter(|x| !x.is_empty())
        .or_else(|| {
            let m = &s.models;
            [&m.script, &m.plot, &m.rewrite_analysis, &m.search_bg]
                .into_iter()
                .map(|x| x.model.trim().to_string())
                .find(|x| !x.is_empty())
        })
        .unwrap_or_default();

    if base.is_empty() {
        return Json(json!({"ok": false, "error": "接口地址为空。填中转站给出的 base，例如 https://api.openlux.ai/v1"}));
    }
    if key.is_empty() {
        return Json(json!({"ok": false, "error": "API Key 为空"}));
    }
    let opts = sj_ai::ChatOpts {
        base: base.clone(),
        key,
        model: model.clone(),
        system: "你是接口连通性测试助手，只按用户要求回复。".into(),
        user: "只回复四个字：连接正常".into(),
        temperature: 0.2,
    };
    match sj_ai::chat_with_meta(&opts).await {
        Ok(m) => Json(json!({
            "ok": true, "base": base, "model": model, "url": m.url, "ms": m.ms,
            "reply": m.reply.chars().take(200).collect::<String>()
        })),
        Err(e) => Json(json!({"ok": false, "base": base, "model": model, "error": format!("{e:#}")})),
    }
}

/// 拉取中转站可用模型列表（GET {base}/models）
async fn api_ai_models(State(app): State<Arc<App>>, Json(body): Json<Value>) -> impl IntoResponse {
    let s = app.settings();
    let pick = |k: &str| body.get(k).and_then(|v| v.as_str()).map(|x| x.trim().to_string());
    let base = pick("api_base").filter(|x| !x.is_empty()).unwrap_or_else(|| s.api_base.clone());
    let key = pick("api_key").filter(|x| !x.is_empty()).unwrap_or_else(|| s.api_key.clone());
    match sj_ai::list_models(&base, &key).await {
        Ok(ids) => Json(json!({"ok": true, "count": ids.len(), "models": ids})),
        Err(e) => Json(json!({"ok": false, "error": format!("{e:#}")})),
    }
}

async fn api_tts(State(app): State<Arc<App>>, Json(body): Json<Value>) -> impl IntoResponse {
    let s = app.settings();
    let cfg = app.cfg();
    let text = body.get("text").and_then(|v| v.as_str()).unwrap_or("这是一句配音测试").to_string();
    let voice = body.get("voice").and_then(|v| v.as_str()).map(|x| x.to_string()).unwrap_or(s.task.voice_name.clone());
    // 平台判定与原版下拉一致：微软 / 火山 / 阿里 / 腾讯 / 本地克隆 / 云端阿里克隆
    let plat = s.task.voice_platform.clone();
    let plat_low = plat.to_lowercase();
    let is_edge = plat.contains("微软") || plat_low.contains("edge");
    let is_cloud = plat.contains("云端") || plat_low.contains("cloud");
    let is_ali = !is_cloud && (plat.contains("阿里") || plat_low.contains("aliyun"));
    let is_ten = plat.contains("腾讯") || plat_low.contains("tencent");
    // 当前平台的音色表（试听/合成的 code 必须从本平台表里查，不能拿火山的 code 去阿里合成）
    let catalog = if is_edge {
        sj_ai::edge_voice_catalog()
    } else if is_ali {
        sj_ai::aliyun_voice_catalog()
    } else if is_ten {
        sj_ai::tencent_voice_catalog()
    } else {
        sj_ai::voice_catalog()
    };
    let code = catalog
        .into_iter()
        .find(|v| v.name == voice)
        .map(|v| v.code)
        .unwrap_or_else(|| s.task.voice_code.clone());

    let t = std::time::Instant::now();
    let need_volcano = !is_edge
        && !is_ali
        && !is_ten
        && !is_cloud
        && plat.contains("火山")
        && (!s.volcano_tts_api_key.trim().is_empty()
            || (!s.volcano_tts_app_id.trim().is_empty() && !s.volcano_tts_token.trim().is_empty()));

    // 原版试听 = 直接播本地预置样音（`PeiYinDemo\<平台>\<code>.mp3`，原版 85/149/60 个一一对应），
    // 点 ▶ 不联网、不合成。命中样音就按原版方式返回本地文件；没有才回落现场合成。
    // 需要强制合成时前端传 `force_synth:true`。
    let force_synth = body.get("force_synth").and_then(|v| v.as_bool()).unwrap_or(false);
    if !force_synth {
        if let Some(p) = find_voice_sample(&s, &s.task.voice_platform, &code) {
            let len = std::fs::metadata(&p).map(|m| m.len()).unwrap_or(0);
            return Json(json!({"ok": true, "local": true, "file": p.to_string_lossy(),
                "url": format!("/api/file?path={}", urlenc(&p.to_string_lossy())),
                "bytes": len, "ms": t.elapsed().as_millis()}));
        }
    }

    let bytes = if is_edge {
        // 微软在线配音：返回 mp3，需转码成 wav 以保持 /api/tts 既有契约
        let catalog = sj_ai::edge_voice_catalog();
        let vcode = catalog
            .iter()
            .find(|v| v.name == voice)
            .map(|v| v.code.clone())
            .or_else(|| {
                if s.task.voice_code.to_ascii_lowercase().contains("neural") {
                    Some(s.task.voice_code.clone())
                } else {
                    None
                }
            })
            .unwrap_or_else(|| "zh-CN-YunxiNeural".to_string());
        let p = sj_ai::EdgeTts {
            voice: vcode,
            rate: s.task.speed.max(0.1),
            pitch: s.task.pitch,
            volume: s.task.volume,
        };
        let mp3 = match sj_ai::edge_tts(&p, &text).await {
            Ok(b) => b,
            Err(e) => return Json(json!({"ok": false, "error": format!("{e:#}")})),
        };
        let dir = sj_core::work_dir().join("tts");
        let _ = std::fs::create_dir_all(&dir);
        let mp3p = dir.join(format!("{}.mp3", sj_core::timestamp()));
        if let Err(e) = std::fs::write(&mp3p, &mp3) {
            return Json(json!({"ok": false, "error": format!("写入 mp3 失败: {e}")}));
        }
        let wavp = dir.join(format!("{}.wav", sj_core::timestamp()));
        let ff = match sj_core::find_tool("ffmpeg", &cfg.ffmpeg_dir) {
            Some(p) => p,
            None => return Json(json!({"ok": false, "error": "找不到 ffmpeg，无法把微软配音的 mp3 转成 wav"})),
        };
        if let Err(e) = sj_media::transcode_audio(&ff, &mp3p, &wavp, 24000).await {
            return Json(json!({"ok": false, "error": format!("{e:#}")}));
        }
        let _ = std::fs::remove_file(&mp3p);
        match std::fs::read(&wavp) {
            Ok(b) => b,
            Err(e) => return Json(json!({"ok": false, "error": format!("读取 wav 失败: {e}")})),
        }
    } else if need_volcano {
        let p = sj_ai::VolcanoTts {
            app_id: s.volcano_tts_app_id.clone(),
            token: s.volcano_tts_token.clone(),
            cluster: if s.volcano_cluster.is_empty() { "volcano_tts".into() } else { s.volcano_cluster.clone() },
            api_key: s.volcano_tts_api_key.clone(),
            uid: if s.volcano_tts_uid.trim().is_empty() { s.volcano_tts_app_id.clone() } else { s.volcano_tts_uid.clone() },
            voice_type: code,
            speed: s.task.speed,
            pitch: s.task.pitch,
            volume: s.task.volume,
            encoding: "mp3".into(),
        };
        match sj_ai::volcano_tts(&p, &text).await {
            Ok(b) => b,
            Err(e) => return Json(json!({"ok": false, "error": format!("{e:#}")})),
        }
    } else if is_ali {
        let p = sj_ai::AliyunTts {
            access_key_id: s.aliyun_access_key_id.clone(),
            access_key_secret: s.aliyun_access_key_secret.clone(),
            appkey: s.aliyun_nls_appkey.clone(),
            voice: code,
            speed: s.task.speed,
            pitch: s.task.pitch,
            volume: s.task.volume,
        };
        match sj_ai::aliyun_tts(&p, &text).await {
            Ok(b) => b,
            Err(e) => return Json(json!({"ok": false, "error": format!("{e:#}")})),
        }
    } else if is_ten {
        let (lang, model, rate) = sj_ai::tencent_voice_meta(&code);
        let p = sj_ai::TencentTts {
            secret_id: s.tencent_secret_id.clone(),
            secret_key: s.tencent_secret_key.clone(),
            voice_type: code,
            speed: s.task.speed,
            volume: s.task.volume,
            primary_language: lang,
            model_type: model,
            sample_rate: rate,
        };
        match sj_ai::tencent_tts(&p, &text).await {
            Ok(b) => b,
            Err(e) => return Json(json!({"ok": false, "error": format!("{e:#}")})),
        }
    } else if is_cloud {
        // 原版云端克隆：voice_id 取 `PeiYinDemo\AliCopy\<名字>.json` 的 voiceId（只有全局配置时才回落）
        let roots = voice_sample_roots(&s);
        let cv = sj_ai::find_clone_voice(&roots, "AliCopy", &voice);
        let vid = cv
            .as_ref()
            .and_then(|c| c.voice_id.clone())
            .filter(|v| !v.trim().is_empty())
            .unwrap_or_else(|| {
                if s.clone_voice_id.trim().is_empty() { code } else { s.clone_voice_id.clone() }
            });
        let p = sj_ai::CloudCloneTts {
            base: if s.clone_api_base.trim().is_empty() { "https://api.xinruiai.cn".into() } else { s.clone_api_base.clone() },
            key: s.clone_api_key.clone(),
            voice_id: vid,
            model_code: if s.clone_model_code.trim().is_empty() { "cosyvoice-v3.5-plus".into() } else { s.clone_model_code.clone() },
            speed: s.task.speed,
            volume: s.task.volume,
        };
        match sj_ai::cloud_clone_tts(&p, &text).await {
            Ok(b) => b,
            Err(e) => return Json(json!({"ok": false, "error": format!("{e:#}")})),
        }
    } else {
        // 原版本地克隆：每个克隆音色自带参考音与提示文本，选谁就用谁的（没有才回落到全局参考音）
        let roots = voice_sample_roots(&s);
        let chosen = sj_ai::find_clone_voice(&roots, "CosyVoiceCopy", &voice)
            .or_else(|| sj_ai::find_clone_voice(&roots, "CosyVoiceCopy", &s.task.voice_name));
        let (ref_wav, prompt) = match chosen {
            Some(c) => (
                c.audio_path.map(|p| p.to_string_lossy().to_string()).unwrap_or_else(|| cfg.voice_ref_wav.clone()),
                c.prompt_text.unwrap_or_else(|| cfg.voice_prompt_text.clone()),
            ),
            None => (cfg.voice_ref_wav.clone(), cfg.voice_prompt_text.clone()),
        };
        if ref_wav.trim().is_empty() {
            return Json(json!({"ok": false,
                "error": "当前是 CosyVoice 本机配音，请先在「配音管理 → 参数配置」填参考音 wav；或配置火山 appid/token"}));
        }
        // 原版进配音页就 `/health` 探一次、没起就拉 `service.py`；我们在这里确保一次
        let roots = sj_core::local_service_roots(&s.voice_sample_dir);
        if let Err(e) = sj_ai::ensure_local_clone(&cfg.cosyvoice_url, &roots, 180).await {
            return Json(json!({"ok": false, "error": format!("{e:#}")}));
        }
        match sj_ai::tts(&cfg.cosyvoice_url, &text, &ref_wav, &prompt, s.task.speed).await {
            Ok(b) => b,
            Err(e) => return Json(json!({"ok": false, "error": format!("{e:#}")})),
        }
    };
    // 上游给的是 mp3（火山 2.0 / 微软）就统一转 24k wav，保持 /api/tts 的 wav 契约
    let bytes = if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" {
        bytes
    } else {
        let dir = sj_core::work_dir().join("tts");
        let _ = std::fs::create_dir_all(&dir);
        let mp3p = dir.join(format!("{}.mp3", sj_core::timestamp()));
        if let Err(e) = std::fs::write(&mp3p, &bytes) {
            return Json(json!({"ok": false, "error": format!("写入音频失败: {e}")}));
        }
        let Some(ff) = sj_core::find_tool("ffmpeg", &cfg.ffmpeg_dir) else {
            return Json(json!({"ok": false, "error": "找不到 ffmpeg，无法把配音音频转成 wav"}));
        };
        let wavp = dir.join(format!("{}_c.wav", sj_core::timestamp()));
        if let Err(e) = sj_media::transcode_audio(&ff, &mp3p, &wavp, 24000).await {
            return Json(json!({"ok": false, "error": format!("{e:#}")}));
        }
        let _ = std::fs::remove_file(&mp3p);
        match std::fs::read(&wavp) {
            Ok(b) => {
                let _ = std::fs::remove_file(&wavp);
                b
            }
            Err(e) => return Json(json!({"ok": false, "error": format!("读取 wav 失败: {e}")})),
        }
    };
    let _ = std::fs::create_dir_all(sj_core::work_dir());
    let dir = sj_core::work_dir().join("tts");
    let _ = std::fs::create_dir_all(&dir);
    let name = format!("{}.wav", sj_core::timestamp());
    let p = dir.join(&name);
    if let Err(e) = std::fs::write(&p, &bytes) {
        return Json(json!({"ok": false, "error": format!("写入音频失败: {e}")}));
    }
    Json(json!({"ok": true, "file": p.to_string_lossy(), "url": format!("/api/file?path={}", urlenc(&p.to_string_lossy())),
        "bytes": bytes.len(), "ms": t.elapsed().as_millis()}))
}

/// 原版试听样音的位置：`PeiYinDemo\<平台目录>\<code>.mp3`（原版运行目录里 294 个，与音色一一对应）。
///
/// 样音 / 克隆音色目录的候选根（设置里指定 → 程序目录向上 3 级 → 数据目录）
fn voice_sample_roots(s: &sj_core::SettingsFile) -> Vec<std::path::PathBuf> {
    let mut roots: Vec<std::path::PathBuf> = Vec::new();
    if !s.voice_sample_dir.trim().is_empty() {
        roots.push(std::path::PathBuf::from(s.voice_sample_dir.trim()));
    }
    if let Ok(exe) = std::env::current_exe() {
        let mut cur = exe.parent().map(|p| p.to_path_buf());
        for _ in 0..3 {
            let Some(d) = cur else { break };
            roots.push(d.clone());
            cur = d.parent().map(|p| p.to_path_buf());
        }
    }
    roots.push(sj_core::data_dir());
    roots
}

/// 找与音色一一对应的本地预置样音 `PeiYinDemo\<平台>\<code>.mp3`（原版试听就是播这个文件）
///
/// 查找顺序见 `voice_sample_roots`；命中即返回，未命中返回 None 交回现场合成。
fn find_voice_sample(s: &sj_core::SettingsFile, platform: &str, code: &str) -> Option<std::path::PathBuf> {
    let c = code.trim();
    // 音色 code 直接拼文件名：只挡路径分隔符与越界，克隆音色的名字是中文，必须放行
    if c.is_empty() || c.contains('/') || c.contains('\\') || c.contains("..") {
        return None;
    }
    let sub = if platform.contains("火山") {
        "Huoshan"
    } else if platform.contains("阿里") && platform.contains("克隆") {
        "AliCopy"
    } else if platform.contains("阿里") {
        "Aliyun"
    } else if platform.contains("腾讯") {
        "Tencent"
    } else if platform.contains("克隆") || platform.to_ascii_lowercase().contains("cosy") {
        "CosyVoiceCopy"
    } else {
        return None; // 微软是本版新增平台，原版没有样音目录
    };
    let file = format!("{}.mp3", code.trim());
    for r in voice_sample_roots(s) {
        for base in [r.join("PeiYinDemo"), r.clone()] {
            let p = base.join(sub).join(&file);
            if p.is_file() {
                return Some(p);
            }
        }
    }
    None
}

fn urlenc(s: &str) -> String {
    let mut o = String::new();
    for b in s.as_bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' | b'/' | b':' => o.push(*b as char),
            _ => o.push_str(&format!("%{:02X}", b)),
        }
    }
    o
}

// ---------------------------------------------------------------- 工具页小工具

/// 取 body 里的字符串数组（工具页多选/文件夹列表用）
fn str_list(body: &Value, key: &str) -> Vec<String> {
    body.get(key)
        .and_then(|v| v.as_array())
        .map(|a| {
            a.iter()
                .filter_map(|x| x.as_str())
                .filter(|s| !s.trim().is_empty())
                .map(|s| s.to_string())
                .collect()
        })
        .unwrap_or_default()
}

fn file_name_of(p: &str) -> String {
    Path::new(p)
        .file_name()
        .map(|x| x.to_string_lossy().to_string())
        .unwrap_or_else(|| p.to_string())
}

/// 工具页的导出目录：body.dir 优先，否则用任务输出目录
fn pick_dir(body: &Value, out_dir: &Path) -> PathBuf {
    let d = body.get("dir").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
    if d.is_empty() {
        out_dir.to_path_buf()
    } else {
        PathBuf::from(d)
    }
}

/// 输出路径：body.name 优先（强制 .mp4），否则 `<原名>_<后缀>.mp4`
fn out_for(dir: &PathBuf, body: &Value, input: &str, suffix: &str) -> PathBuf {
    std::fs::create_dir_all(dir).ok();
    let name = body.get("name").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
    let file = if name.is_empty() {
        let stem = Path::new(input)
            .file_stem()
            .map(|x| x.to_string_lossy().to_string())
            .unwrap_or_else(|| "输出".into());
        format!("{}_{}.mp4", sj_core::safe_name(&stem), suffix)
    } else {
        let stem = Path::new(&name)
            .file_stem()
            .map(|x| x.to_string_lossy().to_string())
            .unwrap_or_else(|| name.clone());
        format!("{stem}.mp4")
    };
    dir.join(file)
}

/// 读取 `pipei`：可以是 JSON 数组，也可以是 pipei.json 的路径（前端「生成 → 审核修改 → 导出」复用的就是数组）
fn parse_pipei_arg(v: &Value) -> Result<Vec<sj_pipeline::duanju::PipeiItem>, String> {
    if let Some(p) = v.as_str() {
        let txt = std::fs::read_to_string(p).map_err(|e| format!("读取 pipei 失败: {e}"))?;
        return serde_json::from_str(&txt).map_err(|e| format!("pipei JSON 解析失败: {e}"));
    }
    serde_json::from_value(v.clone()).map_err(|e| format!("pipei JSON 解析失败: {e}"))
}

/// 按设置里的「配音方式」组装配音平台（短剧 / 影视 导出用）。
/// 与主流程 `TaskJob::voice_kind` 同一套判定：含「火山/volcano」→ 火山，含「克隆/cosy」→ 本地 CosyVoice，其余 → 微软 Edge。
fn build_tts_kind(cfg: &sj_core::Config, s: &sj_core::SettingsFile) -> sj_pipeline::tts_block::TtsKind {
    use sj_pipeline::tts_block::TtsKind;
    let p = s.task.voice_platform.as_str();
    let low = p.to_lowercase();
    if p.contains("火山") || low.contains("volcano") {
        return TtsKind::Volcano {
            app_id: s.volcano_tts_app_id.clone(),
            token: s.volcano_tts_token.clone(),
            cluster: if s.volcano_cluster.trim().is_empty() { "volcano_tts".into() } else { s.volcano_cluster.clone() },
            api_key: s.volcano_tts_api_key.clone(),
            uid: if s.volcano_tts_uid.trim().is_empty() { s.volcano_tts_app_id.clone() } else { s.volcano_tts_uid.clone() },
            voice: s.task.voice_code.clone(),
            speed: s.task.speed,
            pitch: s.task.pitch,
            volume: s.task.volume,
        };
    }
    if low.contains("cosy") || p.contains("克隆") {
        // 选中的是哪个克隆音色就用它自己的参考音（原版 `PeiYinDemo\CosyVoiceCopy\<名字>.json`）
        let roots = voice_sample_roots(s);
        let chosen = sj_ai::find_clone_voice(&roots, "CosyVoiceCopy", &s.task.voice_name)
            .or_else(|| sj_ai::find_clone_voice(&roots, "CosyVoiceCopy", &s.task.voice_code));
        let (ref_wav, prompt) = match chosen {
            Some(c) => (
                c.audio_path.map(|x| x.to_string_lossy().to_string()).unwrap_or_else(|| cfg.voice_ref_wav.clone()),
                c.prompt_text.unwrap_or_else(|| cfg.voice_prompt_text.clone()),
            ),
            None => (cfg.voice_ref_wav.clone(), cfg.voice_prompt_text.clone()),
        };
        return TtsKind::Cosy {
            url: cfg.cosyvoice_url.clone(),
            ref_wav,
            prompt,
            speed: s.task.speed,
        };
    }
    // 原版配音方式还有三条：阿里配音 / 腾讯配音 / 云端阿里克隆（顺序同原版下拉）
    if p.contains("云端") || low.contains("cloud") {
        let roots = voice_sample_roots(s);
        let vid = sj_ai::find_clone_voice(&roots, "AliCopy", &s.task.voice_name)
            .and_then(|c| c.voice_id)
            .filter(|v| !v.trim().is_empty())
            .unwrap_or_else(|| {
                if s.clone_voice_id.trim().is_empty() { s.task.voice_code.clone() } else { s.clone_voice_id.clone() }
            });
        return TtsKind::CloudClone {
            base: if s.clone_api_base.trim().is_empty() { "https://api.xinruiai.cn".into() } else { s.clone_api_base.clone() },
            key: s.clone_api_key.clone(),
            voice_id: vid,
            model_code: if s.clone_model_code.trim().is_empty() { "cosyvoice-v3.5-plus".into() } else { s.clone_model_code.clone() },
            speed: s.task.speed,
            volume: s.task.volume,
        };
    }
    if p.contains("阿里") || low.contains("aliyun") {
        return TtsKind::Aliyun {
            access_key_id: s.aliyun_access_key_id.clone(),
            access_key_secret: s.aliyun_access_key_secret.clone(),
            appkey: s.aliyun_nls_appkey.clone(),
            voice: s.task.voice_code.clone(),
            speed: s.task.speed,
            pitch: s.task.pitch,
            volume: s.task.volume,
        };
    }
    if p.contains("腾讯") || low.contains("tencent") {
        return TtsKind::Tencent {
            secret_id: s.tencent_secret_id.clone(),
            secret_key: s.tencent_secret_key.clone(),
            voice: s.task.voice_code.clone(),
            speed: s.task.speed,
            volume: s.task.volume,
        };
    }
    TtsKind::Edge(sj_ai::EdgeTts {
        voice: if s.task.voice_code.trim().is_empty() { "zh-CN-XiaoxiaoNeural".into() } else { s.task.voice_code.clone() },
        rate: s.task.speed.max(0.1),
        pitch: s.task.pitch,
        volume: s.task.volume,
    })
}

/// 短剧 / 影视共用出口：配音（逐段 wav）→ 基础画面（按配音三档变速）→ 合流 → 字幕烧录 → 剪映草稿。
#[allow(clippy::too_many_arguments)]
async fn export_pipei_to_files(
    cfg: &sj_core::Config,
    s: &sj_core::SettingsFile,
    tools: &sj_pipeline::Tools,
    path: &str,
    info: &sj_media::MediaInfo,
    items: Vec<sj_pipeline::duanju::PipeiItem>,
    body: &Value,
    prefix: &str,
) -> Value {
    let width = body.get("width").and_then(|v| v.as_u64()).unwrap_or(info.width as u64) as u32;
    let height = body.get("height").and_then(|v| v.as_u64()).unwrap_or(info.height as u64) as u32;
    let fps = body.get("fps").and_then(|v| v.as_f64()).unwrap_or(if info.fps > 1.0 { info.fps } else { 30.0 });
    let stem = sj_core::safe_name(&Path::new(path).file_stem().map(|x| x.to_string_lossy().to_string()).unwrap_or_else(|| prefix.into()));
    let work = sj_core::work_dir().join(format!("{}-{}-{}", prefix, sj_core::timestamp(), stem));
    let out_name = body
        .get("out_name")
        .and_then(|v| v.as_str())
        .map(|x| sj_core::safe_name(x.trim()))
        .filter(|x| !x.is_empty())
        .unwrap_or_else(|| format!("{}_{}", stem, prefix));
    let out_dir = PathBuf::from(&cfg.out_dir).join("处理成功");
    let _ = std::fs::create_dir_all(&out_dir);
    let out_mp4 = out_dir.join(format!("{}.mp4", out_name));
    let tts = build_tts_kind(cfg, s);

    // 1) 配音（原版 DubAllAsync：只给解说段配音，逐段落盘 wav）
    let work1 = work.clone();
    let dubs = match sj_pipeline::duanju::dub_items(&tools.ffmpeg, &items, &tts, &work1).await {
        Ok(v) => v,
        Err(e) => return json!({"ok": false, "error": e}),
    };
    let pad_sec = s.jianying.end_padding_ms as f64 / 1000.0;
    let targets = sj_pipeline::duanju::plan_targets(&items, &dubs, pad_sec);
    // 2) 基础画面（解说段按配音时长走原版三档变速，画面跟着解说结束）
    let base = match sj_pipeline::duanju::render_base_video(&tools.ffmpeg, &items, Some(&targets), path, width, height, fps, &work).await {
        Ok(p) => p,
        Err(e) => return json!({"ok": false, "error": e}),
    };
    // 3) 音轨合流
    let muxed = work.join("muxed.mp4");
    let muxed = match sj_pipeline::duanju::mux_av(&tools.ffmpeg, &items, &dubs, &targets, path, &base, &work, &muxed).await {
        Ok(p) => p,
        Err(e) => return json!({"ok": false, "error": e}),
    };
    // 4) 字幕烧录（解说字幕，样式取「字幕配置」）
    let mut burned = false;
    let burn = body.get("burn_sub").and_then(|v| v.as_bool()).unwrap_or(true);
    let lines = sj_pipeline::duanju::narration_lines(&items, &targets, s.jianying.max_chars());
    let mut final_src = muxed.clone();
    if burn && !lines.is_empty() {
        let fonts = cfg.base_data_dir().map(|d| d.join("JyBag").join("Font"));
        match sj_pipeline::duanju::burn_subtitles(&tools.ffmpeg, &s.task, &muxed, &lines, &[], width, height, fonts.as_deref(), &work).await {
            Ok(p) => {
                burned = true;
                final_src = p;
            }
            Err(e) => return json!({"ok": false, "error": e}),
        }
    }
    if let Err(e) = tokio::fs::copy(&final_src, &out_mp4).await {
        return json!({"ok": false, "error": format!("写出成片失败: {e}")});
    }
    // 5) 剪映草稿（原版 ExportJianyingNewAsync：配音 wav + 多源片段 + 变速子段 + 文本/关键词/花字/BGM）
    let mut draft_path = String::new();
    let mut draft_note = String::new();
    if body.get("draft").and_then(|v| v.as_bool()).unwrap_or(false) {
        let root = if s.jianying.jianying_dir.trim().is_empty() {
            sj_core::data_dir().join("jianying")
        } else {
            PathBuf::from(s.jianying.jianying_dir.trim())
        };
        let dname = body
            .get("draft_name")
            .and_then(|v| v.as_str())
            .map(|x| sj_core::safe_name(x.trim()))
            .filter(|x| !x.is_empty())
            .unwrap_or_else(|| format!("{}_{}_{}", prefix, stem, sj_core::timestamp()));
        let bag = cfg.base_data_dir().map(|d| d.join("JyBag"));
        let o = sj_pipeline::duanju::DuanjuDraft {
            root: &root,
            name: &dname,
            jy: &s.jianying,
            task: &s.task,
            main_video: path,
            main_w: info.width,
            main_h: info.height,
            main_dur: info.duration,
            bag: bag.as_deref(),
            bgm_dir: &cfg.bgm_dir,
            ffmpeg: &tools.ffmpeg,
            ffprobe: &tools.ffprobe,
        };
        let model = {
            let m = body.get("llm_model").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
            if m.is_empty() { cfg.llm_model.clone() } else { m }
        };
        match sj_pipeline::duanju::export_draft(cfg, &model, &o, &items, &dubs, &targets).await {
            Ok(p) => draft_path = p.to_string_lossy().to_string(),
            Err(e) => draft_note = e,
        }
    }
    json!({
        "ok": true,
        "out": out_mp4.to_string_lossy(),
        "count": items.len(),
        "items": items,
        "targets": targets,
        "burned": burned,
        "sub_lines": lines.len(),
        "draft": draft_path,
        "draft_error": draft_note,
        "url": format!("/api/file?path={}", urlenc(&out_mp4.to_string_lossy())),
        "work": work.to_string_lossy(),
    })
}

/// POST /api/duanju/analyze {path, video_model?} —— 原版短剧「解析视频」：多模态识别场景 + 剧情分析
/// POST /api/duanju/export {path, pipei?|生成参数, burn_sub?, draft?, draft_name?, width?, height?, fps?, out_name?}
/// 原版短剧一步出片：PipeiItem（可用前端已生成的 pipei 复用）→ 配音 → 基础画面（按配音三档变速）
/// → 合流 → 字幕烧录 → 剪映草稿
async fn api_duanju_export(State(app): State<Arc<App>>, Json(body): Json<Value>) -> impl IntoResponse {
    let cfg = app.cfg();
    let s = app.settings();
    let path = body.get("path").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
    if path.is_empty() || !Path::new(&path).is_file() {
        return Json(json!({"ok": false, "error": "视频不存在"}));
    }
    let tools = match ensure_tools(&app).await {
        Ok(t) => t,
        Err(e) => return Json(json!({"ok": false, "error": format!("{e:#}")})),
    };
    let info = match sj_media::probe(&tools.ffprobe, Path::new(&path)) {
        Ok(i) => i,
        Err(e) => return Json(json!({"ok": false, "error": format!("探测视频失败: {e:#}")})),
    };
    let items = if let Some(pf) = body.get("pipei").filter(|v| !v.is_null()) {
        match parse_pipei_arg(pf) {
            Ok(v) if !v.is_empty() => v,
            Ok(_) => return Json(json!({"ok": false, "error": "pipei 里没有片段"})),
            Err(e) => return Json(json!({"ok": false, "error": e})),
        }
    } else {
        let mut opt = duanju_options(&body);
        if let Some(jw) = body.get("jiewei_path").and_then(|v| v.as_str()).filter(|x| !x.trim().is_empty()) {
            let d = sj_media::probe(&tools.ffprobe, Path::new(jw)).map(|m| m.duration).unwrap_or(0.0);
            opt.jiewei_video = Some((jw.to_string(), d));
        }
        match sj_pipeline::duanju::run_generate_all(&cfg, &path, &s.api_key, &opt).await {
            Ok(v) => v,
            Err(e) => return Json(json!({"ok": false, "error": e})),
        }
    };
    Json(export_pipei_to_files(&cfg, &s, &tools, &path, &info, items, &body, "短剧解说").await)
}

async fn api_duanju_analyze(State(app): State<Arc<App>>, Json(body): Json<Value>) -> impl IntoResponse {
    let cfg = app.cfg();
    let s = app.settings();
    let path = body.get("path").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
    if path.is_empty() || !Path::new(&path).is_file() {
        return Json(json!({"ok": false, "error": "视频不存在"}));
    }
    let model = body.get("video_model").and_then(|v| v.as_str()).unwrap_or("").to_string();
    match sj_pipeline::duanju::analyze_video(&cfg, &s.api_key, &path, &model).await {
        Ok((groups, scenes, juqing)) => Json(json!({
            "ok": true, "groups": groups, "scenes": scenes, "juqing": juqing,
            "group_count": groups.len(), "scene_count": scenes.len(),
        })),
        Err(e) => Json(json!({"ok": false, "error": e})),
    }
}

/// 从请求体组装短剧生成参数（原先「导出 pipei」与「开始生成」两处各抄了一遍，现合并）
fn duanju_options(body: &Value) -> sj_pipeline::duanju::DuanjuOptions {
    let used = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    sj_pipeline::duanju::DuanjuOptions {
        video_model: body.get("video_model").and_then(|v| v.as_str()).unwrap_or("").to_string(),
        llm_model: body.get("llm_model").and_then(|v| v.as_str()).unwrap_or("").to_string(),
        kaitou_mode: body
            .get("kaitou_mode")
            .and_then(|v| v.as_str())
            .filter(|x| !x.trim().is_empty())
            .map(|x| x.to_string()),
        need_jieshuo: body.get("need_jieshuo").and_then(|v| v.as_bool()).unwrap_or(true),
        ratio_percent: body.get("ratio_percent").and_then(|v| v.as_i64()).unwrap_or(80) as i32,
        yasuo_mode: body.get("yasuo_mode").and_then(|v| v.as_str()).unwrap_or("auto").to_string(),
        yasuo_think: body.get("yasuo_think").and_then(|v| v.as_bool()).unwrap_or(false),
        lang_name: body.get("lang_name").and_then(|v| v.as_str()).unwrap_or("中文").to_string(),
        jieshuo_req: body.get("jieshuo_req").and_then(|v| v.as_str()).map(|x| x.to_string()),
        rand_pick: (used as usize) % 5,
        rand_gaoguang: (used as usize / 5) % 3,
        ..Default::default()
    }
}

/// POST /api/duanju/generate {path, kaitou_mode?, need_jieshuo?, ratio_percent?, yasuo_mode?, lang_name?, llm_model?, video_model?, jiewei?}
/// 原版短剧「开始生成」：解析 → 开头 → 正片（解说/纯片）→ 结尾成片 → 输出 PipeiItem 列表（落盘 pipei.json）
async fn api_duanju_generate(State(app): State<Arc<App>>, Json(body): Json<Value>) -> impl IntoResponse {
    let cfg = app.cfg();
    let s = app.settings();
    let path = body.get("path").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
    if path.is_empty() || !Path::new(&path).is_file() {
        return Json(json!({"ok": false, "error": "视频不存在"}));
    }
    let mut opt = duanju_options(&body);
    if let Some(jw) = body.get("jiewei_path").and_then(|v| v.as_str()).filter(|x| !x.trim().is_empty()) {
        let d = match ensure_tools(&app).await {
            Ok(t) => sj_media::probe(&t.ffprobe, Path::new(jw)).map(|m| m.duration).unwrap_or(0.0),
            Err(_) => 0.0,
        };
        opt.jiewei_video = Some((jw.to_string(), d));
    }
    match sj_pipeline::duanju::run_generate_all(&cfg, &path, &s.api_key, &opt).await {
        Ok(items) => {
            let work = sj_core::work_dir();
            let _ = std::fs::create_dir_all(&work);
            let p = work.join(format!("duanju_pipei_{}.json", sj_core::timestamp()));
            let _ = std::fs::write(&p, serde_json::to_string_pretty(&items).unwrap_or_else(|_| "[]".into()));
            Json(json!({
                "ok": true, "count": items.len(), "items": items,
                "pipei_path": p.to_string_lossy(),
                "pipei_url": format!("/api/file?path={}", urlenc(&p.to_string_lossy())),
            }))
        }
        Err(e) => Json(json!({"ok": false, "error": e})),
    }
}

// ──────────────────────────── 影视解说（原版 YingShiJieShuo） ────────────────────────────

/// 解析请求里的 `analysis`（可以是 JSON 对象，也可以是 yingshi_analysis_*.json 的路径）
fn read_analysis(v: Option<&Value>) -> Result<Value, String> {
    match v {
        None | Some(Value::Null) => Err("缺少解析结果 analysis".into()),
        Some(Value::String(p)) => {
            let txt = std::fs::read_to_string(p).map_err(|e| format!("读取解析结果失败: {e}"))?;
            serde_json::from_str(&txt).map_err(|e| format!("解析结果 JSON 解析失败: {e}"))
        }
        Some(o) => Ok(o.clone()),
    }
}

/// analysis + 页面参数 → `YingshiParams`
fn yingshi_params(a: &Value, body: &Value) -> Result<sj_pipeline::yingshi::YingshiParams, String> {
    let srt: Vec<sj_media::Segment> = serde_json::from_value(a.get("srt").cloned().unwrap_or(json!([])))
        .map_err(|e| format!("字幕数据异常: {e}"))?;
    let scenes: Vec<sj_pipeline::yingshi::FrameScene> = serde_json::from_value(a.get("scenes").cloned().unwrap_or(json!([])))
        .map_err(|e| format!("镜头数据异常: {e}"))?;
    let str_of = |k: &str, d: &str| body.get(k).and_then(|v| v.as_str()).unwrap_or(d).trim().to_string();
    let film = {
        let f = str_of("film", "");
        if !f.is_empty() { f } else { a.get("film").and_then(|v| v.as_str()).unwrap_or("影视作品").to_string() }
    };
    let juqing = {
        let j = str_of("juqing", "");
        if !j.is_empty() { j } else { a.get("juqing").and_then(|v| v.as_str()).unwrap_or("").to_string() }
    };
    let duration = body
        .get("duration")
        .and_then(|v| v.as_f64())
        .or_else(|| a.get("duration").and_then(|v| v.as_f64()))
        .unwrap_or(0.0);
    let shichang_sec = body
        .get("shichang_sec")
        .and_then(|v| v.as_f64())
        .or_else(|| a.get("shichang_sec").and_then(|v| v.as_f64()))
        .filter(|v| *v > 0.0)
        .unwrap_or_else(|| {
            let d = if duration > 0.0 { duration / 3.0 } else { 300.0 };
            d.max(60.0)
        });
    Ok(sj_pipeline::yingshi::YingshiParams {
        film,
        duration,
        shichang_sec,
        yuanpian_mode: {
            let m = str_of("yuanpian_mode", "");
            if m.is_empty() { "自动穿插".into() } else { m }
        },
        shijiao: {
            let v = str_of("shijiao", "");
            if v.is_empty() { "第三人称视角".into() } else { v }
        },
        script_mode: {
            let m = str_of("mode", "ai");
            if m == "myscript" { "myscript".into() } else { "ai".into() }
        },
        juqing,
        srt,
        scenes,
    })
}

/// POST /api/yingshi/parse {path, film?, juqing?, video_model?}
/// 原版影视「解析」：字幕（缓存优先）→ 1 小时分段 + 逐段抽帧识别镜头 → 剧情摘要，结果落盘 yingshi_analysis_*.json
async fn api_yingshi_parse(State(app): State<Arc<App>>, Json(body): Json<Value>) -> impl IntoResponse {
    let cfg = app.cfg();
    let s = app.settings();
    let path = body.get("path").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
    if path.is_empty() || !Path::new(&path).is_file() {
        return Json(json!({"ok": false, "error": "视频不存在"}));
    }
    let tools = match ensure_tools(&app).await {
        Ok(t) => t,
        Err(e) => return Json(json!({"ok": false, "error": format!("{e:#}")})),
    };
    let info = match sj_media::probe(&tools.ffprobe, Path::new(&path)) {
        Ok(i) => i,
        Err(e) => return Json(json!({"ok": false, "error": format!("探测视频失败: {e:#}")})),
    };
    let work = sj_core::work_dir().join(format!("yingshi-{}", sj_core::timestamp()));
    let _ = std::fs::create_dir_all(&work);

    // 1) 字幕：缓存优先，其次按「字幕提取配置」
    let mut srt = sj_pipeline::asr_rec::read_cache(Path::new(&path)).unwrap_or_default();
    if srt.is_empty() {
        let acfg = sj_pipeline::asr_rec::AsrCfg {
            subtitle_source: &s.subtitle_source,
            zimu_api_key: &s.zimu_api_key,
            zimu_resource_id: &s.zimu_resource_id,
            upload_key: &s.api_key,
            local_url: cfg.asr_url(),
            engine: &cfg.asr_engine,
        };
        match sj_pipeline::asr_rec::recognize_file(&tools.ffmpeg, Path::new(&path), &acfg, &work).await {
            Ok((segs, _)) => {
                if segs.is_empty() {
                    return Json(json!({"ok": false, "error": "字幕提取结果为空，请检查「字幕提取配置」"}));
                }
                let _ = sj_pipeline::asr_rec::write_cache(Path::new(&path), &segs);
                srt = segs;
            }
            Err(e) => return Json(json!({"ok": false, "error": format!("字幕提取失败: {e:#}")})),
        }
    }

    let film = {
        let f = body.get("film").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
        if !f.is_empty() {
            f
        } else {
            Path::new(&path).file_stem().map(|x| x.to_string_lossy().to_string()).unwrap_or_else(|| "影视作品".into())
        }
    };
    let video_model = {
        let m = body.get("video_model").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
        if !m.is_empty() { m } else { s.models.video_analysis.model.clone() }
    };

    // 2) 抽帧识别镜头（原版 RecognizeFramesAsync）
    let scenes = match sj_pipeline::yingshi::recognize_scenes(
        &cfg,
        &video_model,
        &s.api_key,
        &tools.ffmpeg,
        Path::new(&path),
        &srt,
        &film,
        info.duration,
        &work,
    )
    .await
    {
        Ok(v) => v,
        Err(e) => return Json(json!({"ok": false, "error": e})),
    };

    // 3) 剧情摘要（原版 EnsureJuqingAsync，失败降级为空）
    let mut params = sj_pipeline::yingshi::YingshiParams {
        film: film.clone(),
        duration: info.duration,
        shichang_sec: (info.duration / 3.0).max(60.0),
        yuanpian_mode: {
            let m = body.get("yuanpian_mode").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
            if m.is_empty() { "自动穿插".into() } else { m }
        },
        shijiao: "第三人称视角".into(),
        script_mode: "ai".into(),
        juqing: body.get("juqing").and_then(|v| v.as_str()).unwrap_or("").to_string(),
        srt: srt.clone(),
        scenes: scenes.clone(),
    };
    let juqing = sj_pipeline::yingshi::ensure_juqing(&cfg, &s.models.plot.model, &params)
        .await
        .unwrap_or_default();
    params.juqing = juqing.clone();

    let analysis = json!({
        "path": path,
        "film": film,
        "duration": info.duration,
        "width": info.width,
        "height": info.height,
        "fps": info.fps,
        "srt": srt,
        "scenes": scenes,
        "juqing": juqing,
        "shichang_sec": params.shichang_sec,
        "yuanpian_mode": params.yuanpian_mode,
        "shijiao": params.shijiao,
    });
    let ap = work.join("analysis.json");
    let _ = std::fs::write(&ap, serde_json::to_string_pretty(&analysis).unwrap_or_else(|_| "{}".into()));
    Json(json!({
        "ok": true,
        "analysis_path": ap.to_string_lossy(),
        "url": format!("/api/file?path={}", urlenc(&ap.to_string_lossy())),
        "film": analysis["film"],
        "duration": info.duration,
        "srt_count": analysis["srt"].as_array().map(|a| a.len()).unwrap_or(0),
        "srt": analysis["srt"],
        "scenes": analysis["scenes"],
        "scene_count": analysis["scenes"].as_array().map(|a| a.len()).unwrap_or(0),
        "juqing": analysis["juqing"],
        "shichang_sec": analysis["shichang_sec"],
    }))
}

/// POST /api/yingshi/chat {analysis, mode, messages:[{role,content}], user, ...页面参数}
/// 原版影视「对话式写稿」：系统提示词 + 对话历史 + 当前用户消息 → 回复；带回【解说文案】时解析脚本
async fn api_yingshi_chat(State(app): State<Arc<App>>, Json(body): Json<Value>) -> impl IntoResponse {
    let cfg = app.cfg();
    let s = app.settings();
    let analysis = match read_analysis(body.get("analysis")) {
        Ok(v) => v,
        Err(e) => return Json(json!({"ok": false, "error": e})),
    };
    let params = match yingshi_params(&analysis, &body) {
        Ok(p) => p,
        Err(e) => return Json(json!({"ok": false, "error": e})),
    };
    let user = body.get("user").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
    if user.is_empty() {
        return Json(json!({"ok": false, "error": "请输入要发送的内容"}));
    }
    let system = if params.script_mode == "myscript" {
        sj_pipeline::yingshi::my_script_system_prompt(&params)
    } else {
        sj_pipeline::yingshi::ai_create_system_prompt(&params)
    };
    let mut history = String::new();
    if let Some(arr) = body.get("messages").and_then(|v| v.as_array()) {
        for m in arr {
            let role = m.get("role").and_then(|v| v.as_str()).unwrap_or("assistant");
            let content = m.get("content").and_then(|v| v.as_str()).unwrap_or("").trim();
            if content.is_empty() {
                continue;
            }
            let _ = std::fmt::Write::write_fmt(
                &mut history,
                format_args!("{}：{}\n", if role == "user" { "用户" } else { "助手" }, content),
            );
        }
    }
    let prompt = format!(
        "{}\n\n# 对话历史\n{}\n\n# 当前用户消息\n{}\n\n请回复用户。如果本轮需要给出或更新完整解说文案，必须按系统提示中的格式完整输出【解说文案】。",
        system,
        if history.is_empty() { "（无）" } else { &history },
        user
    );
    let model = {
        let m = body.get("llm_model").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
        if m.is_empty() { s.models.script.model.clone() } else { m }
    };
    let o = sj_ai::ChatOpts {
        base: cfg.llm_base.clone(),
        key: cfg.llm_key.clone(),
        model,
        system: prompt,
        user,
        temperature: 0.9,
    };
    match sj_ai::chat(&o).await {
        Ok(reply) => {
            let script = sj_pipeline::yingshi::extract_final_script(&reply);
            Json(json!({
                "ok": true,
                "reply": reply,
                "has_script": script.is_some(),
                "script": script,
                "script_count": script.as_ref().map(|v| sj_pipeline::yingshi::script_count_text(v)),
            }))
        }
        Err(e) => Json(json!({"ok": false, "error": format!("{e:#}")})),
    }
}

/// POST /api/yingshi/export {analysis, script?:{items}|{text}, shichang_sec?, yuanpian_mode?, burn_sub?, draft?, ...}
/// 原版影视「确认并匹配」：脚本 → 原声本地定位 → 时长预算 → AI 逐句匹配画面 → 配音 → 成片/剪映草稿
async fn api_yingshi_export(State(app): State<Arc<App>>, Json(body): Json<Value>) -> impl IntoResponse {
    let cfg = app.cfg();
    let s = app.settings();
    let analysis = match read_analysis(body.get("analysis")) {
        Ok(v) => v,
        Err(e) => return Json(json!({"ok": false, "error": e})),
    };
    let path = analysis.get("path").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
    if path.is_empty() || !Path::new(&path).is_file() {
        return Json(json!({"ok": false, "error": "视频不存在"}));
    }
    let tools = match ensure_tools(&app).await {
        Ok(t) => t,
        Err(e) => return Json(json!({"ok": false, "error": format!("{e:#}")})),
    };
    let info = match sj_media::probe(&tools.ffprobe, Path::new(&path)) {
        Ok(i) => i,
        Err(e) => return Json(json!({"ok": false, "error": format!("探测视频失败: {e:#}")})),
    };
    let params = match yingshi_params(&analysis, &body) {
        Ok(p) => p,
        Err(e) => return Json(json!({"ok": false, "error": e})),
    };

    // 脚本：优先用前端编辑后的 items，其次从文案里抽【解说文案】
    let mut script: Vec<sj_pipeline::yingshi::ScriptItem> = if let Some(items) = body.pointer("/script/items") {
        match serde_json::from_value(items.clone()) {
            Ok(v) => v,
            Err(e) => return Json(json!({"ok": false, "error": format!("脚本文本行异常: {e}")})),
        }
    } else {
        let text = body.pointer("/script/text").and_then(|v| v.as_str()).unwrap_or("").to_string();
        if text.trim().is_empty() {
            return Json(json!({"ok": false, "error": "缺少解说文案"}));
        }
        sj_pipeline::yingshi::extract_final_script(&text)
            .or_else(|| sj_pipeline::yingshi::parse_script_block(&text))
            .unwrap_or_else(|| sj_pipeline::yingshi::split_plain_text(&text))
    };
    if script.is_empty() {
        return Json(json!({"ok": false, "error": "文案里没有可用内容"}));
    }
    // 原声本地定位 → 时长预算（原版 LocateSrtSegmentsLocally + BuildDurationBudget）
    let missed = sj_pipeline::yingshi::locate_srt_segments(&mut script, &params.srt);
    sj_pipeline::yingshi::build_duration_budget(&mut script, params.shichang_sec);
    // AI 逐句匹配画面（原版 MatchFramesForScriptAsync）
    let items = match sj_pipeline::yingshi::match_frames(&cfg, &s.models.match_shot.model, &params, &script, &path).await {
        Ok(v) => v,
        Err(e) => return Json(json!({"ok": false, "error": e})),
    };
    let mut resp = export_pipei_to_files(&cfg, &s, &tools, &path, &info, items, &body, "影视解说").await;
    if let Some(o) = resp.as_object_mut() {
        o.insert("script".into(), json!(script));
        o.insert("not_located".into(), json!(missed));
        o.insert("shichang_sec".into(), json!(params.shichang_sec));
    }
    Json(resp)
}

async fn api_asr(State(app): State<Arc<App>>, Json(body): Json<Value>) -> impl IntoResponse {
    let cfg = app.cfg();
    let s = app.settings();
    let path = body.get("path").and_then(|v| v.as_str()).unwrap_or("").to_string();
    if path.trim().is_empty() {
        return Json(json!({"ok": false, "error": "缺少视频路径"}));
    }
    let tools = match ensure_tools(&app).await {
        Ok(t) => t,
        Err(e) => return Json(json!({"ok": false, "error": format!("{e:#}")})),
    };
    let work = sj_core::work_dir().join(format!("asr-{}", sj_core::timestamp()));
    let _ = std::fs::create_dir_all(&work);
    let acfg = sj_pipeline::asr_rec::AsrCfg {
        subtitle_source: &s.subtitle_source,
        zimu_api_key: &s.zimu_api_key,
        zimu_resource_id: &s.zimu_resource_id,
        upload_key: &s.api_key,
        local_url: cfg.asr_url(),
        engine: &cfg.asr_engine,
    };
    match sj_pipeline::asr_rec::recognize_file(&tools.ffmpeg, Path::new(&path), &acfg, &work).await {
        Ok((segs, engine)) => {
            let text = segs.iter().map(|x| x.text.trim()).collect::<Vec<_>>().join("");
            // 顺手落一份 SRT / TXT / 字幕 JSON，工具页可直接用
            let srt = work.join("out.srt");
            let _ = sj_media::write_srt(&segs, &srt);
            let txt = work.join("out.txt");
            let _ = std::fs::write(&txt, &text);
            let sjp = work.join("srt.json");
            let _ = sj_pipeline::asr_rec::write_srt_json(&sjp, &segs);
            Json(json!({"ok": true, "text": text, "segments": segs, "language": "zh",
                "srt": srt.to_string_lossy(), "txt": txt.to_string_lossy(),
                "srt_url": format!("/api/file?path={}", urlenc(&srt.to_string_lossy())),
                "txt_url": format!("/api/file?path={}", urlenc(&txt.to_string_lossy())),
                "source": s.subtitle_source, "engine": engine}))
        }
        Err(e) => Json(json!({"ok": false, "error": format!("字幕识别失败: {e:#}")})),
    }
}

/// POST /api/recognize {path} —— 批量页逐任务「识别字幕」（原版 TaskRecognizeSubtitle_Click / SubtitleModal）
/// 结果写入逐视频字幕缓存并返回 srt.json 路径，任务提交时作为 per_input.srt_json 传回，任务不再重复识别。
async fn api_recognize(State(app): State<Arc<App>>, Json(body): Json<Value>) -> impl IntoResponse {
    let cfg = app.cfg();
    let s = app.settings();
    let path = body.get("path").and_then(|v| v.as_str()).unwrap_or("").to_string();
    if path.trim().is_empty() || !Path::new(&path).is_file() {
        return Json(json!({"ok": false, "error": "视频不存在"}));
    }
    // 原版素材行「字幕三选一」：本地识别SRT【免费】/ AI提取SRT【方便】；
    // 不传 mode 时按「字幕提取配置」里选的来源走（默认行为不变）。
    let mode = body.get("mode").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
    let source = match mode.as_str() {
        "ai" => {
            if s.zimu_api_key.trim().is_empty() {
                return Json(json!({"ok": false,
                    "error": "AI 提取需要先在「字幕提取配置」填火山字幕 ApiKey；或改用「本地识别SRT」/「手动导入SRT」"}));
            }
            "volcano"
        }
        "local" => "local",
        _ => s.subtitle_source.as_str(),
    };
    let p = Path::new(&path);
    if mode.is_empty() {
        if let Some(segs) = sj_pipeline::asr_rec::read_cache(p) {
            let cp = sj_pipeline::asr_rec::cache_path(p);
            return Json(json!({"ok": true, "cached": true, "count": segs.len(),
                "srt_path": cp.to_string_lossy(),
                "srt_url": format!("/api/file?path={}", urlenc(&cp.to_string_lossy()))}));
        }
    }
    let tools = match ensure_tools(&app).await {
        Ok(t) => t,
        Err(e) => return Json(json!({"ok": false, "error": format!("{e:#}")})),
    };
    let work = sj_core::work_dir().join(format!("recog-{}", sj_core::timestamp()));
    let acfg = sj_pipeline::asr_rec::AsrCfg {
        subtitle_source: source,
        zimu_api_key: &s.zimu_api_key,
        zimu_resource_id: &s.zimu_resource_id,
        upload_key: &s.api_key,
        local_url: cfg.asr_url(),
        engine: &cfg.asr_engine,
    };
    match sj_pipeline::asr_rec::recognize_file(&tools.ffmpeg, p, &acfg, &work).await {
        Ok((segs, engine)) => {
            let cp = sj_pipeline::asr_rec::write_cache(p, &segs).unwrap_or_else(|| work.join("srt.json"));
            if !cp.is_file() {
                let _ = sj_pipeline::asr_rec::write_srt_json(&cp, &segs);
            }
            Json(json!({"ok": true, "cached": false, "count": segs.len(), "engine": engine,
                "srt_path": cp.to_string_lossy(),
                "srt_url": format!("/api/file?path={}", urlenc(&cp.to_string_lossy()))}))
        }
        Err(e) => Json(json!({"ok": false, "error": format!("{e:#}")})),
    }
}

/// POST /api/recognize/import {path, srt} —— 素材行「手动导入SRT【免费】」：
/// 读用户自己的 SRT，直接写成该视频的字幕缓存，后续任务不再跑识别。
async fn api_recognize_import(Json(body): Json<Value>) -> impl IntoResponse {
    let path = body.get("path").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
    let srt = body.get("srt").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
    if path.is_empty() || !Path::new(&path).is_file() {
        return Json(json!({"ok": false, "error": "视频不存在"}));
    }
    if srt.is_empty() || !Path::new(&srt).is_file() {
        return Json(json!({"ok": false, "error": "SRT 文件不存在"}));
    }
    match sj_pipeline::asr_rec::import_srt(Path::new(&path), Path::new(&srt)) {
        Ok((n, cp)) => Json(json!({"ok": true, "count": n,
            "srt_path": cp.to_string_lossy(),
            "srt_url": format!("/api/file?path={}", urlenc(&cp.to_string_lossy()))})),
        Err(e) => Json(json!({"ok": false, "error": format!("{e:#}")})),
    }
}

/// POST /api/test_fx {path, kind: "sweep"|"pip", seconds?} —— 批量页「测试扫光 / 测试画中画」预览
async fn api_test_fx(State(app): State<Arc<App>>, Json(body): Json<Value>) -> impl IntoResponse {
    let path = body.get("path").and_then(|v| v.as_str()).unwrap_or("").to_string();
    if path.trim().is_empty() || !Path::new(&path).is_file() {
        return Json(json!({"ok": false, "error": "请先导入视频"}));
    }
    let kind = body.get("kind").and_then(|v| v.as_str()).unwrap_or("sweep").to_string();
    let secs = body.get("seconds").and_then(|v| v.as_f64()).unwrap_or(5.0);
    let tools = match ensure_tools(&app).await {
        Ok(t) => t,
        Err(e) => return Json(json!({"ok": false, "error": format!("{e:#}")})),
    };
    let s = app.settings();
    let work = sj_core::work_dir().join(format!("fx-{}-{}", kind, sj_core::timestamp()));
    match sj_pipeline::direct::preview_sweep_pip(&tools.ffmpeg, Path::new(&path), &s.task, &kind, &work, secs).await {
        Ok(out) => Json(json!({"ok": true, "path": out.to_string_lossy(),
            "url": format!("/api/file?path={}", urlenc(&out.to_string_lossy()))})),
        Err(e) => Json(json!({"ok": false, "error": format!("{e:#}")})),
    }
}

// ---------------------------------------------------------------- 小工具

async fn api_tool(State(app): State<Arc<App>>, Json(body): Json<Value>) -> impl IntoResponse {
    let tool = body.get("tool").and_then(|v| v.as_str()).unwrap_or("");
    let tools = match ensure_tools(&app).await {
        Ok(t) => t,
        Err(e) => return Json(json!({"ok": false, "error": format!("{e:#}")})),
    };
    let s = app.settings();
    let out_dir = if s.task.output_path.trim().is_empty() {
        PathBuf::from(app.cfg().out_dir)
    } else {
        PathBuf::from(&s.task.output_path)
    };
    let _ = std::fs::create_dir_all(&out_dir);
    let work = sj_core::work_dir().join(format!("tool-{}", sj_core::timestamp()));
    let _ = std::fs::create_dir_all(&work);

    match tool {
        "triple_cover" => {
            let input = body.get("input").and_then(|v| v.as_str()).unwrap_or("").to_string();
            let stem = Path::new(&input).file_stem().map(|x| x.to_string_lossy().to_string()).unwrap_or_else(|| "封面".into());
            let dir = out_dir.join(format!("{}_三联图", sj_core::safe_name(&stem)));
            match sj_media::triple_cover(&tools.ffmpeg, Path::new(&input), &dir).await {
                Ok(files) => Json(json!({"ok": true, "files": files.iter().map(|p| p.to_string_lossy()).collect::<Vec<_>>(),
                    "dir": dir.to_string_lossy(),
                    "urls": files.iter().map(|p| format!("/api/file?path={}", urlenc(&p.to_string_lossy()))).collect::<Vec<_>>()})),
                Err(e) => Json(json!({"ok": false, "error": format!("{e:#}")})),
            }
        }
        "quality" => {
            let input = body.get("input").and_then(|v| v.as_str()).unwrap_or("").to_string();
            let scale = body.get("scale").and_then(|v| v.as_u64()).unwrap_or(2) as u32;
            let info = match sj_media::probe(&tools.ffprobe, Path::new(&input)) {
                Ok(i) => i,
                Err(e) => return Json(json!({"ok": false, "error": format!("{e:#}")})),
            };
            let stem = Path::new(&input).file_stem().map(|x| x.to_string_lossy().to_string()).unwrap_or_else(|| "增强".into());
            let out = out_dir.join(format!("{}_画质增强_{}x.mp4", sj_core::safe_name(&stem), scale));
            match sj_media::enhance_quality(&tools.ffmpeg, Path::new(&input), &out, scale, info.duration, tools.encoder).await {
                Ok(()) => Json(json!({"ok": true, "file": out.to_string_lossy(),
                    "url": format!("/api/file?path={}", urlenc(&out.to_string_lossy()))})),
                Err(e) => Json(json!({"ok": false, "error": format!("{e:#}")})),
            }
        }
        "reverse_prompt" => {
            let input = body.get("input").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
            if input.is_empty() || !Path::new(&input).is_file() {
                return Json(json!({"ok": false, "error": "请先导入视频文件。"}));
            }
            let key = s.api_key.trim().to_string();
            if key.is_empty() {
                return Json(json!({"ok": false, "error": "请先配置 AI Key。"}));
            }
            // 原版：先压到短边 480（-vsync cfr 在 ffmpeg8 用 -fps_mode cfr），再上传反推
            let stem = Path::new(&input)
                .file_stem()
                .map(|x| x.to_string_lossy().to_string())
                .unwrap_or_else(|| "video".into());
            let compressed = work.join(format!("{}_480p.mp4", sj_core::safe_name(&stem)));
            let vf = "scale='if(gt(iw,ih),-2,480)':'if(gt(iw,ih),480,-2)'";
            let a: Vec<String> = vec![
                "-hide_banner".into(),
                "-loglevel".into(),
                "error".into(),
                "-y".into(),
                "-i".into(),
                input.clone(),
                "-c:v".into(),
                "libx264".into(),
                "-preset".into(),
                "veryfast".into(),
                "-crf".into(),
                "30".into(),
                "-fps_mode".into(),
                "cfr".into(),
                "-vf".into(),
                vf.into(),
                "-c:a".into(),
                "aac".into(),
                "-b:a".into(),
                "96k".into(),
                "-af".into(),
                "aresample=async=1".into(),
                "-movflags".into(),
                "+faststart".into(),
                compressed.to_string_lossy().to_string(),
            ];
            if let Err(e) = sj_media::run_ffmpeg(&tools.ffmpeg, &a, 0.0, |_| {}).await {
                return Json(json!({"ok": false, "error": format!("压缩视频失败：{e:#}")}));
            }
            match sj_ai::reverse_video_prompt(&key, &compressed).await {
                Ok(txt) => {
                    let t = if txt.trim().is_empty() { "（未反推出提示词）".to_string() } else { txt };
                    Json(json!({"ok": true, "text": t}))
                }
                Err(e) => Json(json!({"ok": false, "error": format!("反推失败：{e:#}")})),
            }
        }
        "imggen" => {
            // 工具页「AI 生成图片」（原版 ToolsAiImage）：走 OpenAI 兼容 /images/generations，
            // 模型取「起名/封面生图」槽位（cover_image_model），未配置时用默认 seedream。
            let prompt = body.get("prompt").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
            if prompt.is_empty() {
                return Json(json!({"ok": false, "error": "请输入画面描述（提示词）。"}));
            }
            let cfg = app.cfg();
            if cfg.llm_key.trim().is_empty() {
                return Json(json!({"ok": false, "error": "请先在「AI模型配置」填 API Key 与接口地址。"}));
            }
            let model = body
                .get("model")
                .and_then(|v| v.as_str())
                .map(|x| x.trim().to_string())
                .filter(|x| !x.is_empty())
                .unwrap_or_else(|| {
                    if cfg.cover_image_model.trim().is_empty() {
                        "doubao-seedream-5-5-261028".to_string()
                    } else {
                        cfg.cover_image_model.trim().to_string()
                    }
                });
            let size = body
                .get("size")
                .and_then(|v| v.as_str())
                .map(|x| x.trim().to_string())
                .filter(|x| !x.is_empty())
                .unwrap_or_else(|| "1024x1024".to_string());
            let io = sj_ai::ImageOpts {
                base: cfg.llm_base.clone(),
                key: cfg.llm_key.clone(),
                model: model.clone(),
                prompt: prompt.clone(),
                size: size.clone(),
                ref_data_url: None,
            };
            match sj_ai::gen_image(&io).await {
                Ok(out) => {
                    let name = format!("AI图片_{}_{}.jpg", sj_core::timestamp(), sj_core::safe_name(&prompt.chars().take(10).collect::<String>()));
                    let p = out_dir.join(name);
                    if let Err(e) = tokio::fs::write(&p, &out.bytes).await {
                        return Json(json!({"ok": false, "error": format!("写盘失败：{e}")}));
                    }
                    Json(json!({"ok": true, "file": p.to_string_lossy(),
                        "url": format!("/api/file?path={}", urlenc(&p.to_string_lossy())),
                        "bytes": out.bytes.len(), "ms": out.ms, "model": model, "size": size}))
                }
                Err(e) => Json(json!({"ok": false, "error": format!("生图失败：{e:#}")})),
            }
        }
        "frame_recog" => {
            // 帧识别（原版 ToolsFrameRecognition）：分段 → 镜头 → 抽帧 → 多模态识别 → _hua.json
            let mut files: Vec<PathBuf> = str_list(&body, "files")
                .into_iter()
                .map(PathBuf::from)
                .filter(|p| p.is_file())
                .collect();
            if files.is_empty() {
                if let Some(i) = body.get("input").and_then(|v| v.as_str()) {
                    if Path::new(i).is_file() {
                        files.push(PathBuf::from(i));
                    }
                }
            }
            if files.is_empty() {
                return Json(json!({"ok": false, "error": "请先导入视频文件。"}));
            }
            let split_exe = tools
                .ffmpeg
                .parent()
                .map(|d| d.join("video_split.exe"))
                .unwrap_or_else(|| PathBuf::from("video_split.exe"));
            if !tools.ffmpeg.is_file() || !split_exe.is_file() {
                return Json(json!({"ok": false, "error": "缺少 ffmpeg.exe 或 video_split.exe，请放置在程序根目录。"}));
            }
            if s.api_key.trim().is_empty() {
                return Json(json!({"ok": false, "error": "请先配置 AI Key。"}));
            }
            let opt = sj_pipeline::frame_recog::FrameRecogOpts {
                auto_story: body.get("auto_story").and_then(|v| v.as_bool()).unwrap_or(false),
                api_key: s.api_key.clone(),
                frame_prompt: sj_pipeline::prompts::FRAME_FENXI_VIDEO.to_string(),
                bg_prompt: sj_pipeline::prompts::SEARCH_BACKGROUND.to_string(),
                juqing1_prompt: sj_pipeline::prompts::FENXI_JUQING1.to_string(),
                juqing2_prompt: sj_pipeline::prompts::FENXI_JUQING2.to_string(),
            };
            let cfg = app.cfg();
            // 原版 `Config.GetAiModelSelect().FenxiJuqing` → 本版剧情槽位
            let model = s.models.plot.model.clone();
            let total = files.len();
            let mut ok_n = 0usize;
            let mut fail_n = 0usize;
            let mut items: Vec<Value> = Vec::new();
            for (i, p) in files.iter().enumerate() {
                let w = work.join(format!("f{}", i));
                let name = file_name_of(&p.to_string_lossy());
                match sj_pipeline::frame_recog::run_file(
                    &cfg,
                    &model,
                    &tools.ffmpeg,
                    &tools.ffprobe,
                    &split_exe,
                    p,
                    &opt,
                    &w,
                    None,
                )
                .await
                {
                    Ok(o) => {
                        ok_n += 1;
                        let count = serde_json::from_str::<Vec<sj_pipeline::frame_recog::HuaRow>>(&o.hua_json)
                            .map(|v| v.len())
                            .unwrap_or(0);
                        items.push(json!({
                            "file": o.file,
                            "name": name,
                            "ok": true,
                            "hua": o.hua,
                            "count": count,
                            "background": o.background_json,
                            "juqing": o.juqing_json,
                            "note": o.note,
                            "url": format!("/api/file?path={}", urlenc(&o.hua)),
                        }));
                    }
                    Err(e) => {
                        fail_n += 1;
                        items.push(json!({"file": p.to_string_lossy(), "name": name, "ok": false, "error": format!("{e:#}")}));
                    }
                }
            }
            Json(json!({
                "ok": true,
                "total": total,
                "success": ok_n,
                "failed": fail_n,
                "items": items,
            }))
        }
        "text_extract" => {
            // 批量提取视频文案（原版 ToolsTextExtract）：提交→轮询→保存 文案_n.txt
            let links = sj_pipeline::text_tools::split_links(body.get("links").and_then(|v| v.as_str()).unwrap_or(""));
            if links.is_empty() {
                return Json(json!({"ok": false, "error": "请先输入视频链接。"}));
            }
            if s.api_key.trim().is_empty() {
                return Json(json!({"ok": false, "error": "请先配置 AI Key。"}));
            }
            let save_dir = body
                .get("save_dir")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim()
                .to_string();
            if save_dir.is_empty() {
                return Json(json!({"ok": false, "error": "请先选择保存目录。"}));
            }
            let dir = PathBuf::from(&save_dir);
            if !dir.exists() && std::fs::create_dir_all(&dir).is_err() {
                return Json(json!({"ok": false, "error": "保存目录不存在且无法创建，请重新选择。"}));
            }
            let mut items: Vec<Value> = Vec::new();
            let mut ok_n = 0usize;
            let mut fail_n = 0usize;
            for (i, link) in links.iter().enumerate() {
                match sj_pipeline::text_tools::run_link(i + 1, link, &s.api_key, &dir).await {
                    Ok((item, content)) => {
                        ok_n += 1;
                        let text = sj_pipeline::text_tools::display_content(&content);
                        items.push(json!({
                            "index": item.index, "link": item.link, "ok": true,
                            "status": item.status, "saved": item.saved, "content": text,
                        }));
                    }
                    Err(e) => {
                        fail_n += 1;
                        items.push(json!({"index": i + 1, "link": link, "ok": false, "status": format!("失败：{e:#}")}));
                    }
                }
            }
            Json(json!({"ok": true, "total": links.len(), "success": ok_n, "failed": fail_n, "items": items}))
        }
        "audio_to_txt" => {
            // 批量提取音频文案（原版 ToolsAudioToTxt）：本机 Whisper / 火山 ASR → 源文件旁 txt/srt
            let files: Vec<PathBuf> = str_list(&body, "files")
                .into_iter()
                .map(PathBuf::from)
                .filter(|p| p.is_file())
                .collect();
            if files.is_empty() {
                return Json(json!({"ok": false, "error": "请先导入音频文件。"}));
            }
            let opts = sj_pipeline::text_tools::AudioToTxtOpts {
                format: body.get("format").and_then(|v| v.as_str()).unwrap_or("txt").to_string(),
                punctuation: body.get("punctuation").and_then(|v| v.as_bool()).unwrap_or(false),
                line_break: body.get("line_break").and_then(|v| v.as_bool()).unwrap_or(true),
            };
            let tcfg = app.cfg();
            let zimu_key = s.zimu_api_key.clone();
            let use_v = sj_pipeline::asr_rec::use_volcano(&s.subtitle_source, &zimu_key);
            if !use_v {
                // 原版 `!useVolcano && !FasterWhisperHelper.IsAvailable` → 「未下载识别字幕模型」
                let h = sj_ai::check("字幕识别", tcfg.asr_url()).await;
                if !h.online {
                    return Json(json!({"ok": false, "error": "未下载识别字幕模型"}));
                }
            }
            let mut ok_n = 0usize;
            let mut fail_n = 0usize;
            let mut items: Vec<Value> = Vec::new();
            for (i, p) in files.iter().enumerate() {
                let acfg = sj_pipeline::asr_rec::AsrCfg {
                    subtitle_source: &s.subtitle_source,
                    zimu_api_key: &zimu_key,
                    zimu_resource_id: &s.zimu_resource_id,
                    upload_key: &s.api_key,
                    local_url: tcfg.asr_url(),
                    engine: &tcfg.asr_engine,
                };
                let w = work.join(format!("a{}", i));
                match sj_pipeline::text_tools::run_audio_file(&tools.ffmpeg, p, &opts, &acfg, &w).await {
                    Ok((out, n, engine)) => {
                        ok_n += 1;
                        items.push(json!({
                            "file": p.to_string_lossy(),
                            "name": file_name_of(&p.to_string_lossy()),
                            "ok": true,
                            "segments": n,
                            "engine": engine,
                            "saved": out.to_string_lossy(),
                            "status": format!("文案保存至：{}", out.display()),
                        }));
                    }
                    Err(e) => {
                        fail_n += 1;
                        items.push(json!({
                            "file": p.to_string_lossy(),
                            "name": file_name_of(&p.to_string_lossy()),
                            "ok": false,
                            "status": format!("失败：{e:#}"),
                        }));
                    }
                }
            }
            Json(json!({"ok": true, "total": files.len(), "success": ok_n, "failed": fail_n, "items": items}))
        }
        "lip_sync" => {
            // 图片/视频对口型（原版 ToolsImgDuiKouXing / ToolsVideoDuiKouXing）
            let kind = body.get("kind").and_then(|v| v.as_str()).unwrap_or("img").to_string();
            let person = body.get("person").and_then(|v| v.as_str()).unwrap_or("").to_string();
            if person.trim().is_empty() || !Path::new(&person).is_file() {
                return Json(json!({"ok": false, "error": if kind == "video" { "请先上传人物口播视频。" } else { "请先导入核心人物图片。" }}));
            }
            let audio = body.get("audio").and_then(|v| v.as_str()).unwrap_or("").to_string();
            let opts = sj_pipeline::lip_sync::LipSyncOpts {
                kind: kind.clone(),
                quality: body.get("quality").and_then(|v| v.as_str()).unwrap_or("standard").to_string(),
                mode: body.get("mode").and_then(|v| v.as_str()).unwrap_or("audio").to_string(),
                prompt: body.get("prompt").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                content: body.get("content").and_then(|v| v.as_str()).unwrap_or("").to_string(),
            };
            if s.api_key.trim().is_empty() {
                return Json(json!({"ok": false, "error": "请先配置 AI Key。"}));
            }
            let audio_pb = if audio.trim().is_empty() { None } else { Some(PathBuf::from(&audio)) };
            if opts.mode != "text" && audio_pb.is_none() {
                return Json(json!({"ok": false, "error": if kind == "video" { "请先上传音频文件。" } else { "请先上传驱动音频/参考音色。" }}));
            }
            let exe_dir = std::env::current_exe()
                .ok()
                .and_then(|p| p.parent().map(|d| d.to_path_buf()))
                .unwrap_or_else(|| PathBuf::from("."));
            let model_hint = body.get("model").and_then(|v| v.as_str()).unwrap_or("");
            let inp = sj_pipeline::lip_sync::LipSyncIn {
                key: &s.api_key,
                person: Path::new(&person),
                audio: audio_pb.as_deref(),
            };
            match sj_pipeline::lip_sync::run_lip_sync(&inp, &opts, &exe_dir, model_hint).await {
                Ok((local, url)) => {
                    let cover = sj_pipeline::lip_sync::extract_cover(&tools.ffmpeg, &local).await;
                    Json(json!({
                        "ok": true,
                        "file": local.to_string_lossy(),
                        "url": format!("/api/file?path={}", urlenc(&local.to_string_lossy())),
                        "remote": url,
                        "cover": cover.as_ref().map(|c| format!("/api/file?path={}", urlenc(&c.to_string_lossy()))),
                        "status": sj_pipeline::lip_sync::status_text(0.0, 0.0),
                    }))
                }
                Err(e) => Json(json!({"ok": false, "error": format!("生成失败：{e:#}")})),
            }
        }
        "lip_confirm" => {
            let opts = sj_pipeline::lip_sync::LipSyncOpts {
                kind: "img".into(),
                quality: body.get("quality").and_then(|v| v.as_str()).unwrap_or("standard").to_string(),
                mode: body.get("mode").and_then(|v| v.as_str()).unwrap_or("audio").to_string(),
                prompt: String::new(),
                content: String::new(),
            };
            Json(json!({"ok": true, "text": sj_pipeline::lip_sync::confirm_text(&opts)}))
        }
        "duanju_parse" => {
            // 短剧批量解析（原版 ToolsDuanjuParseBatch）：>100MB 先压 480p → 识别 → 场景组落盘
            let skip_done = body.get("only_pending").and_then(|v| v.as_bool()).unwrap_or(false);
            let files: Vec<PathBuf> = str_list(&body, "files")
                .into_iter()
                .map(PathBuf::from)
                .filter(|p| p.is_file())
                .collect();
            if files.is_empty() {
                return Json(json!({"ok": false, "error": "请先导入短剧视频。"}));
            }
            if s.api_key.trim().is_empty() {
                return Json(json!({"ok": false, "error": "请先配置 AI Key。"}));
            }
            let model = if s.models.video_analysis.model.trim().is_empty() {
                "qwen3.8-max-econ".to_string()
            } else {
                s.models.video_analysis.model.clone()
            };
            let mut ok_n = 0usize;
            let mut fail_n = 0usize;
            let mut items: Vec<Value> = Vec::new();
            for (i, p) in files.iter().enumerate() {
                let name = file_name_of(&p.to_string_lossy());
                if skip_done && sj_pipeline::duanju_parse::is_parsed(p) {
                    items.push(json!({"file": p.to_string_lossy(), "name": name, "ok": true, "skipped": true, "status": "已解析"}));
                    continue;
                }
                let w = work.join(format!("d{}", i));
                match sj_pipeline::duanju_parse::run_file(&tools.ffmpeg, p, &s.api_key, &model, &w).await {
                    Ok((_json, cache, sibling)) => {
                        ok_n += 1;
                        let groups = std::fs::read_to_string(&sibling)
                            .ok()
                            .and_then(|t| serde_json::from_str::<Vec<sj_pipeline::duanju::SceneGroup>>(&t).ok())
                            .map(|v| v.len())
                            .unwrap_or(0);
                        items.push(json!({
                            "file": p.to_string_lossy(),
                            "name": name,
                            "ok": true,
                            "status": "已解析",
                            "groups": groups,
                            "cache": cache.to_string_lossy(),
                            "sibling": sibling.to_string_lossy(),
                        }));
                    }
                    Err(e) => {
                        fail_n += 1;
                        items.push(json!({"file": p.to_string_lossy(), "name": name, "ok": false, "status": format!("失败：{e:#}")}));
                    }
                }
            }
            Json(json!({
                "ok": true,
                "total": files.len(),
                "success": ok_n,
                "failed": fail_n,
                "items": items,
            }))
        }
        "duanju_parse_status" => {
            let files: Vec<PathBuf> = str_list(&body, "files").into_iter().map(PathBuf::from).collect();
            let items: Vec<Value> = files
                .iter()
                .map(|p| {
                    json!({
                        "file": p.to_string_lossy(),
                        "name": file_name_of(&p.to_string_lossy()),
                        "parsed": sj_pipeline::duanju_parse::is_parsed(p),
                    })
                })
                .collect();
            let done = items.iter().filter(|v| v.get("parsed").and_then(|x| x.as_bool()) == Some(true)).count();
            Json(json!({"ok": true, "total": items.len(), "done": done, "items": items}))
        }
        "watermark" => {
            let input = body.get("input").and_then(|v| v.as_str()).unwrap_or("").to_string();
            let regions: Vec<(u32, u32, u32, u32)> = body
                .get("regions")
                .and_then(|v| v.as_array())
                .map(|arr| {
                    arr.iter()
                        .filter_map(|r| {
                            Some((
                                r.get("x")?.as_u64()? as u32,
                                r.get("y")?.as_u64()? as u32,
                                r.get("w")?.as_u64()? as u32,
                                r.get("h")?.as_u64()? as u32,
                            ))
                        })
                        .collect()
                })
                .unwrap_or_default();
            let info = match sj_media::probe(&tools.ffprobe, Path::new(&input)) {
                Ok(i) => i,
                Err(e) => return Json(json!({"ok": false, "error": format!("{e:#}")})),
            };
            let stem = Path::new(&input).file_stem().map(|x| x.to_string_lossy().to_string()).unwrap_or_else(|| "去水印".into());
            let out = out_dir.join(format!("{}_去水印.mp4", sj_core::safe_name(&stem)));
            match sj_media::remove_watermark(&tools.ffmpeg, Path::new(&input), &out, &regions, info.duration, tools.encoder).await {
                Ok(()) => Json(json!({"ok": true, "file": out.to_string_lossy(),
                    "url": format!("/api/file?path={}", urlenc(&out.to_string_lossy()))})),
                Err(e) => Json(json!({"ok": false, "error": format!("{e:#}")})),
            }
        }
        "vinfo" => {
            // 视频信息：探明规格 + 检查三份识别缓存
            let input = body.get("input").and_then(|v| v.as_str()).unwrap_or("").to_string();
            if !Path::new(&input).is_file() {
                return Json(json!({"ok": false, "error": "请先选择一个有效的视频文件"}));
            }
            let info = match sj_media::probe(&tools.ffprobe, Path::new(&input)) {
                Ok(i) => i,
                Err(e) => return Json(json!({"ok": false, "error": format!("{e:#}")})),
            };
            let c = sj_pipeline::tools_extra::read_caches(Path::new(&input));
            let stem = Path::new(&input)
                .file_stem()
                .map(|x| x.to_string_lossy().to_string())
                .unwrap_or_default();
            Json(json!({
                "ok": true,
                "name": Path::new(&input).file_name().map(|x| x.to_string_lossy().to_string()).unwrap_or_default(),
                "duration": info.duration,
                "width": info.width,
                "height": info.height,
                "size": std::fs::metadata(&input).map(|m| m.len()).unwrap_or(0),
                "default_name": sj_pipeline::tools_extra::sanitize_file_name(&stem),
                "has_subtitle": c.has_subtitle(),
                "has_hua": c.has_hua(),
                "has_juqing": c.has_juqing(),
            }))
        }
        "vinfo_extract" => {
            let input = body.get("input").and_then(|v| v.as_str()).unwrap_or("").to_string();
            let dir = body.get("dir").and_then(|v| v.as_str()).unwrap_or("").to_string();
            let name = body.get("name").and_then(|v| v.as_str()).unwrap_or("").to_string();
            let dir = if dir.trim().is_empty() { out_dir.clone() } else { PathBuf::from(dir) };
            let name = if name.trim().is_empty() {
                Path::new(&input)
                    .file_stem()
                    .map(|x| x.to_string_lossy().to_string())
                    .unwrap_or_else(|| "视频".into())
            } else {
                name
            };
            match sj_pipeline::tools_extra::extract_bundle(Path::new(&input), &dir, &name) {
                Ok((sub, n, skipped)) => Json(json!({
                    "ok": true,
                    "dir": sub.to_string_lossy(),
                    "count": n,
                    "skipped": skipped,
                })),
                Err(e) => Json(json!({"ok": false, "error": format!("{e:#}")})),
            }
        }
        "dedup" => {
            // 视频去重：逐文件随机 eq/锐化/缩放/旋转/镜像/帧率 + 固定或倍率码率，音频直接 copy
            let files: Vec<PathBuf> = str_list(&body, "files")
                .into_iter()
                .map(PathBuf::from)
                .filter(|p| p.is_file())
                .collect();
            if files.is_empty() {
                return Json(json!({"ok": false, "error": "请先导入要处理的视频"}));
            }
            let cfg: sj_pipeline::tools_extra::DedupCfg = body
                .get("cfg")
                .and_then(|v| serde_json::from_value(v.clone()).ok())
                .unwrap_or_default();
            let dir = pick_dir(&body, &out_dir);
            std::fs::create_dir_all(&dir).ok();
            let mut occupied: std::collections::HashSet<String> = std::collections::HashSet::new();
            let mut ok_n = 0usize;
            let mut fail_n = 0usize;
            let mut items: Vec<Value> = Vec::new();
            let mut seed = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos() as u64)
                .unwrap_or(7777);
            for p in &files {
                let old = file_name_of(&p.to_string_lossy());
                let stem = p
                    .file_stem()
                    .map(|x| x.to_string_lossy().to_string())
                    .unwrap_or_else(|| "video".into());
                let name = format!("{}_去重.mp4", sj_core::safe_name(&stem));
                let target = sj_pipeline::tools_extra::unique_target(&dir, &name, &occupied);
                occupied.insert(target.to_string_lossy().to_lowercase());
                seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
                match sj_pipeline::tools_extra::dedup_video(
                    &tools.ffmpeg,
                    &tools.ffprobe,
                    p,
                    &target,
                    tools.encoder,
                    &cfg,
                    seed,
                )
                .await
                {
                    Ok(prm) => {
                        ok_n += 1;
                        items.push(json!({
                            "old": old,
                            "new": target.file_name().map(|x| x.to_string_lossy().to_string()).unwrap_or_default(),
                            "status": "已处理",
                            "params": prm,
                            "file": target.to_string_lossy(),
                            "url": format!("/api/file?path={}", urlenc(&target.to_string_lossy())),
                        }));
                    }
                    Err(e) => {
                        fail_n += 1;
                        items.push(json!({"old": old, "status": "失败", "error": format!("{e:#}")}));
                    }
                }
            }
            Json(json!({"ok": true, "done": ok_n, "failed": fail_n, "items": items}))
        }
        "dedup_expert" => {
            // 消重专家：逐文件随机缩放/变速/色相/帧率 + 同码率量级重编码
            let files: Vec<PathBuf> = str_list(&body, "files")
                .into_iter()
                .map(PathBuf::from)
                .filter(|p| p.is_file())
                .collect();
            if files.is_empty() {
                return Json(json!({"ok": false, "error": "请先导入要处理的视频"}));
            }
            let auto_title = body.get("auto_title").and_then(|v| v.as_bool()).unwrap_or(false);
            let dir = pick_dir(&body, &out_dir);
            std::fs::create_dir_all(&dir).ok();
            let cfg = app.cfg();
            let model = if s.models.script.model.trim().is_empty() {
                cfg.llm_model.clone()
            } else {
                s.models.script.model.clone()
            };
            if auto_title && (cfg.llm_key.trim().is_empty() || model.trim().is_empty()) {
                return Json(json!({"ok": false, "error": "自动改标题需要先在设置里配置文案模型与 API Key"}));
            }
            let mut occupied: std::collections::HashSet<String> = std::collections::HashSet::new();
            let mut ok_n = 0usize;
            let mut fail_n = 0usize;
            let mut items: Vec<Value> = Vec::new();
            let mut seed = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos() as u64)
                .unwrap_or(12345);
            for p in &files {
                let old = file_name_of(&p.to_string_lossy());
                let stem = p
                    .file_stem()
                    .map(|x| x.to_string_lossy().to_string())
                    .unwrap_or_default();
                let title = if auto_title {
                    match sj_pipeline::tools_extra::ai_title(&cfg, &model, &stem, 30).await {
                        Ok(t) => t,
                        Err(_) => sj_pipeline::tools_extra::compute_new_name(&old)
                            .trim_end_matches(".mp4")
                            .to_string(),
                    }
                } else {
                    let c = sj_pipeline::tools_extra::compute_new_name(&format!("{stem}.mp4"));
                    c.trim_end_matches(".mp4").to_string()
                };
                let title = if title.trim().is_empty() { "video".to_string() } else { title };
                let target = sj_pipeline::tools_extra::unique_target(&dir, &format!("{title}.mp4"), &occupied);
                occupied.insert(target.to_string_lossy().to_lowercase());
                seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                match sj_pipeline::tools_extra::dedup_expert(
                    &tools.ffmpeg,
                    &tools.ffprobe,
                    p,
                    &target,
                    tools.encoder,
                    seed,
                )
                .await
                {
                    Ok(prm) => {
                        ok_n += 1;
                        items.push(json!({
                            "old": old,
                            "new": target.file_name().map(|x| x.to_string_lossy().to_string()).unwrap_or_default(),
                            "status": "已处理",
                            "params": prm,
                            "file": target.to_string_lossy(),
                            "url": format!("/api/file?path={}", urlenc(&target.to_string_lossy())),
                        }));
                    }
                    Err(e) => {
                        fail_n += 1;
                        items.push(json!({"old": old, "status": "失败", "error": format!("{e:#}")}));
                    }
                }
            }
            Json(json!({"ok": true, "done": ok_n, "failed": fail_n, "items": items}))
        }
        "list_files" => {
            // 批量重命名用：列文件夹里的文件（原版 Directory.GetFiles，不递归）
            let dir = body.get("dir").and_then(|v| v.as_str()).unwrap_or("").to_string();
            let mut files: Vec<String> = Vec::new();
            if let Ok(rd) = std::fs::read_dir(&dir) {
                for e in rd.flatten() {
                    let p = e.path();
                    if p.is_file() {
                        files.push(p.to_string_lossy().to_string());
                    }
                }
            }
            files.sort();
            Json(json!({"ok": true, "files": files, "count": files.len()}))
        }
        "rename_preview" => {
            let files = str_list(&body, "files");
            let items: Vec<Value> = files
                .iter()
                .filter(|p| Path::new(p).is_file())
                .map(|p| {
                    let old = file_name_of(p);
                    json!({
                        "path": p,
                        "old": old,
                        "new": sj_pipeline::tools_extra::compute_new_name(&old),
                    })
                })
                .collect();
            Json(json!({"ok": true, "items": items, "count": items.len()}))
        }
        "rename_run" => {
            let files = str_list(&body, "files");
            let rename_title = body.get("rename_title").and_then(|v| v.as_bool()).unwrap_or(false);
            let mut max_len = body.get("max_len").and_then(|v| v.as_u64()).unwrap_or(30) as usize;
            if max_len < 5 {
                max_len = 5;
            }
            let cfg = app.cfg();
            let model = if s.models.script.model.trim().is_empty() {
                cfg.llm_model.clone()
            } else {
                s.models.script.model.clone()
            };
            if rename_title && (cfg.llm_key.trim().is_empty() || model.trim().is_empty()) {
                return Json(json!({"ok": false, "error": "自动修改标题需要先在设置里配置文案模型与 API Key"}));
            }
            let mut occupied: std::collections::HashSet<String> = std::collections::HashSet::new();
            let mut done = 0usize;
            let mut skipped = 0usize;
            let mut failed = 0usize;
            let mut detail: Vec<Value> = Vec::new();
            for p in &files {
                let src = PathBuf::from(p);
                if !src.is_file() {
                    failed += 1;
                    detail.push(json!({"old": file_name_of(p), "status": "不存在"}));
                    continue;
                }
                let dir = src.parent().map(|d| d.to_path_buf()).unwrap_or_default();
                let ext = src
                    .extension()
                    .map(|e| format!(".{}", e.to_string_lossy()))
                    .unwrap_or_default();
                let old_name = file_name_of(p);
                let new_name = if rename_title {
                    let cur = Path::new(&old_name)
                        .file_stem()
                        .map(|x| x.to_string_lossy().to_string())
                        .unwrap_or_default();
                    match sj_pipeline::tools_extra::ai_title(&cfg, &model, &cur, max_len).await {
                        Ok(t) => format!("{t}{ext}"),
                        Err(_) => {
                            failed += 1;
                            detail.push(json!({"old": old_name, "status": "生成标题失败"}));
                            continue;
                        }
                    }
                } else {
                    sj_pipeline::tools_extra::compute_new_name(&old_name)
                };
                if new_name.to_lowercase() == old_name.to_lowercase() {
                    skipped += 1;
                    detail.push(json!({"old": old_name, "new": old_name, "status": "无需处理"}));
                    continue;
                }
                let target = sj_pipeline::tools_extra::unique_target(&dir, &new_name, &occupied);
                occupied.insert(target.to_string_lossy().to_lowercase());
                match std::fs::rename(&src, &target) {
                    Ok(()) => {
                        done += 1;
                        detail.push(json!({
                            "old": old_name,
                            "new": target.file_name().map(|x| x.to_string_lossy().to_string()).unwrap_or_default(),
                            "status": "已处理"
                        }));
                    }
                    Err(_) => {
                        failed += 1;
                        detail.push(json!({"old": old_name, "status": "失败"}));
                    }
                }
            }
            Json(json!({"ok": true, "done": done, "skipped": skipped, "failed": failed, "items": detail}))
        }
        "compress" => {
            let input = body.get("input").and_then(|v| v.as_str()).unwrap_or("").to_string();
            if !Path::new(&input).is_file() {
                return Json(json!({"ok": false, "error": "请先选择一个有效的视频文件"}));
            }
            let info = match sj_media::probe(&tools.ffprobe, Path::new(&input)) {
                Ok(i) => i,
                Err(e) => return Json(json!({"ok": false, "error": format!("{e:#}")})),
            };
            let dir = pick_dir(&body, &out_dir);
            let out = out_for(&dir, &body, &input, "压缩");
            match sj_pipeline::tools_extra::compress(&tools.ffmpeg, Path::new(&input), &out, info.duration, tools.encoder).await {
                Ok(mode) => Json(json!({"ok": true, "file": out.to_string_lossy(), "mode": mode,
                    "url": format!("/api/file?path={}", urlenc(&out.to_string_lossy()))})),
                Err(e) => Json(json!({"ok": false, "error": format!("{e:#}")})),
            }
        }
        "transcode" => {
            let input = body.get("input").and_then(|v| v.as_str()).unwrap_or("").to_string();
            if !Path::new(&input).is_file() {
                return Json(json!({"ok": false, "error": "请先选择一个有效的视频文件"}));
            }
            let info = match sj_media::probe(&tools.ffprobe, Path::new(&input)) {
                Ok(i) => i,
                Err(e) => return Json(json!({"ok": false, "error": format!("{e:#}")})),
            };
            let dir = pick_dir(&body, &out_dir);
            let out = out_for(&dir, &body, &input, "h264");
            match sj_pipeline::tools_extra::transcode(&tools.ffmpeg, Path::new(&input), &out, info.duration, tools.encoder).await {
                Ok(mode) => Json(json!({"ok": true, "file": out.to_string_lossy(), "mode": mode,
                    "url": format!("/api/file?path={}", urlenc(&out.to_string_lossy()))})),
                Err(e) => Json(json!({"ok": false, "error": format!("{e:#}")})),
            }
        }
        "merge_batch" => {
            // 文件夹模式：每个文件夹一部剧，按「第N集」排序后无损拼接
            let dirs: Vec<PathBuf> = str_list(&body, "dirs").into_iter().map(PathBuf::from).filter(|p| p.is_dir()).collect();
            if dirs.is_empty() {
                return Json(json!({"ok": false, "error": "请先选择至少一个包含视频的文件夹"}));
            }
            let out_to = pick_dir(&body, &out_dir);
            match sj_pipeline::tools_extra::merge_batch(&tools.ffmpeg, &dirs, &out_to, &work).await {
                Ok((done, failed)) => {
                    let mut urls: Vec<String> = Vec::new();
                    for p in done.iter() {
                        urls.push(format!("/api/file?path={}", urlenc(&p.to_string_lossy())));
                    }
                    let files: Vec<String> = done.iter().map(|p| p.to_string_lossy().to_string()).collect();
                    Json(json!({"ok": true, "files": files, "urls": urls,
                        "failed": failed.iter().map(|(n, e)| json!({"name": n, "error": e})).collect::<Vec<_>>()}))
                }
                Err(e) => Json(json!({"ok": false, "error": format!("{e:#}")})),
            }
        }
        "merge" => {
            let inputs: Vec<PathBuf> = body
                .get("inputs")
                .and_then(|v| v.as_array())
                .map(|a| a.iter().filter_map(|x| x.as_str().map(PathBuf::from)).filter(|p| p.is_file()).collect())
                .unwrap_or_default();
            let out = out_dir.join(format!("合并_{}.mp4", sj_core::timestamp()));
            match sj_media::merge_videos(&tools.ffmpeg, &inputs, &out, &work).await {
                Ok(()) => Json(json!({"ok": true, "file": out.to_string_lossy(),
                    "url": format!("/api/file?path={}", urlenc(&out.to_string_lossy()))})),
                Err(e) => Json(json!({"ok": false, "error": format!("{e:#}")})),
            }
        }
        "cover" => {
            // 单图封面：抽帧 + 标题
            let input = body.get("input").and_then(|v| v.as_str()).unwrap_or("").to_string();
            let title = body.get("title").and_then(|v| v.as_str()).unwrap_or("").to_string();
            let ratio = body.get("ratio").and_then(|v| v.as_str()).unwrap_or("16:9").to_string();
            let frame = work.join("frame.jpg");
            if let Err(e) = sj_media::extract_frame(&tools.ffmpeg, Path::new(&input), 1.0, &frame).await {
                return Json(json!({"ok": false, "error": format!("{e:#}")}));
            }
            let lines = vec![sj_media::CoverText {
                text: title,
                font: s.task.sub_font_name.clone(),
                size: 0,
                color: "#FFFFFF".into(),
                border: "#000000".into(),
                bg: String::new(),
            }];
            let out = out_dir.join(format!("封面_{}.jpg", ratio.replace(':', "x")));
            match sj_media::make_cover(&tools.ffmpeg, &frame, &out, &ratio, &lines, &work).await {
                Ok(()) => Json(json!({"ok": true, "file": out.to_string_lossy(),
                    "url": format!("/api/file?path={}", urlenc(&out.to_string_lossy()))})),
                Err(e) => Json(json!({"ok": false, "error": format!("{e:#}")})),
            }
        }
        "title" => {
            let text = body.get("text").and_then(|v| v.as_str()).unwrap_or("").to_string();
            let cfg = app.cfg();
            let model = if s.models.script.model.trim().is_empty() { cfg.llm_model.clone() } else { s.models.script.model.clone() };
            match sj_pipeline::gen_title(&cfg, &model, &text, s.task.title_from_content).await {
                Ok(t) => Json(json!({"ok": true, "title": t})),
                Err(e) => Json(json!({"ok": false, "error": format!("{e:#}")})),
            }
        }
        "rewrite" => {
            let text = body.get("text").and_then(|v| v.as_str()).unwrap_or("").to_string();
            let mode = body.get("mode").and_then(|v| v.as_str()).unwrap_or("simple").to_string();
            let cfg = app.cfg();
            // 有单独的「一键改写分析」模型就用它，否则跟生成文案同一个模型
            let model = if s.models.rewrite_analysis.model.trim().is_empty() {
                cfg.llm_model.clone()
            } else {
                s.models.rewrite_analysis.model.clone()
            };
            match sj_pipeline::rewrite_script(
                &cfg,
                &model,
                &text,
                &mode,
                s.task.deep_think,
                &s.task.language_code,
                "口播解说",
            )
            .await
            {
                Ok(t) => Json(json!({"ok": true, "text": t})),
                Err(e) => Json(json!({"ok": false, "error": format!("{e:#}")})),
            }
        }
        "split_lines" => {
            let text = body.get("text").and_then(|v| v.as_str()).unwrap_or("").to_string();
            let n = body.get("max_chars").and_then(|v| v.as_u64()).unwrap_or(s.jianying.max_chars() as u64) as usize;
            let lines = sj_pipeline::split_lines(&text, n);
            Json(json!({"ok": true, "lines": lines, "count": lines.len()}))
        }
        other => Json(json!({"ok": false, "error": format!("未知工具 {other}")})),
    }
}

// ---------------------------------------------------------------- 文件下载/预览

#[derive(Deserialize)]
struct FileQ {
    path: String,
}

async fn api_file(Query(q): Query<FileQ>, headers: HeaderMap) -> Response {
    let p = PathBuf::from(&q.path);
    if !p.is_file() {
        return (StatusCode::NOT_FOUND, "文件不存在").into_response();
    }
    // 只允许预览媒体/字幕类文件：这个接口能被任意网页 <img>/<video> 请求到，
    // 不做白名单就等于把整台机器的文件读权限暴露给浏览器。
    let ext = p
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    let ct = match ext.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "wav" => "audio/wav",
        "mp3" => "audio/mpeg",
        "m4a" => "audio/mp4",
        "mp4" => "video/mp4",
        "mov" => "video/quicktime",
        "srt" | "txt" | "ass" => "text/plain; charset=utf-8",
        "json" => "application/json; charset=utf-8",
        _ => return (StatusCode::FORBIDDEN, "该类型不允许预览").into_response(),
    };
    // 视频要能拖动进度，必须支持 Range；只读请求的那一段，避免整片读进内存
    let total = std::fs::metadata(&p).map(|m| m.len()).unwrap_or(0);
    let range = headers
        .get(header::RANGE)
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.trim().strip_prefix("bytes=").map(|x| x.to_string()));
    if let Some(r) = range {
        let (a, b) = match r.split_once('-') {
            Some((x, y)) => (x.trim().parse::<u64>().unwrap_or(0), y.trim().parse::<u64>().unwrap_or(0)),
            None => (0, 0),
        };
        let start = a.min(total.saturating_sub(1));
        let end = if b == 0 || b >= total { total.saturating_sub(1) } else { b };
        if start <= end {
            let len = end - start + 1;
            let mut buf = vec![0u8; len.min(8 * 1024 * 1024) as usize];
            use std::io::{Read, Seek, SeekFrom};
            if let Ok(mut f) = std::fs::File::open(&p) {
                if f.seek(SeekFrom::Start(start)).is_ok() {
                    if let Ok(n) = f.read(&mut buf) {
                        buf.truncate(n);
                        return (
                            StatusCode::PARTIAL_CONTENT,
                            [
                                (header::CONTENT_TYPE, ct.to_string()),
                                (header::ACCEPT_RANGES, "bytes".to_string()),
                                (header::CONTENT_RANGE, format!("bytes {}-{}/{}", start, start + n as u64 - 1, total)),
                                (header::X_CONTENT_TYPE_OPTIONS, "nosniff".to_string()),
                            ],
                            Body::from(buf),
                        )
                            .into_response();
                    }
                }
            }
        }
    }
    let bytes = match std::fs::read(&p) {
        Ok(b) => b,
        Err(e) => return (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()).into_response(),
    };
    (
        [
            (header::CONTENT_TYPE, ct),
            (header::ACCEPT_RANGES, "bytes"),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        ],
        Body::from(bytes),
    )
        .into_response()
}

// ---------------------------------------------------------------- 作品列表（原版 ProductListPage / CreateProductPage）

async fn api_products() -> impl IntoResponse {
    let items = sj_pipeline::products::list();
    Json(json!({
        "ok": true,
        "dir": sj_pipeline::products::products_dir().to_string_lossy(),
        "types": sj_pipeline::products::VIDEO_TYPES.iter().map(|(c, n)| json!({"code": c, "name": n})).collect::<Vec<_>>(),
        "items": items,
    }))
}

async fn api_product_create(Json(body): Json<Value>) -> impl IntoResponse {
    let name = body.get("name").and_then(|v| v.as_str()).unwrap_or("");
    let video = body.get("video_path").and_then(|v| v.as_str()).unwrap_or("");
    let code = body.get("type_code").and_then(|v| v.as_str()).unwrap_or("qita");
    match sj_pipeline::products::create(name, video, code) {
        Ok((item, notes)) => Json(json!({"ok": true, "item": item, "notes": notes})),
        Err(e) => Json(json!({"ok": false, "error": format!("{e}")})),
    }
}

async fn api_product_delete(Json(body): Json<Value>) -> impl IntoResponse {
    let names: Vec<String> = body
        .get("names")
        .and_then(|v| v.as_array())
        .map(|a| {
            a.iter()
                .filter_map(|x| x.as_str())
                .map(|s| s.to_string())
                .collect()
        })
        .unwrap_or_default();
    if names.is_empty() {
        return Json(json!({"ok": false, "error": "没有选中项目"}));
    }
    let (ok, errs) = sj_pipeline::products::delete(&names);
    Json(json!({"ok": ok > 0 || errs.is_empty(), "deleted": ok, "errors": errs}))
}

// ---------------------------------------------------------------- 物理去重 / 黑科技去重（原版 Piliang 两页）

async fn api_quchong_wuli_config() -> impl IntoResponse {
    let cfg = sj_pipeline::quchong_pages::WuliCfg::load();
    Json(json!({"ok": true, "cfg": cfg}))
}

async fn api_quchong_wuli_save(Json(body): Json<Value>) -> impl IntoResponse {
    let cfg: sj_pipeline::quchong_pages::WuliCfg = match body.get("cfg") {
        Some(v) => match serde_json::from_value(v.clone()) {
            Ok(c) => c,
            Err(e) => return Json(json!({"ok": false, "error": format!("参数格式错误: {e}")})),
        },
        None => return Json(json!({"ok": false, "error": "缺少 cfg"})),
    };
    match cfg.save() {
        Ok(()) => Json(json!({"ok": true})),
        Err(e) => Json(json!({"ok": false, "error": format!("{e:#}")})),
    }
}

async fn api_quchong_wuli(State(app): State<Arc<App>>, Json(body): Json<Value>) -> impl IntoResponse {
    let tools = match ensure_tools(&app).await {
        Ok(t) => t,
        Err(e) => return Json(json!({"ok": false, "error": format!("{e:#}")})),
    };
    let inputs = str_list(&body, "inputs");
    if inputs.is_empty() {
        return Json(json!({"ok": false, "error": "请先导入待处理的视频"}));
    }
    let mut cfg = match body.get("cfg") {
        Some(v) => match serde_json::from_value::<sj_pipeline::quchong_pages::WuliCfg>(v.clone()) {
            Ok(c) => c,
            Err(e) => return Json(json!({"ok": false, "error": format!("参数格式错误: {e}")})),
        },
        None => sj_pipeline::quchong_pages::WuliCfg::load(),
    };
    // 界面显式给的输出目录优先，否则用配置里的（原版 OutputDir）
    if let Some(d) = body.get("out_dir").and_then(|v| v.as_str()) {
        if !d.trim().is_empty() {
            cfg.output_dir = d.trim().to_string();
        }
    }
    let default_out = if app.cfg().out_dir.trim().is_empty() {
        sj_core::data_dir().join("output")
    } else {
        PathBuf::from(&app.cfg().out_dir)
    };
    let out_dir = if cfg.output_dir.trim().is_empty() {
        default_out
    } else {
        PathBuf::from(cfg.output_dir.trim())
    };
    let _ = cfg.save();
    let seed = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(1);
    let mut results = Vec::new();
    let mut ok_count = 0;
    let mut fail = 0;
    for (i, input) in inputs.iter().enumerate() {
        let p = Path::new(input);
        match sj_pipeline::quchong_pages::wuli_process(
            &tools.ffmpeg,
            &tools.ffprobe,
            p,
            &out_dir,
            &cfg,
            tools.encoder,
            seed + i as u64,
        )
        .await
        {
            Ok(r) => {
                ok_count += 1;
                results.push(json!({
                    "ok": true,
                    "input": input,
                    "name": file_name_of(input),
                    "output": r.output,
                    "url": format!("/api/file?path={}", urlenc(&r.output)),
                    "segments": r.segments,
                    "speed": r.speed,
                    "fps": r.fps,
                    "bitrate_kbps": r.bitrate_kbps,
                    "width": r.width,
                    "height": r.height,
                    "effects": r.effects,
                }));
            }
            Err(e) => {
                fail += 1;
                results.push(json!({"ok": false, "input": input, "name": file_name_of(input), "error": format!("{e:#}")}));
            }
        }
    }
    Json(json!({"ok": true, "dir": out_dir.to_string_lossy(), "success": ok_count, "failed": fail, "results": results}))
}

async fn api_quchong_heikeji(State(app): State<Arc<App>>, Json(body): Json<Value>) -> impl IntoResponse {
    let tools = match ensure_tools(&app).await {
        Ok(t) => t,
        Err(e) => return Json(json!({"ok": false, "error": format!("{e:#}")})),
    };
    let inputs = str_list(&body, "inputs");
    if inputs.is_empty() {
        return Json(json!({"ok": false, "error": "请先导入待处理的视频"}));
    }
    // 原版 SaveMode：0 = 与源文件同目录，1 = 自定义目录
    let same_dir = body.get("same_dir").and_then(|v| v.as_bool()).unwrap_or(true);
    let custom = body.get("out_dir").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
    if !same_dir && custom.is_empty() {
        return Json(json!({"ok": false, "error": "请先设置文件保存目录"}));
    }
    let default_out = if app.cfg().out_dir.trim().is_empty() {
        sj_core::data_dir().join("output")
    } else {
        PathBuf::from(&app.cfg().out_dir)
    };
    let mut results = Vec::new();
    let mut ok_count = 0;
    let mut fail = 0;
    for input in inputs.iter() {
        let p = Path::new(input);
        let out_dir = if same_dir {
            p.parent().map(|x| x.to_path_buf()).unwrap_or_else(|| default_out.clone())
        } else {
            PathBuf::from(&custom)
        };
        match sj_pipeline::quchong_pages::heikeji_process(&tools.ffmpeg, &tools.ffprobe, p, &out_dir).await {
            Ok(out) => {
                ok_count += 1;
                let o = out.to_string_lossy().to_string();
                results.push(json!({
                    "ok": true,
                    "input": input,
                    "name": file_name_of(input),
                    "output": o,
                    "url": format!("/api/file?path={}", urlenc(&o)),
                }));
            }
            Err(e) => {
                fail += 1;
                results.push(json!({"ok": false, "input": input, "name": file_name_of(input), "error": format!("{e:#}")}));
            }
        }
    }
    Json(json!({"ok": true, "success": ok_count, "failed": fail, "results": results}))
}

// ---------------------------------------------------------------- 导出剪映草稿（原版 ToolsJianyingExport）

async fn api_jianying_drafts(State(app): State<Arc<App>>, Json(body): Json<Value>) -> impl IntoResponse {
    let mut dir = body.get("dir").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
    if dir.is_empty() {
        dir = app.settings().jianying.jianying_dir.trim().to_string();
    }
    if dir.is_empty() {
        return Json(json!({"ok": false, "error": "请先输入剪映草稿目录路径。"}));
    }
    match sj_pipeline::draft_export::scan_drafts(Path::new(&dir)) {
        Ok(list) => {
            if list.is_empty() {
                return Json(json!({"ok": false, "error": "该目录下没有找到草稿文件夹。"}));
            }
            // 原版：扫描成功后把草稿目录写回配置（kamiConfig.jypath）
            let mut s = app.settings();
            if s.jianying.jianying_dir != dir {
                s.jianying.jianying_dir = dir.clone();
                let _ = s.save();
                *app.settings.write().unwrap() = s;
            }
            let count = list.len();
            Json(json!({"ok": true, "dir": dir, "count": count, "drafts": list}))
        }
        Err(e) => Json(json!({"ok": false, "error": format!("{e:#}")})),
    }
}

async fn api_jianying_export_draft(State(app): State<Arc<App>>, Json(body): Json<Value>) -> impl IntoResponse {
    let draft = body.get("draft").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
    if draft.is_empty() {
        return Json(json!({"ok": false, "error": "请先选择一个草稿。"}));
    }
    let export_dir = body
        .get("export_dir")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    if export_dir.is_empty() {
        return Json(json!({"ok": false, "error": "请先选择导出目录。"}));
    }
    let tools = match ensure_tools(&app).await {
        Ok(t) => t,
        Err(e) => return Json(json!({"ok": false, "error": format!("{e:#}")})),
    };
    match sj_pipeline::draft_export::export_draft(&tools.ffmpeg, Path::new(&draft), Path::new(&export_dir)).await {
        Ok(r) => {
            let outs: Vec<Value> = r
                .outputs
                .iter()
                .map(|p| json!({"path": p, "url": format!("/api/file?path={}", urlenc(p)), "name": file_name_of(p)}))
                .collect();
            Json(json!({
                "ok": true,
                "out_dir": r.out_dir,
                "total": r.total,
                "success": r.success,
                "failed": r.fail,
                "outputs": outs,
                "errors": r.errors,
            }))
        }
        Err(e) => Json(json!({"ok": false, "error": format!("{e:#}")})),
    }
}

async fn api_open(Json(body): Json<Value>) -> impl IntoResponse {
    let path = body.get("path").and_then(|v| v.as_str()).unwrap_or("");
    let p = Path::new(path);
    if !p.exists() {
        return Json(json!({"ok": false, "error": "路径不存在"}));
    }
    let target = if p.is_dir() { p.to_path_buf() } else { p.parent().unwrap_or(p).to_path_buf() };
    let _ = std::process::Command::new("explorer").arg(target).spawn();
    Json(json!({"ok": true}))
}

fn open_window(url: &str) {
    let candidates = [
        r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe",
        r"C:\Program Files\Microsoft\Edge\Application\msedge.exe",
    ];
    for c in candidates {
        if Path::new(c).is_file() {
            let _ = std::process::Command::new(c)
                .args([format!("--app={url}"), "--window-size=1600,900".into(), "--window-position=60,40".into()])
                .spawn();
            return;
        }
    }
    let _ = std::process::Command::new("cmd").args(["/c", "start", "", url]).spawn();
}

async fn serve(port: u16, no_open: bool) -> Result<()> {
    sj_core::ensure_dirs()?;
    let cfg = sj_core::load_config();
    let settings = SettingsFile::load();
    sj_core::info(&format!("{} v{} 启动", sj_core::APP_NAME, sj_core::VERSION));
    sj_core::info(&format!("设置: {}", sj_core::settings::settings_path().display()));
    let app = App::new(cfg, settings);

    // 原版行为：启动时自动把本机字幕/配音服务拉起来（找不到 BaseData 就跳过）
    if app.cfg().autostart_services {
        let a = app.clone();
        tokio::task::spawn_blocking(move || {
            // 只拉起当前选中的识别引擎：4 核机器同时跑 whisper + SenseVoice 会互相抢 CPU
            let engine = if a.cfg().asr_engine == "sensevoice" { "sensevoice" } else { "whisper" };
            for which in [engine, "cosyvoice"] {
                let (ok, msg) = ensure_service(&a, which);
                sj_core::info(&format!("自动启动 {which}: {ok} {msg}"));
            }
        });
    }

    let router = Router::new()
        .route("/", get(index))
        .route("/app.css", get(app_css))
        .route("/app.js", get(app_js))
        .route("/fonts/:name", get(ui_font))
        .route("/api/service", post(api_service))
        .route("/api/state", get(api_state))
        .route("/api/doctor", post(api_doctor))
        .route("/api/config", post(api_config))
        .route("/api/settings", post(api_settings))
        .route("/api/settings/import", post(api_import_task))
        .route("/api/probe", post(api_probe))
        .route("/api/browse", post(api_browse))
        .route("/api/scan", post(api_scan))
        .route("/api/task", post(api_task))
        .route("/api/job/cancel", post(api_cancel))
            .route("/api/review", post(api_review))
        .route("/api/jobs/clear", post(api_jobs_clear))
        .route("/api/tts", post(api_tts))
        .route("/api/asr", post(api_asr))
        .route("/api/duanju/analyze", post(api_duanju_analyze))
        .route("/api/duanju/generate", post(api_duanju_generate))
        .route("/api/duanju/export", post(api_duanju_export))
        .route("/api/yingshi/parse", post(api_yingshi_parse))
        .route("/api/yingshi/chat", post(api_yingshi_chat))
        .route("/api/yingshi/export", post(api_yingshi_export))
        .route("/api/recognize", post(api_recognize))
        .route("/api/recognize/import", post(api_recognize_import))
        .route("/api/test_fx", post(api_test_fx))
        .route("/api/ai/test", post(api_ai_test))
        .route("/api/ai/models", post(api_ai_models))
        .route("/api/tool", post(api_tool))
        .route("/api/products", get(api_products))
        .route("/api/product/create", post(api_product_create))
        .route("/api/product/delete", post(api_product_delete))
        .route("/api/quchong/wuli/config", get(api_quchong_wuli_config))
        .route("/api/quchong/wuli/save", post(api_quchong_wuli_save))
        .route("/api/quchong/wuli", post(api_quchong_wuli))
        .route("/api/quchong/heikeji", post(api_quchong_heikeji))
        .route("/api/jianying/drafts", post(api_jianying_drafts))
        .route("/api/jianying/export_draft", post(api_jianying_export_draft))
        .route("/api/file", get(api_file))
        .route("/api/open", post(api_open))
        .layer(middleware::from_fn(same_origin_guard))
        .with_state(app);

    let listener = tokio::net::TcpListener::bind(("127.0.0.1", port))
        .await
        .with_context(|| format!("端口 {port} 被占用，换一个：sujian serve --port 7789"))?;
    let url = format!("http://127.0.0.1:{port}/");
    sj_core::info(&format!("界面: {url}"));
    if !no_open {
        let u = url.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(600)).await;
            open_window(&u);
        });
    }
    axum::serve(listener, router).await?;
    Ok(())
}

fn usage() {
    println!(
        "速剪Rust v{}\n\n用法:\n  sujian                          启动界面（默认）\n  sujian serve [--port 7788] [--no-open]\n  sujian doctor                   环境自检\n  sujian probe <文件>             查看视频信息\n  sujian task --in <文件|目录> [--profile quchong_zhichu|quchong_jianying|duanju|yingshi] [--dedup-only] [--jianying]",
        sj_core::VERSION
    );
}

fn arg_val(args: &[String], key: &str) -> Option<String> {
    args.iter().position(|a| a == key).and_then(|i| args.get(i + 1)).cloned()
}

#[tokio::main]
async fn main() -> Result<()> {
    sj_core::ensure_dirs()?;
    let args: Vec<String> = std::env::args().skip(1).collect();
    let cmd = args.first().map(|s| s.as_str()).unwrap_or("serve");

    match cmd {
        "-h" | "--help" | "help" => {
            usage();
            Ok(())
        }
        "serve" => {
            let port = arg_val(&args, "--port").and_then(|p| p.parse().ok()).unwrap_or(7788);
            let no_open = args.iter().any(|a| a == "--no-open");
            serve(port, no_open).await
        }
        "doctor" => {
            let cfg = sj_core::load_config();
            let s = SettingsFile::load();
            println!("== 速剪Rust 环境自检 ==");
            match sj_core::find_tool("ffmpeg", &cfg.ffmpeg_dir) {
                Some(p) => {
                    println!("[OK] ffmpeg: {}", p.display());
                    let enc = sj_media::list_encoders(&p).unwrap_or_default();
                    let mut picked = sj_media::pick_encoder(&enc, &cfg.hwaccel);
                    if sj_media::test_encoder(&p, picked).await {
                        println!("[OK] 编码器: {} ({})", picked.label(), picked.name());
                    } else {
                        println!("[!!] 硬件编码 {} 实际开不起来，已改用 x264", picked.name());
                        picked = sj_media::Encoder::X264;
                        println!("[OK] 编码器: {}", picked.label());
                    }
                }
                None => println!("[!!] ffmpeg 未找到"),
            }
            for (n, u) in [("本机字幕识别", cfg.asr_url()), ("本机配音", cfg.cosyvoice_url.as_str())] {
                let h = sj_ai::check(n, u).await;
                println!("[{}] {} {} {}", if h.online { "OK" } else { "!!" }, n, h.url,
                    if h.online { "" } else { "（离线，相关步骤会跳过）" });
            }
            println!("[{}] 火山配音: {}",
                if s.volcano_tts_app_id.trim().is_empty() { "!!" } else { "OK" },
                if s.volcano_tts_app_id.trim().is_empty() { "未配置" } else { "已配置" });
            println!("[OK] 授权: 已移除");
            println!("[OK] 输出目录: {}", cfg.out_dir);
            Ok(())
        }
        "probe" => {
            let cfg = sj_core::load_config();
            let f = args.get(1).context("用法: sujian probe <文件>")?;
            let ffprobe = sj_core::find_tool("ffprobe", &cfg.ffmpeg_dir).context("找不到 ffprobe")?;
            let info = sj_media::probe(&ffprobe, Path::new(f))?;
            println!("{}", serde_json::to_string_pretty(&info)?);
            Ok(())
        }
        "task" | "run" => {
            let input = arg_val(&args, "--in").context("缺少 --in <文件|目录>")?;
            let cfg = sj_core::load_config();
            let s = SettingsFile::load();
            let ffmpeg = sj_core::find_tool("ffmpeg", &cfg.ffmpeg_dir).context("找不到 ffmpeg")?;
            let ffprobe = sj_core::find_tool("ffprobe", &cfg.ffmpeg_dir).context("找不到 ffprobe")?;
            let enc = sj_media::list_encoders(&ffmpeg).unwrap_or_default();
            let mut encoder = sj_media::pick_encoder(&enc, &cfg.hwaccel);
            if !sj_media::test_encoder(&ffmpeg, encoder).await {
                encoder = sj_media::Encoder::X264;
            }
            let tools = Tools { ffmpeg, ffprobe, encoder };

            let mut job = sj_pipeline::TaskJob::new(
                &arg_val(&args, "--profile").unwrap_or_else(|| "quchong_zhichu".into()),
                s.task.clone(),
                s.jianying.clone(),
            );
            job.volcano_tts_app_id = s.volcano_tts_app_id.clone();
            job.volcano_tts_token = s.volcano_tts_token.clone();
            job.volcano_cluster = s.volcano_cluster.clone();
            job.volcano_tts_api_key = s.volcano_tts_api_key.clone();
            job.volcano_tts_uid = s.volcano_tts_uid.clone();
            job.models = s.models.clone();
            job.export_jianying = args.iter().any(|a| a == "--jianying");
            if args.iter().any(|a| a == "--dedup-only") {
                job.dedup_only = true;
            }

            let p = PathBuf::from(&input);
            let mut files: Vec<PathBuf> = Vec::new();
            if p.is_dir() {
                for e in std::fs::read_dir(&p)?.flatten() {
                    let n = e.file_name().to_string_lossy().to_lowercase();
                    if [".mp4", ".mov", ".mkv", ".avi", ".flv", ".ts"].iter().any(|x| n.ends_with(x)) {
                        files.push(e.path());
                    }
                }
                files.sort();
            } else {
                files.push(p);
            }
            if files.is_empty() {
                bail!("没有找到视频文件");
            }
            println!("共 {} 个任务", files.len());
            let cancel = Arc::new(AtomicBool::new(false));
            let reporter = sj_pipeline::Silent;
            let mut fail = 0;
            for (i, f) in files.iter().enumerate() {
                println!("\n[{}/{}] {}", i + 1, files.len(), f.display());
                let ctx = sj_pipeline::Ctx2 {
                    cfg: &cfg,
                    tools: &tools,
                    cancel: cancel.clone(),
                    reporter: &reporter,
                    job_id: "cli",
                    review: None,
                };
                match sj_pipeline::run_task(&ctx, f, &job).await {
                    Ok(r) => {
                        println!("  完成: {} ({:.1}s)", r.output, r.total_ms as f64 / 1000.0);
                        if !r.title.is_empty() {
                            println!("  标题: {}", r.title);
                        }
                        for s in &r.stages {
                            println!("    {:<12} {:>7.1}s  {}", s.name, s.ms as f64 / 1000.0, s.note);
                        }
                    }
                    Err(e) => {
                        fail += 1;
                        println!("  失败: {e:#}");
                    }
                }
            }
            if fail > 0 {
                bail!("{fail} 个任务失败");
            }
            Ok(())
        }
        other => {
            eprintln!("未知命令: {other}");
            usage();
            std::process::exit(2);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drives_nonempty() {
        assert!(!drives().is_empty());
    }

    #[test]
    fn arg_val_reads_pair() {
        let a: Vec<String> = vec!["--in".into(), "x.mp4".into()];
        assert_eq!(arg_val(&a, "--in").unwrap(), "x.mp4");
        assert!(arg_val(&a, "--out").is_none());
    }

    #[test]
    fn merge_patches_nested() {
        let mut a = json!({"task": {"speed": 1.0, "use_bgm": true}, "x": 1});
        merge_json(&mut a, &json!({"task": {"speed": 1.4}}));
        assert_eq!(a["task"]["speed"], 1.4);
        assert_eq!(a["task"]["use_bgm"], true);
        assert_eq!(a["x"], 1);
    }

    /// 界面键名桥必须可逆：后端 PascalCase → 界面 snake_case → 后端 PascalCase 一棵树都不许变。
    #[test]
    fn ui_key_bridge_roundtrip() {
        let s = SettingsFile::default();
        let v = serde_json::to_value(&s).unwrap();
        let ui = to_ui(&v);
        let back = from_ui(&ui);
        assert_eq!(back, v, "键名转换不可逆，说明有字段名不符合规律，需要加映射");

        // 抽查界面确实拿到的是 snake_case
        assert!(ui.get("subtitle_source").is_some());
        assert!(ui["task"].get("use_modify_wenan").is_some());
        assert!(ui["task"].get("cover_ai").is_some());
        assert!(ui["task"].get("cover_title_only_ai").is_some());
        assert!(ui["jianying"].get("sub_max_chars").is_some());
        assert!(ui["models"].get("search_bg").is_some());
    }

    #[test]
    fn urlenc_keeps_slashes() {
        let s = urlenc(r"C:\a b\c.wav");
        assert!(s.contains('%'));
        assert!(s.contains("C:"));
    }
}
