//! 与原版完全对齐的参数模型。
//!
//! 原版用两份 JSON 存配置：
//!   * `Config/zc_settings.txt` —— 创作页（二创/解说）的全部任务参数
//!   * `Config/jianying_export_config.json` —— 导出剪映的字幕/BGM 模板
//!
//! 这里用 serde 的 PascalCase 重命名让字段名与文件键名一一对应，做到"原版配置能直接导入"。

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

// ---------------------------------------------------------------- 封面标题行

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, rename_all = "PascalCase")]
pub struct CoverLine {
    pub font_name: String,
    pub text_color: String,
    pub border_color: String,
    pub bg_color: String,
}

impl Default for CoverLine {
    fn default() -> Self {
        Self {
            font_name: "默认".into(),
            text_color: "#FFFFFF".into(),
            border_color: "#000000".into(),
            bg_color: String::new(),
        }
    }
}

// ---------------------------------------------------------------- 创作页参数

/// 原版 `LogoMaskShape`：Logo 遮挡形状（Type="rect"|"circle"，像素坐标）
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default, rename_all = "PascalCase")]
pub struct LogoShape {
    #[serde(rename = "Type", alias = "type")]
    pub kind: String,
    #[serde(alias = "x")]
    pub x: f64,
    #[serde(alias = "y")]
    pub y: f64,
    #[serde(alias = "w")]
    pub w: f64,
    #[serde(alias = "h")]
    pub h: f64,
}

/// 对应原版 `zc_settings.txt`。默认值取自原版出厂配置。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, rename_all = "PascalCase")]
pub struct TaskSettings {
    pub output_path: String,
    pub use_modify_wenan: bool,
    pub rewrite_no_change: bool,
    pub rewrite_deep: bool,
    pub keep_original: bool,
    /// 原版直出单页（QuChongZhiChu）「改写模式」：true = 扰动改写（disrupt 分支），false = 普通改写
    /// （`RewriteMode` 是原版 quchong_jianying_settings.txt 的键名，导入原版配置时兼容）
    #[serde(default, alias = "RewriteMode")]
    pub rewrite_disrupt: bool,
    /// 原版直出单页「改写方式」：true = 主线剧情（DisruptMainLine），false = 深度改写（DisruptDeep）
    #[serde(default)]
    pub disrupt_main_line: bool,
    /// 原版直出单页「保留原片比例」下拉索引（0..=10 → 0%..100%）
    #[serde(default)]
    pub original_ratio_index: i32,
    /// 原版直出单页「目标时长」百分比（默认 50）
    #[serde(default)]
    pub duration_percent: f64,
    /// 原版直出单页「自定义改写提示词」（留空 = 按改写方式用原版默认 主线/深度 提示词）
    #[serde(default)]
    pub rewrite_prompt: String,
    /// 原版直出单页「保留开头」：开头 5 秒内（段起点 < 5s）的片段不参与改写
    #[serde(default)]
    pub keep_opening: bool,
    /// 原版单页（直出 / 剪映版）「审核」：改写完成后暂停，弹窗逐段编辑解说文案再继续配音
    #[serde(default)]
    pub review: bool,
    pub deep_think: bool,
    pub language_code: String,

    pub sub_font_name: String,
    pub sub_font_size: u32,
    pub sub_text_color: String,
    pub sub_border_color: String,

    pub use_keyword: bool,
    pub kw_font_name: String,
    pub kw_font_size: u32,
    pub kw_text_color: String,
    pub kw_border_color: String,

    pub use_huazi: bool,
    pub use_bgm: bool,
    /// 原版 Config.trim_center：直出版解说段「居中裁 min(配音,原段) 不变速」（批量直出页置 true，单页直出为 false）
    #[serde(default)]
    pub trim_center: bool,
    pub mask_original: bool,
    pub mask_blur: bool,
    /// 原字幕遮挡区域（原版界面上框选的区域，像素坐标；宽或高为 0 表示未设置 → 直出版跳过遮挡）
    #[serde(default)]
    pub mask_region_x: i32,
    #[serde(default)]
    pub mask_region_y: i32,
    #[serde(default)]
    pub mask_region_w: i32,
    #[serde(default)]
    pub mask_region_h: i32,
    /// Logo 多形状遮罩开关（形状数据见 `logo_shapes`）
    #[serde(default)]
    pub logo_mask: bool,
    /// Logo 遮挡形状（原版 `LogoMaskShape`：Type="rect"|"circle"，像素坐标，相对源视频分辨率）
    #[serde(default)]
    pub logo_shapes: Vec<LogoShape>,

    pub use_dedup: bool,
    pub dedup_scale: bool,
    pub dedup_rotate: bool,
    pub dedup_flip: bool,
    pub dedup_brightness: bool,
    pub dedup_contrast: bool,
    pub dedup_sharpen: bool,

    pub auto_title: bool,
    pub title_from_content: bool,
    pub auto_cover: bool,
    #[serde(rename = "CoverAI")]
    pub cover_ai: bool,
    #[serde(rename = "CoverTitleOnlyAI")]
    pub cover_title_only_ai: bool,
    pub cover169: bool,
    pub cover916: bool,
    pub cover11: bool,
    pub cover43: bool,
    pub cover34: bool,
    pub cover_title_lines: u32,
    pub cover_title_line_settings: Vec<CoverLine>,

    pub voice_platform: String,
    pub voice_name: String,
    pub voice_code: String,
    pub speed: f32,
    pub pitch: f32,
    pub volume: f32,
    pub voice_volume: f32,
    pub bgm_volume: f32,

    pub use_sweep_light: bool,
    pub sweep_transparency: f32,
    pub sweep_speed: f32,
    pub sweep_width: f32,

    pub use_pip_mask: bool,
    pub pip_mask_feather: u32,
    pub pip_mask_opacity: u32,
    pub pip_portrait_has_sel: bool,
    pub pip_portrait_x: u32,
    pub pip_portrait_y: u32,
    pub pip_portrait_w: u32,
    pub pip_portrait_h: u32,
    pub pip_landscape_has_sel: bool,
    pub pip_landscape_x: u32,
    pub pip_landscape_y: u32,
    pub pip_landscape_w: u32,
    pub pip_landscape_h: u32,
    pub pip_materials: Vec<String>,
}

impl Default for TaskSettings {
    fn default() -> Self {
        Self {
            output_path: String::new(),
            use_modify_wenan: true,
            rewrite_no_change: false,
            rewrite_deep: false,
            keep_original: true,
            rewrite_disrupt: false,
            disrupt_main_line: false,
            original_ratio_index: 0,
            duration_percent: 50.0,
            rewrite_prompt: String::new(),
            keep_opening: false,
            review: false,
            deep_think: false,
            language_code: "zh".into(),

            sub_font_name: "默认随机".into(),
            sub_font_size: 12,
            sub_text_color: "#FFFFFF".into(),
            sub_border_color: "#000000".into(),

            use_keyword: true,
            kw_font_name: "默认随机".into(),
            kw_font_size: 12,
            kw_text_color: "#000000".into(),
            kw_border_color: "#FFD400".into(),

            use_huazi: false,
            use_bgm: true,
            trim_center: false,
            mask_original: false,
            mask_blur: false,
            mask_region_x: 0,
            mask_region_y: 0,
            mask_region_w: 0,
            mask_region_h: 0,
            logo_mask: false,
            logo_shapes: Vec::new(),

            use_dedup: true,
            dedup_scale: true,
            dedup_rotate: true,
            dedup_flip: true,
            dedup_brightness: true,
            dedup_contrast: true,
            dedup_sharpen: true,

            auto_title: true,
            title_from_content: false,
            auto_cover: true,
            cover_ai: false,
            cover_title_only_ai: false,
            cover169: true,
            cover916: false,
            cover11: false,
            cover43: false,
            cover34: false,
            cover_title_lines: 1,
            cover_title_line_settings: vec![CoverLine::default()],

            voice_platform: "火山配音".into(),
            voice_name: "小何 2.0".into(),
            voice_code: "zh_female_xiaohe_uranus_bigtts".into(),
            speed: 1.0,
            pitch: 1.0,
            volume: 1.0,
            voice_volume: 1.8,
            bgm_volume: 0.6,

            use_sweep_light: false,
            sweep_transparency: 90.0,
            sweep_speed: 0.3,
            sweep_width: 2.0,

            use_pip_mask: false,
            pip_mask_feather: 15,
            pip_mask_opacity: 50,
            pip_portrait_has_sel: false,
            pip_portrait_x: 0,
            pip_portrait_y: 0,
            pip_portrait_w: 0,
            pip_portrait_h: 0,
            pip_landscape_has_sel: false,
            pip_landscape_x: 0,
            pip_landscape_y: 0,
            pip_landscape_w: 0,
            pip_landscape_h: 0,
            pip_materials: Vec::new(),
        }
    }
}

impl TaskSettings {
    /// 文案改写方式：no_change / simple / deep
    pub fn rewrite_mode(&self) -> &'static str {
        if self.use_modify_wenan && self.rewrite_deep {
            "deep"
        } else if self.use_modify_wenan && self.rewrite_no_change {
            "no_change"
        } else if self.use_modify_wenan {
            "simple"
        } else {
            "off"
        }
    }

    /// 是否保留原片对话
    pub fn keep_dialogue(&self) -> bool {
        self.keep_original
    }

    /// 去重需要动画面吗
    pub fn dedup_visual(&self) -> bool {
        self.use_dedup
            && (self.dedup_scale
                || self.dedup_rotate
                || self.dedup_flip
                || self.dedup_brightness
                || self.dedup_contrast
                || self.dedup_sharpen)
    }

    pub fn sanitize(&mut self) {
        if self.sub_font_size == 0 || self.sub_font_size > 200 {
            self.sub_font_size = 12;
        }
        if self.kw_font_size == 0 || self.kw_font_size > 200 {
            self.kw_font_size = 12;
        }
        if !(0.5..=2.0).contains(&self.speed) {
            self.speed = 1.0;
        }
        if !(0.5..=2.0).contains(&self.pitch) {
            self.pitch = 1.0;
        }
        if !(0.0..=2.0).contains(&self.volume) {
            self.volume = 1.0;
        }
        if !(0.0..=4.0).contains(&self.voice_volume) {
            self.voice_volume = 1.8;
        }
        if !(0.0..=1.0).contains(&self.bgm_volume) {
            self.bgm_volume = 0.6;
        }
        if self.cover_title_lines == 0 || self.cover_title_lines > 3 {
            self.cover_title_lines = 1;
        }
        while self.cover_title_line_settings.len() < self.cover_title_lines as usize {
            self.cover_title_line_settings.push(CoverLine::default());
        }
        self.cover_title_line_settings.truncate(self.cover_title_lines as usize);
        if self.language_code.trim().is_empty() {
            self.language_code = "zh".into();
        }
        if self.voice_name.trim().is_empty() {
            self.voice_name = "小何 2.0".into();
            self.voice_code = "zh_female_xiaohe_uranus_bigtts".into();
        }
    }

    /// 封面要生成的尺寸列表，例如 ["16:9","1:1"]
    pub fn cover_ratios(&self) -> Vec<&'static str> {
        let mut v = Vec::new();
        if self.cover169 {
            v.push("16:9");
        }
        if self.cover916 {
            v.push("9:16");
        }
        if self.cover11 {
            v.push("1:1");
        }
        if self.cover43 {
            v.push("4:3");
        }
        if self.cover34 {
            v.push("3:4");
        }
        if v.is_empty() {
            v.push("16:9");
        }
        v
    }
}

// ---------------------------------------------------------------- 剪映导出模板

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, rename_all = "PascalCase")]
pub struct JianyingCfg {
    /// 剪映草稿根目录（原版此字段单独存放，这里并入模板）
    pub jianying_dir: String,
    pub use_packaging: bool,
    pub use_keyword: bool,
    pub use_bgm: bool,
    pub end_padding_ms: u32,
    pub sub_max_chars: u32,
    pub speed_method: u32,
    pub keywords: Vec<String>,
    pub sub_font: Option<String>,
    pub sub_font_size: u32,
    pub sub_in_anim: Option<String>,
    pub sub_out_anim: Option<String>,
    pub sub_text_color: String,
    pub sub_border_color: String,
    pub kw_font: Option<String>,
    pub kw_font_size: u32,
    pub kw_text_color: String,
    pub kw_border_color: String,
    pub sub_font_index: u32,
    pub sub_font_size_index: u32,
    pub sub_in_anim_index: u32,
    pub sub_out_anim_index: u32,
    pub kw_font_index: u32,
    pub kw_font_size_index: u32,
    pub bgm_index: u32,
    pub bgm_volume_db: f32,
    pub use_huazi: bool,
    pub huazi_font_index: u32,
    pub huazi_time_index: u32,
}

impl Default for JianyingCfg {
    fn default() -> Self {
        Self {
            jianying_dir: String::new(),
            use_packaging: true,
            use_keyword: false,
            use_bgm: true,
            // 与原版 ExportJianYing 的 endPaddingMs 默认值一致：每句说完后再留 0.5s 空白，
            // 画面因此有余量按接近原速走，不必数倍速扫过（留白=0 时短句会被逼出极端变速）
            end_padding_ms: 500,
            sub_max_chars: 16,
            speed_method: 1,
            keywords: Vec::new(),
            sub_font: None,
            sub_font_size: 12,
            sub_in_anim: None,
            sub_out_anim: None,
            sub_text_color: "#FFFFFF".into(),
            sub_border_color: "#000000".into(),
            kw_font: None,
            kw_font_size: 12,
            kw_text_color: "#FFFF00".into(),
            kw_border_color: "#000000".into(),
            sub_font_index: 1,
            sub_font_size_index: 7,
            sub_in_anim_index: 1,
            sub_out_anim_index: 1,
            kw_font_index: 5,
            kw_font_size_index: 7,
            bgm_index: 0,
            bgm_volume_db: -14.56,
            use_huazi: false,
            huazi_font_index: 2,
            huazi_time_index: 0,
        }
    }
}

impl JianyingCfg {
    /// 字幕最长字数
    pub fn max_chars(&self) -> usize {
        (self.sub_max_chars.max(4) as usize).min(60)
    }
}

// ---------------------------------------------------------------- AI 模型分配

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "PascalCase")]
pub struct ModelSlot {
    /// 页面显示名
    pub label: String,
    pub model: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, rename_all = "PascalCase")]
pub struct AiModels {
    pub search_bg: ModelSlot,
    pub plot: ModelSlot,
    pub script: ModelSlot,
    pub match_shot: ModelSlot,
    pub find_shot: ModelSlot,
    pub huazi_sfx: ModelSlot,
    pub rewrite_analysis: ModelSlot,
    pub translate: ModelSlot,
    pub video_analysis: ModelSlot,
}

impl Default for AiModels {
    fn default() -> Self {
        let s = |l: &str, m: &str| ModelSlot { label: l.into(), model: m.into() };
        Self {
            search_bg: s("联网搜索背景信息", "deepseek-v4-flash-econ"),
            plot: s("分析剧情", "deepseek-v4-flash-econ"),
            script: s("生成文案", "deepseek-v4-pro-direct"),
            match_shot: s("匹配画面", "deepseek-v4-pro-direct"),
            find_shot: s("寻找画面", "deepseek-v4-flash-direct"),
            huazi_sfx: s("匹配花字音效", "deepseek-v4-flash-direct"),
            rewrite_analysis: s("一键改写分析", "deepseek-v4-flash-direct"),
            translate: s("翻译模型", "deepseek-v4-flash-direct"),
            video_analysis: s("视频画面分析模型", "qwen3.8-max-econ"),
        }
    }
}

impl AiModels {
    pub fn rows_mut(&mut self) -> Vec<(&'static str, &mut ModelSlot)> {
        vec![
            ("search_bg", &mut self.search_bg),
            ("plot", &mut self.plot),
            ("script", &mut self.script),
            ("match_shot", &mut self.match_shot),
            ("find_shot", &mut self.find_shot),
            ("huazi_sfx", &mut self.huazi_sfx),
            ("rewrite_analysis", &mut self.rewrite_analysis),
            ("translate", &mut self.translate),
            ("video_analysis", &mut self.video_analysis),
        ]
    }

    pub fn set(&mut self, key: &str, model: &str) -> bool {
        for (k, slot) in self.rows_mut() {
            if k == key {
                slot.model = model.to_string();
                return true;
            }
        }
        false
    }
}

// ---------------------------------------------------------------- 全局设置文件

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, rename_all = "PascalCase")]
pub struct SettingsFile {
    pub task: TaskSettings,
    pub jianying: JianyingCfg,
    pub models: AiModels,
    /// local | volcano —— 字幕提取方式
    pub subtitle_source: String,
    /// 火山 ASR 凭据
    pub volcano_app_id: String,
    pub volcano_token: String,
    pub volcano_cluster: String,
    /// 火山字幕识别（原版 ZimuPeizhiConfig：ApiKey + ResourceId，默认 volc.seedasr.auc）
    #[serde(default)]
    pub zimu_api_key: String,
    #[serde(default = "default_zimu_resource_id")]
    pub zimu_resource_id: String,
    /// 火山 TTS 凭据（1.0 老接口：appid + token）
    pub volcano_tts_app_id: String,
    pub volcano_tts_token: String,
    /// 火山豆包语音 2.0：`X-Api-Key`（原版 `Config/huoshan.txt` 的 `ApiKey`）
    #[serde(default)]
    pub volcano_tts_api_key: String,
    /// 火山豆包语音 2.0：`user.uid`（原版 `huoshan_U_id`，留空用 appid 兜底）
    #[serde(default)]
    pub volcano_tts_uid: String,
    /// 本地预置试听样音根目录（原版 `PeiYinDemo`，留空自动在程序目录/数据目录找）
    #[serde(default)]
    pub voice_sample_dir: String,
    /// 阿里云 NLS 凭据（原版 `Config/aliyun.txt`：AccessKeyId / AccessKeySecret / Appkey）
    #[serde(default)]
    pub aliyun_access_key_id: String,
    #[serde(default)]
    pub aliyun_access_key_secret: String,
    #[serde(default)]
    pub aliyun_nls_appkey: String,
    /// 腾讯云凭据（原版 `Config/tencent.txt`：SecretId / SecretKey）
    #[serde(default)]
    pub tencent_secret_id: String,
    #[serde(default)]
    pub tencent_secret_key: String,
    /// 云端阿里克隆（原版算力平台：网关基址 + Key + 克隆 voice_id）
    #[serde(default)]
    pub clone_api_base: String,
    #[serde(default)]
    pub clone_api_key: String,
    #[serde(default = "default_clone_model")]
    pub clone_model_code: String,
    #[serde(default)]
    pub clone_voice_id: String,
    /// 算力平台 / 自有 API
    pub api_base: String,
    pub api_key: String,
    /// 本机 ASR / TTS 服务
    pub whisper_url: String,
    /// 本机识别引擎：whisper | sensevoice
    #[serde(default = "default_asr_engine")]
    pub asr_engine: String,
    #[serde(default = "default_sensevoice_url")]
    pub sensevoice_url: String,
    pub tts_url: String,
    pub bgm_dir: String,
    /// 配音员收藏
    pub fav_voices: Vec<String>,
}

impl Default for SettingsFile {
    fn default() -> Self {
        Self {
            task: TaskSettings::default(),
            jianying: JianyingCfg::default(),
            models: AiModels::default(),
            subtitle_source: "volcano".into(),
            volcano_app_id: String::new(),
            volcano_token: String::new(),
            volcano_cluster: "volcengine_im".into(),
            zimu_api_key: String::new(),
            zimu_resource_id: default_zimu_resource_id(),
            volcano_tts_app_id: String::new(),
            volcano_tts_token: String::new(),
            volcano_tts_api_key: String::new(),
            volcano_tts_uid: String::new(),
            voice_sample_dir: String::new(),
            aliyun_access_key_id: String::new(),
            aliyun_access_key_secret: String::new(),
            aliyun_nls_appkey: String::new(),
            tencent_secret_id: String::new(),
            tencent_secret_key: String::new(),
            clone_api_base: String::new(),
            clone_api_key: String::new(),
            clone_model_code: default_clone_model(),
            clone_voice_id: String::new(),
            api_base: String::new(),
            api_key: String::new(),
            whisper_url: "http://127.0.0.1:6020".into(),
            asr_engine: default_asr_engine(),
            sensevoice_url: default_sensevoice_url(),
            tts_url: "http://127.0.0.1:6010".into(),
            bgm_dir: String::new(),
            fav_voices: vec!["小何 2.0".into()],
        }
    }
}

pub fn settings_path() -> PathBuf {
    super::data_dir().join("settings.json")
}

fn default_asr_engine() -> String {
    "whisper".into()
}

fn default_zimu_resource_id() -> String {
    "volc.seedasr.auc".into()
}

/// 云端阿里克隆默认模型（原版 `Api.cs` 固定 cosyvoice-v3.5-plus）
fn default_clone_model() -> String {
    "cosyvoice-v3.5-plus".into()
}

fn default_sensevoice_url() -> String {
    "http://127.0.0.1:6021".into()
}

impl SettingsFile {
    pub fn load() -> Self {
        let p = settings_path();
        let mut s = fs::read_to_string(&p)
            .ok()
            .and_then(|t| serde_json::from_str::<SettingsFile>(&t).ok())
            .unwrap_or_default();
        if !p.exists() {
            s.import_from_original();
            let _ = s.save();
        }
        s.task.sanitize();
        s
    }

    pub fn save(&self) -> Result<()> {
        fs::create_dir_all(super::data_dir())?;
        let text = serde_json::to_string_pretty(self)?;
        fs::write(settings_path(), text).with_context(|| "写入 settings.json 失败")?;
        // 同时按原版格式落一份，方便用户核对/迁移
        let _ = fs::write(
            super::data_dir().join("zc_settings.txt"),
            serde_json::to_string_pretty(&self.task).unwrap_or_default(),
        );
        let _ = fs::write(
            super::data_dir().join("jianying_export_config.json"),
            serde_json::to_string_pretty(&self.jianying).unwrap_or_default(),
        );
        Ok(())
    }

    /// 首次运行时尝试从同目录的「运行版/Config」导入原版配置
    pub fn import_from_original(&mut self) {
        let mut roots: Vec<PathBuf> = Vec::new();
        if let Ok(dir) = std::env::var("SUJIAN_ORIGINAL_DIR") {
            roots.push(PathBuf::from(dir));
        }
        if let Ok(exe) = std::env::current_exe() {
            let mut cur = exe.parent();
            for _ in 0..4 {
                if let Some(d) = cur {
                    roots.push(d.to_path_buf());
                    cur = d.parent();
                }
            }
        }
        for r in roots {
            let cfg_dir = r.join("运行版").join("Config");
            let cfg_dir = if cfg_dir.is_dir() { cfg_dir } else { r.join("Config") };
            let zc = cfg_dir.join("zc_settings.txt");
            if let Ok(t) = fs::read_to_string(&zc) {
                if let Ok(v) = serde_json::from_str::<TaskSettings>(&t) {
                    self.task = v;
                    super::info(&format!("已导入原版任务参数: {}", zc.display()));
                }
            }
            let jy = cfg_dir.join("jianying_export_config.json");
            if let Ok(t) = fs::read_to_string(&jy) {
                if let Ok(v) = serde_json::from_str::<JianyingCfg>(&t) {
                    let dir = self.jianying.jianying_dir.clone();
                    self.jianying = v;
                    if self.jianying.jianying_dir.trim().is_empty() {
                        self.jianying.jianying_dir = dir;
                    }
                    super::info(&format!("已导入原版剪映模板: {}", jy.display()));
                }
            }
        }
    }

    /// 从任意路径导入一份原版 zc_settings.txt
    pub fn import_task_file(&mut self, path: &Path) -> Result<()> {
        let t = fs::read_to_string(path).with_context(|| format!("读取失败: {}", path.display()))?;
        let v: TaskSettings = serde_json::from_str(&t).context("不是合法的原版 zc_settings.txt")?;
        self.task = v;
        self.task.sanitize();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_match_original() {
        let t = TaskSettings::default();
        let v = serde_json::to_value(&t).unwrap();
        // 关键键名必须与原版 zc_settings.txt 完全一致
        for k in [
            "OutputPath", "UseModifyWenan", "RewriteNoChange", "RewriteDeep", "KeepOriginal",
            "DeepThink", "LanguageCode", "SubFontName", "SubFontSize", "SubTextColor",
            "SubBorderColor", "UseKeyword", "KwFontName", "KwTextColor", "KwBorderColor",
            "UseHuazi", "UseBgm", "MaskOriginal", "MaskBlur", "UseDedup", "DedupScale",
            "DedupRotate", "DedupFlip", "DedupBrightness", "DedupContrast", "DedupSharpen",
            "AutoTitle", "TitleFromContent", "AutoCover", "CoverAI", "Cover169", "Cover916",
            "Cover11", "Cover43", "Cover34", "CoverTitleLines", "CoverTitleLineSettings",
            "VoicePlatform", "VoiceName", "VoiceCode", "Speed", "Pitch", "Volume",
            "VoiceVolume", "BgmVolume", "UseSweepLight", "SweepTransparency", "SweepSpeed",
            "SweepWidth", "UsePipMask", "PipMaskFeather", "PipMaskOpacity",
            "PipPortraitHasSel", "PipPortraitX", "PipPortraitW", "PipLandscapeHasSel",
            "PipMaterials",
        ] {
            assert!(v.get(k).is_some(), "缺少键 {k}");
        }
    }

    #[test]
    fn jianying_keys_match() {
        let v = serde_json::to_value(JianyingCfg::default()).unwrap();
        for k in [
            "UsePackaging", "UseKeyword", "UseBgm", "EndPaddingMs", "SubMaxChars",
            "SpeedMethod", "Keywords", "SubFont", "SubFontSize", "SubInAnim", "SubOutAnim",
            "SubTextColor", "SubBorderColor", "KwFont", "KwFontSize", "KwTextColor",
            "KwBorderColor", "SubFontIndex", "SubFontSizeIndex", "SubInAnimIndex",
            "SubOutAnimIndex", "KwFontIndex", "KwFontSizeIndex", "BgmIndex", "BgmVolumeDb",
            "UseHuazi", "HuaziFontIndex", "HuaziTimeIndex",
        ] {
            assert!(v.get(k).is_some(), "缺少键 {k}");
        }
    }

    #[test]
    fn dedup_master_switch_wins() {
        // 子项全开，但总开关关掉时不能有任何画面处理
        let mut t = TaskSettings::default();
        t.dedup_scale = true;
        t.dedup_rotate = true;
        t.dedup_flip = true;
        t.dedup_brightness = true;
        t.dedup_contrast = true;
        t.dedup_sharpen = true;
        t.use_dedup = false;
        assert!(!t.dedup_visual(), "总开关关闭时不应去重");
        t.use_dedup = true;
        assert!(t.dedup_visual(), "总开关打开且子项有勾选时应去重");
    }

    #[test]
    fn rewrite_mode_switches() {
        let mut t = TaskSettings::default();
        assert_eq!(t.rewrite_mode(), "simple");
        t.rewrite_deep = true;
        assert_eq!(t.rewrite_mode(), "deep");
        t.rewrite_deep = false;
        t.rewrite_no_change = true;
        assert_eq!(t.rewrite_mode(), "no_change");
        t.use_modify_wenan = false;
        assert_eq!(t.rewrite_mode(), "off");
    }

    #[test]
    fn cover_ratios_fallback() {
        let mut t = TaskSettings::default();
        t.cover169 = false;
        assert_eq!(t.cover_ratios(), vec!["16:9"]);
        t.cover916 = true;
        assert_eq!(t.cover_ratios(), vec!["9:16"]);
    }

    #[test]
    fn models_set_by_key() {
        let mut m = AiModels::default();
        assert!(m.set("script", "x-1"));
        assert_eq!(m.script.model, "x-1");
        assert!(!m.set("nope", "y"));
    }

    /// LogoShape 同时接受界面小写键（/api/task per_input 直接反序列化）与设置桥 PascalCase 键
    #[test]
    fn logo_shape_accepts_both_key_cases() {
        let lower: LogoShape =
            serde_json::from_str(r#"{"type":"circle","x":10,"y":20,"w":30,"h":40}"#).unwrap();
        assert_eq!(lower.kind, "circle");
        assert_eq!((lower.x, lower.y, lower.w, lower.h), (10.0, 20.0, 30.0, 40.0));
        let upper: LogoShape =
            serde_json::from_str(r#"{"Type":"rect","X":1,"Y":2,"W":3,"H":4}"#).unwrap();
        assert_eq!(upper.kind, "rect");
        assert_eq!((upper.x, upper.y, upper.w, upper.h), (1.0, 2.0, 3.0, 4.0));
    }
}
