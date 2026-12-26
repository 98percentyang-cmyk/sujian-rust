//! 原版提示词原文（逐字内置）。
//!
//! 来源：
//!   * 服务端 `GetTipList` 抓取（与原版 `Api.GetPromptAsync` 下发逐字一致）：
//!     `GaixieSendWen1`（直出单页·扰动改写）、`DisruptMainLine` / `DisruptDeep`（改写方式）、
//!     `ShenheTextLength`（字数审核）、`GaixieBatchWenAn2`（按原剧情改写生成文案 2）。
//!   * 原版 `PiliangZhiChu.cs` 内置常量：`ZhiChuGaiXieWenAn`（批量直出改写提示词）、
//!     `RewriteModeSimple` / `RewriteModeDeep`（简单修改 / 深度修改）、
//!     `KeepOriginalInstruction` / `FullRewriteInstruction`（保留原片对话 / 全文改写）。
//!
//! 全部按原文落盘在 `crates/sj-pipeline/prompts/*.txt`，用 `include_str!` 引入，不做任何改写。

pub const GAIXIE_SEND_WEN1: &str = include_str!("../prompts/GaixieSendWen1.txt");
pub const DISRUPT_MAIN_LINE: &str = include_str!("../prompts/DisruptMainLine.txt");
pub const DISRUPT_DEEP: &str = include_str!("../prompts/DisruptDeep.txt");
pub const SHENHE_TEXT_LENGTH: &str = include_str!("../prompts/ShenheTextLength.txt");
pub const GAIXIE_BATCH_WENAN2: &str = include_str!("../prompts/GaixieBatchWenAn2.txt");

pub const ZHICHU_GAIXIE_WENAN: &str = include_str!("../prompts/ZhiChuGaiXieWenAn.txt");
pub const REWRITE_MODE_SIMPLE: &str = include_str!("../prompts/RewriteModeSimple.txt");
pub const REWRITE_MODE_DEEP: &str = include_str!("../prompts/RewriteModeDeep.txt");
pub const ZHICHU_KEEP_ORIGINAL_INSTR: &str = include_str!("../prompts/KeepOriginalInstruction.txt");
pub const ZHICHU_FULL_REWRITE_INSTR: &str = include_str!("../prompts/FullRewriteInstruction.txt");

// ── 短剧/影视深度能力（原版 `DuanjuPrompts.cs` 9 条常量逐字提取，落盘 `prompts/duanju/*.txt`）──
pub const DUANJU_VIDEO_FENXI: &str = include_str!("../prompts/duanju/DuanJuVideoFenxi.txt");
pub const DUANJU_FENXI_JUQING: &str = include_str!("../prompts/duanju/DuanjuFenxiJuqing.txt");
pub const DUANJU_GOUXUE_KAITOU: &str = include_str!("../prompts/duanju/DuanjuGouXueKaitou.txt");
pub const DUANJU_KAITOU_GAOGUANG: &str = include_str!("../prompts/duanju/DuanjuKaitouGaoguang.txt");
pub const DUANJU_RANJIAN: &str = include_str!("../prompts/duanju/DuanjuRanjian.txt");
pub const DUANJU_SEND_WEN: &str = include_str!("../prompts/duanju/DuanjuSendWen.txt");
pub const DUANJU_SHENHE_WENAN: &str = include_str!("../prompts/duanju/DuanjuShenheWenan.txt");
pub const DUANJU_SHENHE_WENAN1: &str = include_str!("../prompts/duanju/DuanjuShenheWenan1.txt");
pub const DUANJU_XUANZE_JINGTOU: &str = include_str!("../prompts/duanju/DuanjuXuanzeJingtou.txt");

// ── 画面识别/剧情（服务端 `GetTipList` 抓取，落盘 `prompts/huamian/*.txt`）──
/// `code=fenxi_video`：原版帧识别的画面描述提示词
pub const FRAME_FENXI_VIDEO: &str = include_str!("../prompts/huamian/FrameFenxiVideo.txt");
/// `code=SearchBackground`：影片背景搜索（含 `{0}` 占位）
pub const SEARCH_BACKGROUND: &str = include_str!("../prompts/huamian/SearchBackground.txt");
/// `code=FenxiJuqing1`：剧情节点切分
pub const FENXI_JUQING1: &str = include_str!("../prompts/huamian/FenxiJuqing1.txt");
/// `code=FenxiJuqing2`：逐场景剧情补充
pub const FENXI_JUQING2: &str = include_str!("../prompts/huamian/FenxiJuqing2.txt");