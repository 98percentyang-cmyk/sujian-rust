//! 画面 ↔ 配音 逐句对齐（对应原版 `ExportJianYing.CalculateSubSegments` 的逐句变速映射）。
//!
//! 原版做法的本质：把成片的时间轴按「句」切成一段段，每段取原片对应的那一段画面，
//! 用 `setpts` 按 `rawSpeed = 原画面时长 / 新配音时长` 变速后首尾相接
//! （0.8~1.2 直接变速；>1.2 居中裁；<0.8 借下一句前的间隙）。
//! 结果：成片总长 = Σ(配音 + 尾留白)，画面逐句跟着语音走，不存在"尾部整段裁掉"。
//!
//! 这里不复刻它那个"裁剪 / 借间隙"的档位分支，而是用一个更省一次编码的等价实现：
//! 全部句子的逐段线性映射写成**一条嵌套 if 的 setpts 表达式**，一趟 setpts 就把整条
//! 时间轴重排完，不需要 split/trim/concat 那一堆滤镜节点（那种写法要么上游缓存整片帧、
//! 内存爆掉，要么得分批编码、多花几倍时间）。
//!
//!   f(T) = if(T∈[s_i,e_i)) → d_i + (T - s_i) · r_i,   r_i = 目标时长_i / 源时长_i
//!
//! 各段源区间首尾相接覆盖全片，所以映射连续、无空洞、无重叠，末段结束正好落在配音末尾。
//!
//! 限制：ffmpeg 的表达式解析器有 token / 嵌套深度上限，实测 90 段可用、100 段报错。
//! 所以逐句块要先聚类（相邻同速档合并）压到 `MAX_BLOCKS` 以内。

use sj_media::Segment;

/// 一块画面：源片区间 `[src_start, src_end)` 映射到成片区间 `[dst_start, dst_end)`
#[derive(Debug, Clone, Copy)]
pub struct Block {
    pub src_start: f64,
    pub src_end: f64,
    pub dst_start: f64,
    pub dst_end: f64,
}

impl Block {
    pub fn src_len(&self) -> f64 {
        (self.src_end - self.src_start).max(0.0)
    }
    pub fn dst_len(&self) -> f64 {
        (self.dst_end - self.dst_start).max(0.0)
    }
    /// 变速比：>1 表示这段画面被压缩（变快），<1 表示被拉长（变慢）
    pub fn speed(&self) -> f64 {
        let d = self.dst_len();
        if d <= 1e-6 {
            1.0
        } else {
            self.src_len() / d
        }
    }
}

/// ffmpeg eval 的 token 预算下实测可用的最大段数（90 可用 / 100 报错，留 15 余量）
pub const MAX_BLOCKS: usize = 75;

/// 允许的变速区间（源时长 / 目标时长）。
/// ±10% 以内重复帧不超过 10%（30fps 下约每 10 帧 1 帧），肉眼基本察觉不到；
/// 超出的部分不再靠变速消化，改成裁画面（画面多）或定格（画面不够）。
pub const SPEED_LO: f64 = 0.9;
pub const SPEED_HI: f64 = 1.1;

/// 超过这个倍数才允许裁画面（原版 1.2）。放宽的原因见 [`plan_blocks`]：
/// 裁切会让段与段之间断开，实测断档比"略快"更伤观感。
pub const CUT_ABOVE: f64 = 1.5;

fn char_count(s: &str) -> usize {
    s.chars().filter(|c| !c.is_whitespace()).count()
}

/// 逐句对齐：把配音句（`dubbed`，已经是新时间轴）映射到原片字幕段（`asr`）。
///
/// 做法是字符游标：新文案是原字幕改写来的，顺序与内容位置基本一致，
/// 因此「第 j 句在新文案里的累计字数 / 新文案总字数」可以按比例定位回原文位置，
/// 再落到原文所对应的那一条字幕段，取其 `start` 作为该句画面的起点。
/// 相邻两句画面区间因此首尾相接、无重叠、覆盖全片，不需要额外填补空档。
pub fn align(asr: &[Segment], dubbed: &[Segment], src_dur: f64) -> Vec<Block> {
    if asr.is_empty() || dubbed.is_empty() || src_dur <= 0.1 {
        return Vec::new();
    }

    // 首选路径：一段一句（原版的数据模型就是 1:1）。此时配对是确定的，不需要任何估算，
    // 画面切点 = 原片段边界，零误差。
    // 注意 dst 必须首尾相接：块与块之间若留空，那段时间没有帧，fps 只能重复上一帧，
    // 看起来就是每 0.5s 卡一下。所以 dst 取到「下一句开口」为止，留白由本段画面走完
    // （原版 target = 配音 + endPadding 也是这个意思）。
    if asr.len() == dubbed.len() && asr.len() >= 2 {
        let n = asr.len();
        let mut out = Vec::with_capacity(n);
        // 源区间必须**首尾相接连续覆盖**：段尾延伸到下一句开口处（含原片停顿），
        // 不能只取有声段 `asr[j].start..asr[j].end`。
        //
        // 这是原版的做法：`CalculateSubSegments` 第三档把 `num4` 借到 `nextSta - 0.1`，
        // 原版 srt 段还先按 maxGapSeconds 合并，段长本就覆盖停顿。丢掉停顿的后果是
        // 每个句末画面硬跳一次——逐帧运动量检测实测 38 个拼接点里 13 处帧差 32~83
        // （邻域仅 1~2），观感就是"一卡一卡、像拼凑"。
        //
        // 连续覆盖之后块内没有空洞，停顿画面按同一斜率匀速走完，句与句之间只剩下
        // 变速档位（与原版一致的居中裁 / 原速 / 轻变速），不再有整块画面瞬间消失。
        let mut cur = 0.0_f64.max(asr[0].start.min(src_dur));
        for j in 0..n {
            let d0 = dubbed[j].start;
            let d1 = if j + 1 < n { dubbed[j + 1].start } else { dubbed[n - 1].end };
            let a = cur;
            // 段尾 = 下一句开口（吃掉停顿）；最后一段到本句台词结束，残留片尾不用
            let b = if j + 1 < n {
                asr[j + 1].start.min(src_dur)
            } else {
                (asr[j].end + 0.5).min(src_dur)
            };
            let b = b.max(a + 1e-3);
            if d1 - d0 <= 1e-3 {
                continue;
            }
            out.push(Block { src_start: a, src_end: b, dst_start: d0, dst_end: d1 });
            cur = b;
        }
        if out.len() >= 2 {
            return out;
        }
    }

    // 回退路径：句数与段数不一致（整篇改写回退），按字符比例定位。

    // 原文字幕段的字符累计边界
    let mut cum_src: Vec<usize> = Vec::with_capacity(asr.len() + 1);
    cum_src.push(0);
    for s in asr {
        let n = char_count(&s.text).max(1);
        cum_src.push(cum_src.last().unwrap() + n);
    }
    let a_total = *cum_src.last().unwrap() as f64;

    // 配音句的字符累计
    let mut cum_new: Vec<usize> = Vec::with_capacity(dubbed.len() + 1);
    cum_new.push(0);
    for s in dubbed {
        let n = char_count(&s.text).max(1);
        cum_new.push(cum_new.last().unwrap() + n);
    }
    let b_total = *cum_new.last().unwrap() as f64;

    let dst_total = dubbed.last().map(|s| s.end).unwrap_or(0.0);
    if dst_total <= 0.1 {
        return Vec::new();
    }

    // 收集分界点：(源片时刻, 成片时刻)。两端固定为 (0,0) 与 (片长, 配音长)。
    let mut cuts: Vec<(f64, f64)> = vec![(0.0, 0.0)];
    for j in 1..dubbed.len() {
        let pos = (cum_new[j] as f64) * a_total / b_total;
        // 定位到原文第 i 条字幕段（用二分找最后一个 cum_src[i] <= pos）
        let mut lo = 0usize;
        let mut hi = asr.len();
        while lo + 1 < hi {
            let mid = (lo + hi) / 2;
            if (cum_src[mid] as f64) <= pos {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        let st = {
            // 段内插值：只取段起点会让画面提前/滞后最多一整段（原片 2s 量级），
            // 按字符在段内的比例再落一次，误差压到段内的一小截。
            let seg = &asr[lo];
            let ch0 = cum_src[lo] as f64;
            let ch1 = cum_src[lo + 1] as f64;
            let frac = if ch1 > ch0 { ((pos - ch0) / (ch1 - ch0)).clamp(0.0, 1.0) } else { 0.0 };
            (seg.start + (seg.end - seg.start) * frac).clamp(0.0, src_dur)
        };
        let dt = dubbed[j].start.clamp(0.0, dst_total);

        let (last_s, last_d) = *cuts.last().unwrap();
        // 必须严格递增，且给剩下的句子留出可用的源片长度，否则边界会挤成 0 长的段
        if st <= last_s + 1e-3 || dt <= last_d + 1e-3 {
            continue;
        }
        let remain_src = src_dur - st;
        let remain_cnt = (dubbed.len() - j) as f64;
        if remain_src < 0.02 * remain_cnt {
            continue;
        }
        cuts.push((st, dt));
    }
    cuts.push((src_dur, dst_total));

    // 分界点 → 块
    let mut out = Vec::with_capacity(cuts.len().saturating_sub(1));
    for i in 0..cuts.len().saturating_sub(1) {
        let (s0, d0) = cuts[i];
        let (s1, d1) = cuts[i + 1];
        if s1 - s0 <= 1e-3 || d1 - d0 <= 1e-3 {
            continue;
        }
        out.push(Block { src_start: s0, src_end: s1, dst_start: d0, dst_end: d1 });
    }
    out
}

fn merge2(a: &Block, b: &Block) -> Block {
    Block {
        src_start: a.src_start.min(b.src_start),
        src_end: a.src_end.max(b.src_end),
        dst_start: a.dst_start.min(b.dst_start),
        dst_end: a.dst_end.max(b.dst_end),
    }
}

/// 剔除块内的「无人声空档」。
///
/// 原片的字幕段之间天然有停顿（说话人换气、镜头切换时没人说话），这些空档在原片里
/// 本来就不占语音时间。如果把它们一并算进画面区间，短句就会被逼着用数倍速扫过一大段
/// 空画面——实测出现过 6.2 倍（0.5s 配音吞 3.1s 画面，其中 2.25s 是没人说话的空白），
/// 表现就是"画面飞快划过、和语音不同步"。这里把块收缩到有声部分，空档直接跳过
/// （视觉效果等同于原片自己的剪辑点），块与块之间因此允许源区间不连续——setpts 每块
/// 独立映射，本来就支持跳跃。
pub fn trim_gaps(blocks: &[Block], asr: &[Segment]) -> Vec<Block> {
    let voiced: Vec<(f64, f64)> = asr.iter().map(|s| (s.start, s.end)).collect();
    let mut out = Vec::with_capacity(blocks.len());
    for b in blocks {
        let (mut a, mut e) = (b.src_start, b.src_end);
        let mut segs: Vec<(f64, f64)> = voiced
            .iter()
            .filter_map(|(s, t)| {
                let x = a.max(*s);
                let y = e.min(*t);
                if y - x > 0.05 {
                    Some((x, y))
                } else {
                    None
                }
            })
            .collect();
        let covered: f64 = segs.iter().map(|(s, t)| t - s).sum();
        // 有声覆盖率不足 90% 说明块里夹着明显空档
        if !segs.is_empty() && covered < (e - a) * 0.9 {
            segs.sort_by(|x, y| {
                (y.1 - y.0)
                    .partial_cmp(&(x.1 - x.0))
                    .unwrap_or(std::cmp::Ordering::Equal)
            });
            let (s, t) = segs[0];
            // 保留下来的那段要够长，否则宁可不动（避免把画面切成碎渣）
            if t - s > (e - a) * 0.2 {
                a = s;
                e = t;
            }
        }
        out.push(Block { src_start: a, src_end: e, dst_start: b.dst_start, dst_end: b.dst_end });
    }
    out
}

/// 把变速比压回 `[lo, hi]`：速度越界的块与相邻块合并，合并后整体速度自然趋中。
///
/// 空档剔除能消掉大部分极端值，但"一句话被改写得特别短/特别长"这类差异还在，
/// 单块无论怎么取画面都会偏离。把它和邻块合成一块，等于让两句话共用一段画面区间，
/// 局部节奏平均掉，肉眼反而更顺。块数有下限（不许合成整片铺），剩下的极值交给裁切兜底。
pub fn smooth(blocks: &[Block], lo: f64, hi: f64, min_blocks: usize) -> Vec<Block> {
    let mut v = blocks.to_vec();
    if v.len() < 3 {
        return v;
    }
    let floor = min_blocks.max(2).min(v.len());
    let mut guard = v.len() * 3;
    while guard > 0 {
        guard -= 1;
        if v.len() <= floor {
            break;
        }
        // 找偏离最远的块
        let mut worst: Option<usize> = None;
        let mut worst_dev = 0.0f64;
        for (i, b) in v.iter().enumerate() {
            let s = b.speed();
            let dev = if s < lo {
                (lo - s) / lo
            } else if s > hi {
                (s - hi) / hi
            } else {
                0.0
            };
            if dev > worst_dev {
                worst_dev = dev;
                worst = Some(i);
            }
        }
        let Some(i) = worst else { break };
        let (j, k) = if i == 0 {
            (0, 1)
        } else if i == v.len() - 1 {
            (v.len() - 2, v.len() - 1)
        } else {
            let dl = (merge2(&v[i - 1], &v[i]).speed() - 1.0).abs();
            let dr = (merge2(&v[i], &v[i + 1]).speed() - 1.0).abs();
            if dl <= dr {
                (i - 1, i)
            } else {
                (i, i + 1)
            }
        };
        let m = merge2(&v[j], &v[k]);
        v.splice(j..=k, [m]);
    }
    v
}

/// 逐段变速（照 `ExportJianYing.CalculateSubSegments` 三档，上限放宽到 1.5）。
///
/// 原版对每个片段这样处理（`rawSpeed = 原画面时长 / 配音时长`）：
///   * `0.8 ≤ rawSpeed ≤ 1.2` → 直接按 rawSpeed 变速，画面区间不变
///   * `rawSpeed > 1.2`（画面明显过多）→ **速度锁 1.0，从原段居中裁**到配音时长
///   * `rawSpeed < 0.8`（画面不足）→ 先延到下一句画面起点前 0.1s 借停顿，再按新比例放慢
///
/// 这里的块区间本来就是「首尾相接、把原片停顿也含在内」，等价于原版第三档已经借满了间隙，
/// 所以 <0.8 只剩放慢。
///
/// 裁切上限从原版的 1.2 放宽到 [`CUT_ABOVE`]：居中裁会把该段画面的首尾丢掉，段与段之间
/// 因此**断开**，观众看到的就是"画面一跳"。实测 1.2 时本片 39 段里有 13 段要裁、
/// 21 处拼接点断开（最大缺口 2.2s），逐帧运动量检测出的异常跳变有 9 处；
/// 放宽到 1.5 后只剩 3 段要裁，其余段以 1.0~1.5 连续加速播完，画面不断档。
pub fn plan_blocks(blocks: &[Block], src_dur: f64) -> Vec<Block> {
    let mut out = Vec::with_capacity(blocks.len());
    for b in blocks {
        let sl = b.src_len();
        let dl = b.dst_len();
        if sl <= 1e-4 || dl <= 1e-4 {
            continue;
        }
        if sl / dl > CUT_ABOVE {
            // 居中裁到配音长度，速度锁 1.0：丢的是这段画面的首尾，节奏与看原片时一致
            let center = (b.src_start + b.src_end) / 2.0;
            let mut a = center - dl / 2.0;
            let mut e = a + dl;
            if a < 0.0 {
                a = 0.0;
                e = dl.min(src_dur);
            }
            if e > src_dur {
                e = src_dur;
                a = (src_dur - dl).max(0.0);
            }
            out.push(Block { src_start: a, src_end: e, dst_start: b.dst_start, dst_end: b.dst_end });
        } else {
            out.push(*b);
        }
    }
    out
}

/// 把块聚类到 `max_blocks` 以内：每次合并「速度差最小」的相邻两块。
///
/// 合并只会让块内的变速比取加权平均，块内个别句子会偏离理想速度几十毫秒，
/// 但相邻句的偏差互相抵掉，视觉上看不出来；换来的是表达式能塞进 ffmpeg 的 token 上限。
pub fn cluster(blocks: &[Block], max_blocks: usize) -> Vec<Block> {
    let mut v: Vec<Block> = blocks.to_vec();
    if v.len() <= max_blocks {
        return v;
    }
    while v.len() > max_blocks {
        let mut best = 0usize;
        let mut best_diff = f64::MAX;
        for i in 0..v.len() - 1 {
            let d = (v[i].speed() - v[i + 1].speed()).abs();
            if d < best_diff {
                best_diff = d;
                best = i;
            }
        }
        let a = v[best];
        let b = v[best + 1];
        let merged = Block {
            src_start: a.src_start,
            src_end: b.src_end,
            dst_start: a.dst_start,
            dst_end: b.dst_end,
        };
        v.splice(best..best + 2, [merged]);
    }
    v
}

/// 生成 setpts 表达式（不含外层引号）。
///
/// 语义：`T` 是**输入（原片）时间**，表达式返回**新 PTS（成片时间）**，
/// 所以区间判断用源片区间 `[src_start, src_end)`，返回值从 `dst_start` 起算
/// （早期有一版把区间写成成片时间，离线实测直接输出 14s，已纠正）。
///
/// 写法必须是**嵌套 if 链**，不能用"累积和 + clip()"：那套数学上等价，但实测 ffmpeg 的
/// `clip()` 在这种表达式里不可靠（38 段只输出 0.13s 画面），嵌套 if 同数据输出 83.43s（期望 83.45s）。
///
/// 变速比 `r = dst_len / src_len` 夹在 `[lo, hi]`：
///   * 原需求超出上限（要慢放太多）→ `sl·r` 填不满这段，块尾到下一块之间没有帧，
///     `fps` 滤镜会自动重复上一帧补满，视觉上就是短暂定格，不会黑屏
///   * 原需求低于下限（要快放太多）→ `min()` 把值截在 `dst_start + dst_len`，
///     多出来的画面直接跳过，落在块边界上等同剪辑点
///
/// 两条都不会产生 PTS 回退。
///
/// 深度上限实测 90 段可用 / 100 段报错，由调用方通过 [`cluster`] 压到 [`MAX_BLOCKS`] 以内。
pub fn setpts_expr(blocks: &[Block], dst_total: f64, src_dur: f64, lo: f64, hi: f64) -> String {
    let mut e = format!("{dst_total:.3}");
    for (i, b) in blocks.iter().enumerate().rev() {
        let sl = b.src_len();
        let dl = b.dst_len();
        if sl <= 1e-4 || dl <= 1e-4 {
            continue;
        }
        let r = (dl / sl).clamp(lo, hi);
        // 判断区间右端要延伸到下一块的源起点，不能只到本块 src_end。
        // 块之间是原片的停顿（没人说话），这些帧若落到 else 分支、PTS 被跳到片尾，
        // 就构成 PTS 回退，fps 只能缓冲重排整个流——实测表现是画面整体错位、
        // ffmpeg 报 "100 buffers queued in out_#0:0"。延伸到下一块起点后，停顿帧
        // 被 min() 钳在本块末尾，PTS 与下一块首帧重合，fps 直接吃掉，等价于原版跳过停顿。
        let right = blocks.get(i + 1).map(|n| n.src_start).unwrap_or(src_dur).max(b.src_end);
        e = format!(
            "if(between(T,{:.3},{:.3}),{:.3}+min((T-{:.3})*{:.6},{:.3}),{})",
            b.src_start, right, b.dst_start, b.src_start, r, dl, e
        );
    }
    // 片头帧（第一块源区间之前的画面）不能落到 else——else 是片尾时间 dst_total，
    // 让一帧带着 70 秒的 PTS 走到流最前面，fps 会按它把整段时间用这一帧填满（画面卡死）。
    // 这里把片头线性映射到 [0, 第一块成片起点)（build_pieces 的首块 dst_start = 0 → 全压在 0，fps 吃掉）。
    if let Some(f) = blocks.first() {
        if f.src_start > 0.01 && f.dst_start >= 0.0 && f.src_len() > 1e-4 && f.dst_len() > 1e-4 {
            let rr = (f.dst_start / f.src_start).clamp(lo, hi);
            e = format!("if(lt(T,{:.3}),T*{:.6},{})", f.src_start, rr, e);
        }
    }
    format!("{e}/TB")
}

/// 对齐 + 聚类 + 生成表达式的一步到位结果
pub struct Timeline {
    pub expr: String,
    pub blocks: Vec<Block>,
    /// 平均变速比（源时长 / 目标时长，>1 = 整体加快，<1 = 整体放慢）
    pub avg: f64,
}

/// 速度统计：变速比越界说明画面节奏被强行改得多，越少越好
impl Timeline {
    /// 变速比分布摘要，用来判断流畅度是否被个别段落拖累
    pub fn speed_stats(&self) -> (f64, f64, f64, usize, usize) {
        let mut v: Vec<f64> = self.blocks.iter().map(|b| b.speed()).collect();
        if v.is_empty() {
            return (1.0, 1.0, 1.0, 0, 0);
        }
        v.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        let min = v[0];
        let max = v[v.len() - 1];
        let p50 = v[v.len() / 2];
        // 统计口径跟着 plan_blocks 走：>CUT_ABOVE 的画面过多已被居中裁成原速，
        // 剩下来的问题只有"画面不够长"（<0.8 只能放慢，30fps 下越慢重复帧越多，肉眼越顿）
        // 和"被加速得过头"（>CUT_ABOVE 之外的连续加速段虽然不断档，但太快也会显得赶）
        let slow = v.iter().filter(|x| **x < 0.8).count();
        let fast = v.iter().filter(|x| **x > CUT_ABOVE).count();
        (min, p50, max, slow, fast)
    }

    /// 把逐块映射写成 TSV，供人工核验画面切点
    pub fn to_tsv(&self, asr: &[Segment], dubbed: &[Segment]) -> String {
        let mut s = String::from("idx\tsrc_start\tsrc_end\tsrc_len\tdst_start\tdst_end\tdst_len\tspeed\n");
        for (i, b) in self.blocks.iter().enumerate() {
            s.push_str(&format!(
                "{}\t{:.3}\t{:.3}\t{:.3}\t{:.3}\t{:.3}\t{:.3}\t{:.4}\n",
                i,
                b.src_start,
                b.src_end,
                b.src_len(),
                b.dst_start,
                b.dst_end,
                b.dst_len(),
                b.speed()
            ));
        }
        s.push_str("\n# 原片字幕段\nidx\tstart\tend\ttext\n");
        for (i, g) in asr.iter().enumerate() {
            s.push_str(&format!("{}\t{:.3}\t{:.3}\t{}\n", i, g.start, g.end, g.text.replace('\t', " ")));
        }
        s.push_str("\n# 配音句\nidx\tstart\tend\ttext\n");
        for (i, g) in dubbed.iter().enumerate() {
            s.push_str(&format!("{}\t{:.3}\t{:.3}\t{}\n", i, g.start, g.end, g.text.replace('\t', " ")));
        }
        s
    }
}

// ---------------------------------------------------------------- 原版直通路径（二创去重）

/// 片段表里的一段：源区间 `[sta, end]`，`target` = 该段在成片里要占的时长。
/// `target = None` 表示这段不配音（保留原声的对白 / 纯画面留白），按原速 1:1 播放。
#[derive(Debug, Clone, Copy)]
pub struct Piece {
    pub sta: f64,
    pub end: f64,
    pub target: Option<f64>,
}

/// 原版 `ExportJianYing.CalculateSubSegments` 的三档落点，返回 `(src_start, src_end, target)`：
///   * `0.8 ≤ rawSpeed ≤ 1.2` → 原区间直接变速到 target（rawSpeed = 源长 / target）
///   * `rawSpeed > 1.2`（画面过多）→ 速度锁 1.0，从源区间居中裁到 target
///   * `rawSpeed < 0.8`（画面不够）→ 先把源区间尾部延到下一片段开口前 0.1s（借停顿），
///     重算后仍 >1.2 则居中裁，否则按新比例放慢
pub fn plan_piece(p: &Piece, next_sta: Option<f64>) -> Option<(f64, f64, f64)> {
    let dur = p.end - p.sta;
    if dur <= 0.05 {
        return None;
    }
    let Some(target) = p.target else {
        // 不配音的片段：原速 1:1（原版 CalculateSubSegments 第一分支）
        return Some((p.sta, p.end, dur));
    };
    let target = target.max(0.2);
    let raw = dur / target;
    if (0.8..=1.2).contains(&raw) {
        return Some((p.sta, p.end, target));
    }
    if raw > 1.2 {
        let a = p.sta + (dur - target) / 2.0;
        return Some((a, a + target, target));
    }
    let mut e = p.end;
    if let Some(ns) = next_sta {
        if ns > p.end + 0.001 {
            let cand = ns - 0.1;
            if cand > p.end {
                e = cand;
            }
        }
    }
    let new_src = e - p.sta;
    let ratio = new_src / target;
    if ratio > 1.2 {
        let a = p.sta + (new_src - target) / 2.0;
        Some((a, a + target, target))
    } else {
        Some((p.sta, e, target))
    }
}

/// 原版直通时间轴：按片段表（原版 `PipeiListModel`）逐段算三档落点，首尾相接排进成片时间轴。
///
/// 与 [`build`] 的差别：这里不做「配音句 ↔ 字幕段」的对齐猜测——片段表本身就把画面、原文、
/// 配音一一对应好了（原版数据模型就是 1:1），所以每个片段的画面区间是确定的。
pub fn build_pieces(pieces: &[Piece], src_dur: f64) -> Option<Timeline> {
    if pieces.len() < 2 || src_dur <= 0.1 {
        return None;
    }
    let mut blocks: Vec<Block> = Vec::with_capacity(pieces.len());
    let mut cur = 0.0f64;
    for (i, p) in pieces.iter().enumerate() {
        let next_sta = pieces.get(i + 1).map(|n| n.sta);
        let Some((s0, s1, t)) = plan_piece(p, next_sta) else { continue };
        let s0 = s0.clamp(0.0, (src_dur - 0.05).max(0.0));
        let s1 = s1.min(src_dur);
        if s1 - s0 < 0.05 || t <= 0.05 {
            continue;
        }
        blocks.push(Block { src_start: s0, src_end: s1, dst_start: cur, dst_end: cur + t });
        cur += t;
    }
    if blocks.len() < 2 {
        return None;
    }
    let picked = if blocks.len() > MAX_BLOCKS { cluster(&blocks, MAX_BLOCKS) } else { blocks };
    let dst_total = picked.last()?.dst_end;
    // 下限 1/1.2：三档里最快只到 1.2 倍（再快已经居中裁掉，不会靠压帧硬凑）；
    // 上限 3.0 对应最慢 1/3 倍（<0.8 的放慢档，原版也不再往下走了）
    let expr = setpts_expr(&picked, dst_total, src_dur, 1.0 / 1.2, 3.0);
    let src_sum: f64 = picked.iter().map(|b| b.src_len()).sum();
    let dst_sum: f64 = picked.iter().map(|b| b.dst_len()).sum();
    let avg = if dst_sum > 1e-6 { src_sum / dst_sum } else { 1.0 };
    Some(Timeline { expr, blocks: picked, avg })
}

/// 对齐 + 原版三档 + 生成表达式的一步到位版本，供 task.rs 直接调用。
///
/// 刻意**不做**这两件事，之前试过、效果反而更差：
///   * `trim_gaps`：把原片停顿从画面里剔掉，会让可用画面变少，逼出大量定格补足（实测 18/28 块）
///   * `smooth`：强行合并极端块会把逐句跟踪抹平，且合并后仍可能越界
///
/// 原版是靠「居中裁」消化画面过多，靠「借间隙」消化画面不足，这里照它来。
pub fn build(asr: &[Segment], dubbed: &[Segment], src_dur: f64) -> Option<Timeline> {
    let blocks = align(asr, dubbed, src_dur);
    if blocks.len() < 2 {
        return None;
    }
    // 原版三档：>1.2 居中裁到原速，其余按比例变速
    let planned = plan_blocks(&blocks, src_dur);
    // 块数超过 ffmpeg 表达式上限时再聚一层（209 句这种长片会走到这里）
    let picked = if planned.len() > MAX_BLOCKS {
        cluster(&planned, MAX_BLOCKS)
    } else {
        planned
    };
    let dst_total = picked.last()?.dst_end;
    // 变速比已在 plan_blocks 里按档位处理过，这里的夹取必须与它同口径：
    // 上限 1.0/CUT_ABOVE 对应"最快 CUT_ABOVE 倍"（再快就该裁画面，而不是把帧压死），
    // 否则 plan 放行的 1.2~1.5 倍会被表达式重新夹回 1.2，段尾填不满、fps 只能重复帧，
    // 又把连续加速变回一顿一顿。慢放一侧给 3 倍兜底，再慢原版也没有。
    let expr = setpts_expr(&picked, dst_total, src_dur, 1.0 / CUT_ABOVE, 3.0);
    let src_sum: f64 = picked.iter().map(|b| b.src_len()).sum();
    let dst_sum: f64 = picked.iter().map(|b| b.dst_len()).sum();
    let avg = if dst_sum > 1e-6 { src_sum / dst_sum } else { 1.0 };
    Some(Timeline { expr, blocks: picked, avg })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seg(a: f64, b: f64, t: &str) -> Segment {
        Segment { start: a, end: b, text: t.to_string() }
    }

    /// 分段线性映射的数值验证：段内斜率 = 目标时长/源时长，且段首落点 = 累计目标时长
    #[test]
    fn piecewise_map_is_continuous() {
        let blocks = vec![
            Block { src_start: 0.0, src_end: 10.0, dst_start: 0.0, dst_end: 8.0 },
            Block { src_start: 10.0, src_end: 20.0, dst_start: 8.0, dst_end: 20.0 },
        ];
        // 用表达式同样的公式手算
        let f = |t: f64| -> f64 {
            let mut v = t;
            for b in &blocks {
                let r = b.dst_len() / b.src_len();
                let c = (t - b.src_start).clamp(0.0, b.src_len());
                v += (r - 1.0) * c;
            }
            v
        };
        assert!((f(0.0) - 0.0).abs() < 1e-9);
        assert!((f(10.0) - 8.0).abs() < 1e-9, "段首接缝必须落在 8.0，实际 {}", f(10.0));
        assert!((f(20.0) - 20.0).abs() < 1e-9);
        assert!((f(5.0) - 4.0).abs() < 1e-9, "前半段 0.8 倍速");
        assert!((f(15.0) - 14.0).abs() < 1e-9, "后半段 1.2 倍速");
    }

    /// 块之间的原片停顿必须由本块的判断区间吃掉，不能落到 else 分支
    /// （落到 else 会把 PTS 跳到片尾，造成回退，fps 只能缓冲重排，画面整体错位）
    #[test]
    fn expr_covers_gap_between_blocks() {
        let blocks = vec![
            Block { src_start: 0.0, src_end: 2.0, dst_start: 0.0, dst_end: 1.8 },
            Block { src_start: 3.0, src_end: 5.0, dst_start: 1.8, dst_end: 3.6 },
        ];
        let e = setpts_expr(&blocks, 3.6, 5.0, 0.833, 3.0);
        assert!(e.contains("between(T,0.000,3.000)"), "首块右端应延伸到下一块起点，实际: {e}");
    }

    #[test]
    fn align_covers_whole_clip() {
        let asr = vec![seg(0.0, 2.0, "第一句话"), seg(2.0, 4.0, "第二句话"), seg(4.0, 6.0, "第三句话")];
        let dubbed = vec![seg(0.0, 1.5, "第一句话"), seg(1.5, 3.5, "第二句话"), seg(3.5, 5.0, "第三句话")];
        let b = align(&asr, &dubbed, 6.0);
        assert!(!b.is_empty());
        assert!((b.first().unwrap().src_start - 0.0).abs() < 1e-9);
        assert!((b.last().unwrap().src_end - 6.0).abs() < 1e-9);
        assert!((b.last().unwrap().dst_end - 5.0).abs() < 1e-9);
        // 首尾相接，无空洞无重叠
        for i in 1..b.len() {
            assert!((b[i].src_start - b[i - 1].src_end).abs() < 1e-6);
            assert!((b[i].dst_start - b[i - 1].dst_end).abs() < 1e-6);
        }
    }

    /// 板块内的无人声空档必须被剔掉，否则短句要吃下一大段空画面（6 倍速的元凶）
    #[test]
    fn trim_gaps_drops_silence() {
        let asr = vec![seg(0.0, 2.0, "第一句话"), seg(4.0, 6.0, "第二句话")];
        let dubbed = vec![seg(0.0, 1.0, "第一句话"), seg(1.0, 1.5, "第二句话")];
        let blocks = align(&asr, &dubbed, 6.0);
        let t = trim_gaps(&blocks, &asr);
        for b in &t {
            let silence = (b.src_end.min(4.0) - b.src_start.max(2.0)).max(0.0);
            assert!(silence < 0.6, "块 {:.2}-{:.2} 仍含 {:.2}s 空档", b.src_start, b.src_end, silence);
        }
    }

    /// 一段一句时按段配对：源区间连续覆盖（段尾吃掉停顿），成片区间首尾相接
    #[test]
    fn align_one_to_one_uses_segment_bounds() {
        let asr = vec![
            Segment { start: 0.0, end: 2.0, text: "一".into() },
            Segment { start: 2.5, end: 4.0, text: "二".into() },
            Segment { start: 4.2, end: 6.0, text: "三".into() },
        ];
        let dubbed = vec![
            Segment { start: 0.0, end: 1.5, text: "x".into() },
            Segment { start: 2.0, end: 3.2, text: "y".into() },
            Segment { start: 3.7, end: 5.4, text: "z".into() },
        ];
        let b = align(&asr, &dubbed, 6.0);
        assert_eq!(b.len(), 3);
        assert!((b[0].src_start - 0.0).abs() < 1e-6, "首块从片头起");
        // 段尾借到下一句开口，把原片停顿吃进本段，否则句末画面会硬跳
        assert!((b[0].src_end - 2.5).abs() < 1e-6, "首块尾应吃到第二段开口 2.5，实际 {}", b[0].src_end);
        assert!((b[1].src_end - 4.2).abs() < 1e-6, "次块尾应吃到第三段开口 4.2，实际 {}", b[1].src_end);
        assert!((b[2].src_end - 6.0).abs() < 1e-6);
        for i in 1..b.len() {
            assert!((b[i].src_start - b[i - 1].src_end).abs() < 1e-6, "源区间必须首尾相接，否则跳帧");
            assert!((b[i].dst_start - b[i - 1].dst_end).abs() < 1e-6, "成片区间必须连续，否则会定格");
        }
    }

    /// 原版三档：画面明显过多（rawSpeed>1.2）必须居中裁到原速，不能数倍速划过
    #[test]
    fn plan_blocks_trims_oversupply() {
        let blocks = vec![
            Block { src_start: 0.0, src_end: 3.2, dst_start: 0.0, dst_end: 0.5 },
            Block { src_start: 3.2, src_end: 5.2, dst_start: 0.5, dst_end: 2.5 },
        ];
        let p = plan_blocks(&blocks, 10.0);
        assert!((p[0].src_len() - 0.5).abs() < 1e-6, "过量画面应收敛到配音长度，实际 {}", p[0].src_len());
        assert!((p[0].speed() - 1.0).abs() < 1e-6, "裁完必须是原速");
        assert!((p[1].src_len() - 2.0).abs() < 1e-6, "1.0 倍速的块不该被动");
    }

    /// 原版三档：0.8~1.2 直接变速、>1.2 居中裁、<0.8 借下一段开口前的停顿
    #[test]
    fn plan_piece_three_tiers() {
        // 1) 段长 3.0s，配音 2.8s → raw=1.071 直接变速
        let p = Piece { sta: 10.0, end: 13.0, target: Some(2.8) };
        let (a, b, t) = plan_piece(&p, Some(13.0)).unwrap();
        assert!((a - 10.0).abs() < 1e-9 && (b - 13.0).abs() < 1e-9 && (t - 2.8).abs() < 1e-9);
        // 2) 段长 4.0s，配音 2.0s → raw=2.0 >1.2 → 居中裁到 2.0s，速度锁 1.0
        let p = Piece { sta: 10.0, end: 14.0, target: Some(2.0) };
        let (a, b, t) = plan_piece(&p, Some(14.0)).unwrap();
        assert!((a - 11.0).abs() < 1e-9 && (b - a - 2.0).abs() < 1e-9);
        assert!((t - 2.0).abs() < 1e-9, "居中裁后时长 = 配音时长，构图中心不丢");
        // 3) 段长 2.0s，配音 3.0s → raw=0.667<0.8，下一段在 2.6 开口 → 借到 2.5 → 2.5/3.0=0.833
        let p = Piece { sta: 10.0, end: 12.0, target: Some(3.0) };
        let (a, b, t) = plan_piece(&p, Some(12.6)).unwrap();
        assert!((a - 10.0).abs() < 1e-9);
        assert!((b - 12.5).abs() < 1e-9, "应借到下一段开口前 0.1s，实际尾 {b}");
        assert!((t - 3.0).abs() < 1e-9);
        // 4) 没得借（下一段紧贴）→ 只能放慢，区间不变
        let p = Piece { sta: 10.0, end: 12.0, target: Some(3.0) };
        let (a, b, _t) = plan_piece(&p, Some(12.0)).unwrap();
        assert!((a - 10.0).abs() < 1e-9 && (b - 12.0).abs() < 1e-9);
        // 5) 不配音的片段原速 1:1
        let p = Piece { sta: 20.0, end: 22.2, target: None };
        let (a, b, t) = plan_piece(&p, Some(22.2)).unwrap();
        assert!((a - 20.0).abs() < 1e-9 && (b - 22.2).abs() < 1e-9 && (t - 2.2).abs() < 1e-9);
    }

    /// 片段表连续铺满时：成片区间首尾相接，源区间首尾相接（不跳帧），总长 = Σ 目标时长
    #[test]
    fn build_pieces_is_continuous_and_sums_targets() {
        let pieces = vec![
            Piece { sta: 0.0, end: 4.0, target: Some(3.6) },
            Piece { sta: 4.0, end: 6.0, target: None },
            Piece { sta: 6.0, end: 10.0, target: Some(3.2) },
        ];
        let t = build_pieces(&pieces, 12.0).unwrap();
        assert_eq!(t.blocks.len(), 3);
        assert!((t.blocks[0].dst_start - 0.0).abs() < 1e-9);
        for i in 1..t.blocks.len() {
            assert!((t.blocks[i].dst_start - t.blocks[i - 1].dst_end).abs() < 1e-9, "成片区间必须连续");
            // 居中裁的块会往前收一点（丢掉源区间头尾各一小截），但绝不能往回退到播过的画面
            assert!(t.blocks[i].src_start >= t.blocks[i - 1].src_end - 1e-6, "源区间只能前进不能回退");
        }
        let total: f64 = t.blocks.iter().map(|b| b.dst_len()).sum();
        assert!((total - (3.6 + 2.0 + 3.2)).abs() < 1e-9, "成片总长 = Σ 目标时长，实际 {total}");
    }

    #[test]
    fn cluster_respects_limit() {        let mut v = Vec::new();
        let mut s = 0.0;
        let mut d = 0.0;
        for i in 0..209 {
            let sl = 2.0 + (i % 7) as f64 * 0.1;
            let dl = sl / (1.0 + (i % 5) as f64 * 0.05);
            v.push(Block { src_start: s, src_end: s + sl, dst_start: d, dst_end: d + dl });
            s += sl;
            d += dl;
        }
        let c = cluster(&v, MAX_BLOCKS);
        assert!(c.len() <= MAX_BLOCKS);
        assert!((c.first().unwrap().src_start - 0.0).abs() < 1e-9);
        assert!((c.last().unwrap().src_end - s).abs() < 1e-6);
        assert!((c.last().unwrap().dst_end - d).abs() < 1e-6);
    }
}
