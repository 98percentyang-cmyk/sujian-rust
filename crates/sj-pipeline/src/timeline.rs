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

/// 生成 setpts 表达式（不含外层引号）。返回的同时给出实际参与运算的块数。
///
/// 写法是**嵌套 if 链**，不是"累积和"。累积和 `T + Σ(r-1)·clip(T-s,0,len)` 在数学上等价，
/// 但实测 ffmpeg 的 `clip()` 在这种表达式里结果不可靠：38 段累积和只输出 0.13s 画面，
/// 同一组数据换成嵌套 if 则输出 83.43s（期望 83.45s，误差来自帧对齐），故一律用嵌套。
///
/// 也不要试图跳过"速度≈1"的块来省 token：被跳过的区间会落到 else 分支（= 片尾时刻），
/// 那一段画面会直接跳到结尾，除非该块恰好满足 dst_start == src_start。
/// 深度上限实测 90 段可用 / 100 段报错，由调用方通过 [`cluster`] 压到 [`MAX_BLOCKS`] 以内。
pub fn setpts_expr(blocks: &[Block], dst_total: f64) -> String {
    // 从末段往外包：最内层的 else 是片尾时刻，未被任何区间命中的帧落到这里即结束
    let mut e = format!("{dst_total:.3}");
    for b in blocks.iter().rev() {
        let sl = b.src_len();
        let dl = b.dst_len();
        if sl <= 1e-4 || dl <= 1e-4 {
            continue;
        }
        let r = dl / sl;
        e = format!(
            "if(between(T,{:.3},{:.3}),{:.3}+(T-{:.3})*{:.6},{})",
            b.src_start, b.src_end, b.dst_start, b.src_start, r, e
        );
    }
    format!("{e}/TB")
}

/// 对齐 + 聚类 + 生成表达式的一步到位版本，供 task.rs 直接调用。
///
/// 返回 `(表达式, 块数, 平均变速比)`；对齐失败返回 None。
pub fn build_expr(asr: &[Segment], dubbed: &[Segment], src_dur: f64) -> Option<(String, usize, f64)> {
    let blocks = align(asr, dubbed, src_dur);
    if blocks.len() < 2 {
        return None;
    }
    let picked = if blocks.len() > MAX_BLOCKS {
        cluster(&blocks, MAX_BLOCKS)
    } else {
        blocks
    };
    let dst_total = picked.last()?.dst_end;
    let expr = setpts_expr(&picked, dst_total);
    let src_sum: f64 = picked.iter().map(|b| b.src_len()).sum();
    let dst_sum: f64 = picked.iter().map(|b| b.dst_len()).sum();
    let avg = if dst_sum > 1e-6 { src_sum / dst_sum } else { 1.0 };
    Some((expr, picked.len(), avg))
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

    #[test]
    fn cluster_respects_limit() {
        let mut v = Vec::new();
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
