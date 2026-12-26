// 速剪Rust 前端 —— 与原版 1:1 的页面与交互
'use strict';

const $ = (s, r = document) => r.querySelector(s);
const $$ = (s, r = document) => Array.from(r.querySelectorAll(s));

const ICONS = {
  home: '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8"><path d="M3 10.5 12 3l9 7.5"/><path d="M5.5 9.5V21h13V9.5"/></svg>',
  duanju: '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7"><rect x="2.5" y="3.5" width="14" height="17" rx="2"/><path d="M16.5 10l5 2.6-5 2.6z" fill="currentColor" stroke="none"/></svg>',
  yingshi: '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7"><rect x="2.5" y="4.5" width="19" height="13" rx="2"/><path d="M8 20.5h8"/></svg>',
  jianying: '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7"><rect x="7" y="2.5" width="10" height="19" rx="2"/></svg>',
  zhichu: '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7"><path d="M12 3.5v13"/><path d="M7 9l5-5.5L17 9"/><path d="M4.5 20.5h15"/></svg>',
  batch: '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7"><rect x="2.5" y="3.5" width="11" height="17" rx="2"/><rect x="14.5" y="7.5" width="7" height="13" rx="1.5"/></svg>',
  batchplay: '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7"><rect x="2.5" y="3.5" width="11" height="17" rx="2"/><path d="M13.5 10.5 21 13.8l-7.5 3.3z" fill="currentColor" stroke="none"/></svg>',
  tool: '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7"><path d="M14.5 3.5l6 6-3 3-6-6z"/><path d="M11.5 9.5 4 17v3h3l7.5-7.5"/></svg>',
  ai: '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.6"><circle cx="12" cy="12" r="3.2"/><path d="M12 3v3M12 18v3M3 12h3M18 12h3M5.5 5.5l2.1 2.1M16.4 16.4l2.1 2.1M18.5 5.5l-2.1 2.1M7.6 16.4l-2.1 2.1"/></svg>',
  voice: '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7"><rect x="9" y="2.5" width="6" height="11" rx="3"/><path d="M5.5 11a6.5 6.5 0 0 0 13 0"/><path d="M12 17.5V21"/></svg>',
  export: '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7"><path d="M12 3.5v11"/><path d="M8 10.5l4 4 4-4"/><path d="M4.5 20.5h15"/></svg>',
  sub: '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7"><rect x="2.5" y="5" width="19" height="14" rx="2"/><path d="M7 14h4M13.5 14h3.5"/></svg>',
  queue: '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7"><rect x="2.5" y="4" width="19" height="5" rx="1.5"/><rect x="2.5" y="11.5" width="19" height="5" rx="1.5"/><path d="M2.5 19h12"/></svg>'
};

const PAGES = [
  { id: 'home', title: '首页', icon: 'home' },
  { id: 'products', title: '作品列表', icon: 'batch' },
  { id: 'queue', title: '任务队列', icon: 'queue' },
  { group: '内容创作' },
  { id: 'duanju', title: '短剧解说', icon: 'duanju', profile: 'duanju', kind: 'single' },
  { id: 'yingshi', title: '影视解说', icon: 'yingshi', profile: 'yingshi', kind: 'single' },
  { id: 'quchong_jianying', title: '二创去重 · 剪映版', icon: 'jianying', profile: 'quchong_jianying', kind: 'single' },
  { id: 'quchong_zhichu', title: '二创去重 · 直出版', icon: 'zhichu', profile: 'quchong_zhichu', kind: 'single' },
  { group: '永久会员专区' },
  { id: 'batch_jianying', title: '批量二创去重 [剪映版]', icon: 'batch', profile: 'batch_jianying', kind: 'batch' },
  { id: 'batch_zhichu', title: '批量二创去重 [直出版]', icon: 'batch', profile: 'batch_zhichu', kind: 'batch' },
  { id: 'batch_duanju', title: '批量生成短剧解说', icon: 'batchplay', profile: 'batch_duanju', kind: 'batch' },
  { id: 'wuli', title: '物理去重', icon: 'zhichu' },
  { id: 'heikeji', title: '黑科技去重', icon: 'duanju' },
  { group: '工具' },
  { id: 'tools', title: '常用工具', icon: 'tool' },
  { group: '系统设置' },
  { id: 'aimodel', title: 'AI模型配置', icon: 'ai' },
  { id: 'voice', title: '配音管理', icon: 'voice' },
  { id: 'jianyingcfg', title: '导出剪映配置', icon: 'export' },
  { id: 'zimu', title: '字幕提取配置', icon: 'sub' }
];

const S = {
  settings: null,
  voices: [],
  edgeVoices: [],
  aliyunVoices: [],
  tencentVoices: [],
  cloneVoices: [],
  cloudCloneVoices: [],
  jobs: [],
  files: [],
  current: 'home',
  machine: ''
};

// ------------------------------------------------------------------ 基础
function toast(msg, type = '') {
  const d = document.createElement('div');
  d.className = 'toast ' + type;
  d.textContent = msg;
  $('#toasts').appendChild(d);
  setTimeout(() => d.remove(), type === 'err' ? 5200 : 2600);
}

async function api(path, body) {
  const opt = body === undefined ? {} : {
    method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify(body)
  };
  try {
    const r = await fetch(path, opt);
    return await r.json().catch(() => ({ ok: false, error: '返回不是 JSON' }));
  } catch (e) {
    return { ok: false, error: '请求失败：' + ((e && e.message) || e) };
  }
}

function esc(s) {
  return String(s == null ? '' : s).replace(/[&<>"']/g, c => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' }[c]));
}

// 检查/单选/滑块小部件
function chk(id, label, on, onChange) {
  return `<label class="chk"><input type="checkbox" id="${id}" ${on ? 'checked' : ''} onchange="${onChange}"><span class="box"></span>${label}</label>`;
}
function rad(name, val, label, cur, onchange) {
  return `<label class="rad"><input type="radio" name="${name}" value="${val}" ${cur === val ? 'checked' : ''} onchange="${onchange}"><span class="dot"></span>${label}</label>`;
}
// 胶囊单选（原版「压缩剧情」「是否开启思考模式」这类绿色 chips）
function pill(name, val, label, cur, onclick) {
  return `<label class="pill ${cur === val ? 'on' : ''}" onclick="${onclick}"><input type="radio" name="${name}" value="${val}" ${cur === val ? 'checked' : ''}>${label}</label>`;
}
function slider(id, min, max, step, val, oninput, fmt = 'v => v.toFixed(2)') {
  return `<input type="range" class="slider" id="${id}" min="${min}" max="${max}" step="${step}" value="${val}"
    oninput="document.getElementById('${id}_v').textContent=(${fmt})(parseFloat(this.value)); ${oninput}">
    <span class="slider-val" id="${id}_v">${(eval(fmt))(val)}</span>`;
}

// ------------------------------------------------------------------ 侧栏与路由
function renderNav() {
  const nav = $('#nav');
  nav.innerHTML = PAGES.map(p => {
    if (p.group) return `<div class="group-title">${p.group}</div>`;
    return `<div class="nav-item ${p.id === S.current ? 'active' : ''}" data-id="${p.id}">
      <span class="ico" style="width:16px;height:16px">${ICONS[p.icon] || ''}</span>
      <span class="nav-label">${p.title}</span></div>`;
  }).join('');
  $$('.nav-item', nav).forEach(it => it.onclick = () => go(it.dataset.id));
}

function go(id) {
  if (!PAGES.find(x => x.id === id)) id = 'home';
  S.current = id;
  if (location.hash.slice(1) !== id) location.hash = id;
  const p = PAGES.find(x => x.id === id) || PAGES[0];
  $('#pageTitle').textContent = p.title;
  $('#noticeBar').style.display = id === 'home' ? 'flex' : 'none';
  renderNav();
  const v = $('#view');
  v.classList.toggle('tight', false);
  v.scrollTop = 0;
  if (id === 'home') renderHome();
  else if (id === 'products') renderProducts();
  else if (id === 'wuli') renderWuli();
  else if (id === 'heikeji') renderHeikeji();
  else if (id === 'queue') renderQueue();
  else if (id === 'duanju') renderDuanju();
  else if (id === 'yingshi') renderYingshi();
  else if (p.profile === 'batch_duanju') renderBatchDuanju();
  else if (p.profile) renderCreate(p);
  else if (id === 'tools') renderTools();
  else if (id === 'aimodel') renderAiModel();
  else if (id === 'voice') renderVoice();
  else if (id === 'jianyingcfg') renderJianyingCfg();
  else if (id === 'zimu') renderZimu();
}

// ------------------------------------------------------------------ 首页
function renderHome() {
  const s = S.settings;
  const t = s.task;
  $('#view').innerHTML = `
  <div class="banner">
    <span class="t">新手必看，软件配置教程</span>
    <span class="go" onclick="showGuide()">点击查看 ›</span>
  </div>

  <div class="card activate-card">
    <div class="line"><span class="lbl">电脑编号</span><span class="machine-id">${esc(S.machine)}</span></div>
    <div class="line">
      <span class="lbl">授权</span>
      <span class="hint">本版已彻底移除授权校验，无卡密、无解绑、无联网验证。</span>
    </div>
    <div class="line">
      <span class="lbl">接口地址</span>
      <input class="input" id="apiBase" placeholder="https://api.openlux.ai/v1（OpenAI 兼容中转，填到 /v1 为止）" value="${esc(s.api_base)}">
    </div>
    <div class="line">
      <span class="lbl">算力AIKey</span>
      <input class="input" id="apiKey" type="password" placeholder="sk-...（填中转站给你的 Key）" value="${esc(s.api_key)}">
      <button class="btn ghost" onclick="toggleKey()">显示</button>
      <button class="btn ghost" onclick="saveApiKey()">保存</button>
      <button class="btn primary" onclick="testAiConn()">测试连接</button>
      <span class="link" onclick="showApiHelp()">算力平台网站 ↗</span>
    </div>
    <div class="line" id="aiTestLine" style="display:none">
      <span class="lbl">连通性</span>
      <span class="hint" id="aiTestOut"></span>
    </div>
  </div>

  <div class="sec-head"><h2>常用功能</h2><span class="sub">选择功能开始创作</span></div>

  <div class="fn-grid">
    ${fnCard('短剧解说', '适合全平台', 'green', '导入一部短剧原片即可自动生成解说文案并匹配对应的画面。', [
      { t: '单个创作', cls: 'primary', go: 'duanju' },
      { t: '批量创作', cls: 'ghost', go: 'batch_duanju' }])}
    ${fnCard('二创去重（剪映版）', '适合百家平台', 'blue', '导入你要处理的爆款视频进行解说二创，自动修改解说文案配音后自动导出到剪映草稿。', [
      { t: '单个创作', cls: 'primary', go: 'quchong_jianying' },
      { t: '批量创作', cls: 'ghost', go: 'batch_jianying' }])}
    ${fnCard('二创去重（直出版）', '适合百家平台', 'blue', '导入你要处理的爆款视频进行解说二创，自动修改解说文案配音后，自动修改标题生成封面，并导出到你指定的目录。', [
      { t: '单个创作', cls: 'primary', go: 'quchong_zhichu' },
      { t: '批量创作', cls: 'ghost', go: 'batch_zhichu' }])}
    ${fnCard('影视解说', '适合全平台', 'green', '导入一部电影、电视剧或综艺的原片，软件会自动解析视频，然后根据你的要求和提示词，生成对应的解说文案。', [
      { t: '立即创作', cls: 'primary', go: 'yingshi' }])}
    ${fnCard('小工具中心', '常用工具', 'gray', '常用的一些小功能，比如下载无水印视频、批量提取文案等。', [
      { t: '进入工具中心', cls: 'primary', go: 'tools' }])}
  </div>

  <div class="sec-head"><h2>任务队列</h2><span class="sub" id="jobCount"></span></div>
  <div id="jobList"></div>
  `;
  renderJobs();
}

function fnCard(title, tag, tagCls, desc, btns) {
  return `<div class="fn-card">
    <div class="top"><h3>${title}</h3><span class="tag ${tagCls}">${tag}</span></div>
    <p>${desc}</p>
    <div class="fn-actions">${btns.map(b => `<button class="btn ${b.cls} sm" onclick="go('${b.go}')">${b.t}</button>`).join('')}</div>
  </div>`;
}

// ------------------------------------------------------------------ 作品列表（原版 ProductListPage / CreateProductPage）
// 一个作品 = 任务目录下一个子目录（内含 config.txt），卡片显示 目录名/分类/创建时间
const PROD_TYPES = [
  { code: 'dianying', name: '电影', desc: '电影原片生成原创解说' },
  { code: 'duanju', name: '短剧/漫剧', desc: '短剧/漫剧生成原创解说' },
  { code: 'dianshiju', name: '电视剧', desc: '电视剧单集原片生成原创解说' },
  { code: 'jilupian', name: '记录片', desc: '记录片/综艺等视频生成原创解说' },
  { code: 'wusheng', name: '无声视频', desc: '拍摄素材无声视频自动生成解说视频' },
  { code: 'gaixie', name: '一键改写', desc: '对搬运视频素材进行改写去重' }
];
let prodState = { items: [], dir: '', keyword: '', batch: false, sel: new Set() };
let prodForm = { video: '' };

function renderProducts() {
  $('#view').innerHTML = `
  <div class="card" style="padding:12px 16px">
    <div class="row" style="gap:10px;align-items:center;flex-wrap:wrap">
      <input class="input" id="prodSearch" style="max-width:260px" placeholder="搜索作品名称"
        value="${esc(prodState.keyword)}" oninput="prodState.keyword=this.value;renderProdGrid()">
      <button class="btn ghost sm" onclick="loadProducts()">刷新</button>
      <button class="btn ghost sm" onclick="toggleProdBatch()">${prodState.batch ? '退出批量' : '批量管理'}</button>
      <button class="btn red sm" id="prodDelBtn" style="display:${prodState.batch ? '' : 'none'}" onclick="confirmProdDelete()">删除</button>
      <span class="hint" id="prodSelAll" style="display:${prodState.batch ? '' : 'none'}">
        <span class="link" onclick="prodSelectAll()">全选</span></span>
      <span class="hint" id="prodDir">${esc(prodState.dir)}</span>
    </div>
  </div>
  <div class="prod-grid" id="prodGrid" style="margin-top:14px"></div>`;
  renderProdGrid();
  loadProducts();
}

async function loadProducts() {
  const r = await api('/api/products');
  if (!r.ok) { toast(r.error || '读取作品列表失败', 'err'); return; }
  prodState.items = r.items || [];
  prodState.dir = r.dir ? `任务目录：${r.dir}` : '';
  renderProdGrid();
}

function prodBtnTxt() {
  const n = prodState.sel.size;
  return n ? `删除  (${n})` : '删除';
}

function renderProdGrid() {
  const g = $('#prodGrid');
  if (!g) return;
  const kw = (prodState.keyword || '').trim().toLowerCase();
  const items = prodState.items.filter(it => !kw || String(it.name || '').toLowerCase().includes(kw));
  const add = `<div class="prod-card prod-add" onclick="showCreateProduct()">
      <div class="plus">＋</div><div>创建新项目</div></div>`;
  g.innerHTML = add + items.map(it => {
    const sel = prodState.sel.has(it.name);
    const enc = encodeURIComponent(it.name);
    const vid = String(it.video_path || '').split(/[\\/]/).pop();
    return `<div class="prod-card ${sel ? 'sel' : ''}" onclick="onProdCardClick(decodeURIComponent('${enc}'))">
      ${prodState.batch ? `<label class="chk cbox" onclick="event.stopPropagation()">
        <input type="checkbox" ${sel ? 'checked' : ''} onchange="toggleProdSel(decodeURIComponent('${enc}'), this.checked)">
        <span class="box"></span></label>` : ''}
      <div class="pn">${esc(it.name)}</div>
      <div class="meta">分类：${esc(it.category || '其他')}<br>
        创建：${esc(it.created || '—')}<br>
        视频：${esc(vid || '—')}</div>
    </div>`;
  }).join('');
  const d = $('#prodDir');
  if (d) d.textContent = prodState.dir;
  const btn = $('#prodDelBtn');
  if (btn) btn.textContent = prodBtnTxt();
}

function onProdCardClick(name) {
  // 原版卡片点击只抛 ProjectCardClicked 事件，主窗口并未订阅（点卡片无动作），这里保持一致
  if (prodState.batch) toggleProdSel(name, !prodState.sel.has(name));
}

function toggleProdSel(name, on) {
  if (on) prodState.sel.add(name); else prodState.sel.delete(name);
  renderProdGrid();
}

function toggleProdBatch() {
  prodState.batch = !prodState.batch;
  prodState.sel.clear();
  renderProducts();
}

function prodSelectAll() {
  const kw = (prodState.keyword || '').trim().toLowerCase();
  const shown = prodState.items.filter(it => !kw || String(it.name || '').toLowerCase().includes(kw));
  if (prodState.sel.size >= shown.length) prodState.sel.clear();
  else shown.forEach(it => prodState.sel.add(it.name));
  renderProdGrid();
}

function confirmProdDelete() {
  const n = prodState.sel.size;
  if (!n) { toast('请先选择要删除的项目', 'err'); return; }
  showModal('删除确认', `<div class="hint" style="line-height:1.9;color:#d0d0d0">
      确定要删除选中的 ${n} 个项目吗？<br>删除后将无法恢复！</div>`, [
    { t: '取消', cls: 'ghost', fn: closeModal },
    { t: '确定删除', cls: 'red', fn: doProdDelete }
  ]);
}

async function doProdDelete() {
  const names = Array.from(prodState.sel);
  closeModal();
  const r = await api('/api/product/delete', { names });
  if (!r.ok) { toast(r.error || '删除失败', 'err'); return; }
  toast(`已删除 ${r.deleted || 0} 个项目` + ((r.errors || []).length ? `，${r.errors.length} 个失败` : ''), (r.errors || []).length ? 'err' : 'ok');
  prodState.sel.clear();
  await loadProducts();
}

function showCreateProduct() {
  prodForm = { video: '' };
  showModal('创建新项目', `
    <div class="row" style="gap:10px;margin-bottom:10px;align-items:center">
      <span style="width:72px;color:#9a9a9a;font-size:13px">项目名称</span>
      <input class="input" id="prodName" style="flex:1" placeholder="项目名称">
    </div>
    <div class="row" style="gap:10px;margin-bottom:10px;align-items:center">
      <span style="width:72px;color:#9a9a9a;font-size:13px">影片文件</span>
      <input class="input" id="prodVideo" style="flex:1" readonly placeholder="选择视频文件">
      <button class="btn ghost sm" onclick="pickProdVideo()">选择文件</button>
    </div>
    <div class="row" style="gap:10px;margin-bottom:10px;align-items:center">
      <span style="width:72px;color:#9a9a9a;font-size:13px">视频类型</span>
      <select class="input" id="prodType" style="flex:1">
        ${PROD_TYPES.map(t => `<option value="${t.code}">${esc(t.name)}　${esc(t.desc)}</option>`).join('')}
      </select>
    </div>
    <div class="hint" id="prodVideoInfo">支持导入 MP4 / MOV 等常见格式；AV1、HEVC 编码会提示先转码为 H.264。</div>
  `, [
    { t: '取消', cls: 'ghost', fn: closeModal },
    { t: '创建', cls: 'primary', fn: createProduct }
  ]);
}

function pickProdVideo() {
  pickerMode = { multi: false, kind: 'video', cb: onProdVideoPicked, target: null, key: null };
  showBrowser(prevDir || '', false);
}

async function onProdVideoPicked(p) {
  prodForm.video = p;
  const inp = $('#prodVideo');
  if (inp) inp.value = p;
  const nameEl = $('#prodName');
  if (nameEl && !nameEl.value.trim()) {
    nameEl.value = String(p).split(/[\\/]/).pop().replace(/\.[^.]+$/, '');
  }
  const info = $('#prodVideoInfo');
  if (info) info.textContent = '正在校验视频文件…';
  const r = await api('/api/probe', { path: p });
  if (!r.ok) { if (info) info.textContent = `读取视频信息失败：${r.error || ''}`; return; }
  const codec = String((r.info && r.info.vcodec) || '').toLowerCase();
  if (info) info.textContent = r.brief || '';
  if (codec === 'av1' || codec === 'hevc') {
    const label = codec === 'av1' ? 'AV1' : 'HEVC';
    showModal(`${label} 编码不支持`, `<div class="hint" style="line-height:1.9;color:#d0d0d0">
        你当前视频的编码格式为[${codec}]。当前软件不支持。<br><br>
        是否需要帮你直接转码为 H.264？<br><br>
        （推荐用剪映导出为 H.264 编码，处理速度更快，转完再来导入。）</div>`, [
      { t: '不用了', cls: 'ghost', fn: closeModal },
      { t: '转码为 H.264', cls: 'primary', fn: () => prodTranscode(p) }
    ]);
  }
}

async function prodTranscode(p) {
  closeModal();
  toast('正在转码为 H.264…', 'ok');
  const dir = String(p).replace(/[\\/][^\\/]+$/, '');
  const stem = String(p).split(/[\\/]/).pop().replace(/\.[^.]+$/, '');
  const r = await api('/api/tool', { tool: 'transcode', input: p, out_dir: dir, name: `${stem}_转码H264` });
  if (!r.ok) { toast(r.error || '转码失败', 'err'); return; }
  const out = r.file;
  if (!out) { toast('转码未产出文件', 'err'); return; }
  prodForm.video = out;
  const inp = $('#prodVideo');
  if (inp) inp.value = out;
  const info = $('#prodVideoInfo');
  if (info) info.textContent = '转码完成';
  toast('转码完成，可直接创建项目', 'ok');
}

async function createProduct() {
  const name = ($('#prodName') || {}).value || '';
  const video = prodForm.video || (($('#prodVideo') || {}).value || '');
  const type = ($('#prodType') || {}).value || 'dianying';
  if (!name.trim()) { toast('请输入项目名称', 'err'); return; }
  if (!video.trim()) { toast('请至少选择一个影片文件', 'err'); return; }
  const r = await api('/api/product/create', { name: name.trim(), video_path: video, type_code: type });
  if (!r.ok) { toast(r.error || '创建项目失败', 'err'); return; }
  closeModal();
  const notes = r.notes || [];
  toast(`项目「${name.trim()}」创建成功！` + (notes.length ? `（${notes.join('；')}）` : ''), 'ok');
  prodState.keyword = '';
  renderProducts();
}

// ------------------------------------------------------------------ 物理去重 / 黑科技去重（原版 Piliang 两页）

let WULI = { cfg: null, busy: false, msg: '', results: [] };
let HEIK = { busy: false, msg: '', results: [], sameDir: true, dir: '' };

// 进入这两页时清空工具弹窗的文件列表，用独立的两份
function qcFiles() { return toolFiles; }

async function renderWuli() {
  toolFiles = [];
  const r = await api('/api/quchong/wuli/config');
  if (r.ok) WULI.cfg = r.cfg;
  else if (!WULI.cfg) WULI.cfg = {};
  drawWuli();
}

function drawWuli() {
  const c = WULI.cfg || {};
  const on = k => !!c[k];
  const num = (k, d) => (c[k] === undefined || c[k] === null ? d : c[k]);
  $('#view').innerHTML = `
  <section class="card">
    <div class="card-head" onclick="toggleCard(this)"><span class="caret">▾</span><h3>1 · 导入视频</h3>
      <span class="hint" style="margin-left:auto">逐段随机 + 全局特效，纯本地处理，不联网</span></div>
    <div class="card-body">
      <div class="row">
        <button class="btn blue" onclick="qcPickFiles()">导入视频</button>
        <button class="btn ghost" onclick="qcClearFiles()">清空列表</button>
        <span class="hint" style="margin-left:8px" id="qcCount"></span>
      </div>
      <div class="path-list" id="multiList" style="max-height:150px;overflow:auto"></div>
    </div>
  </section>

  <section class="card">
    <div class="card-head" onclick="toggleCard(this)"><span class="caret">▾</span><h3>2 · 去重参数</h3></div>
    <div class="card-body">
      <div class="row">
        ${chk('wUseBasic', '基础去重', on('use_basic_dedup'), "WULI.cfg.use_basic_dedup=this.checked")}
        <span style="margin-left:18px"></span>
        ${chk('wBFps', '帧率', on('basic_fps'), "WULI.cfg.basic_fps=this.checked")}
        ${chk('wBBitrate', '码率', on('basic_bitrate'), "WULI.cfg.basic_bitrate=this.checked")}
        ${chk('wBRes', '分辨率（低于 1080×1920 补到 1080×1920）', on('basic_resolution'), "WULI.cfg.basic_resolution=this.checked")}
      </div>
      <div class="row">
        <label class="k">帧率区间：</label>
        <input class="input" style="width:78px" type="number" step="0.1" value="${num('fps_min', 24)}" onchange="WULI.cfg.fps_min=parseFloat(this.value)||24">
        <span class="hint">~</span>
        <input class="input" style="width:78px" type="number" step="0.1" value="${num('fps_max', 30)}" onchange="WULI.cfg.fps_max=parseFloat(this.value)||30">
        <label class="k" style="margin-left:22px">码率：</label>
        <div class="grow" style="display:flex;gap:16px;align-items:center">
          ${rad('wBm', 1, '按原码率倍率', num('bitrate_mode', 1) | 0, "WULI.cfg.bitrate_mode=1;drawWuli()")}
          ${rad('wBm', 2, '固定码率', num('bitrate_mode', 1) | 0, "WULI.cfg.bitrate_mode=2;drawWuli()")}
          ${(num('bitrate_mode', 1) | 0) === 2
            ? `<input class="input" style="width:90px" type="number" value="${num('bitrate_fixed', 3000)}" onchange="WULI.cfg.bitrate_fixed=parseInt(this.value)||3000"> kbps`
            : `<input class="input" style="width:70px" type="number" step="0.05" value="${num('bitrate_mult_min', 1)}" onchange="WULI.cfg.bitrate_mult_min=parseFloat(this.value)||1">
               <span class="hint">~</span>
               <input class="input" style="width:70px" type="number" step="0.05" value="${num('bitrate_mult_max', 1.3)}" onchange="WULI.cfg.bitrate_mult_max=parseFloat(this.value)||1.3"> 倍`}
        </div>
      </div>
      <div class="hr"></div>
      <div class="row">
        ${chk('wSpeed', '变速', on('use_speed'), "WULI.cfg.use_speed=this.checked")}
        <input class="input" style="width:70px" type="number" step="0.01" value="${num('speed_min', 0.95)}" onchange="WULI.cfg.speed_min=parseFloat(this.value)||0.95">
        <span class="hint">~</span>
        <input class="input" style="width:70px" type="number" step="0.01" value="${num('speed_max', 1.1)}" onchange="WULI.cfg.speed_max=parseFloat(this.value)||1.1">
        <span style="margin-left:22px"></span>
        ${chk('wZoom', '缩放', on('use_zoom'), "WULI.cfg.use_zoom=this.checked")}
        <input class="input" style="width:70px" type="number" step="0.01" value="${num('zoom_min', 1)}" onchange="WULI.cfg.zoom_min=parseFloat(this.value)||1">
        <span class="hint">~</span>
        <input class="input" style="width:70px" type="number" step="0.01" value="${num('zoom_max', 1.15)}" onchange="WULI.cfg.zoom_max=parseFloat(this.value)||1.15">
      </div>
      <div class="row">
        ${chk('wRotate', '旋转', on('use_rotate'), "WULI.cfg.use_rotate=this.checked")}
        <input class="input" style="width:70px" type="number" step="0.1" value="${num('rotate_min', -1.5)}" onchange="WULI.cfg.rotate_min=parseFloat(this.value)||0">
        <span class="hint">~</span>
        <input class="input" style="width:70px" type="number" step="0.1" value="${num('rotate_max', 1.5)}" onchange="WULI.cfg.rotate_max=parseFloat(this.value)||0">
        <span class="hint">度</span>
        <span style="margin-left:22px"></span>
        ${chk('wMotion', '运动缩放', on('use_motion_zoom'), "WULI.cfg.use_motion_zoom=this.checked")}
        <input class="input" style="width:70px" type="number" step="0.01" value="${num('motion_zoom_strength', 0.05)}" onchange="WULI.cfg.motion_zoom_strength=parseFloat(this.value)||0.05">
        <span class="hint">幅度</span>
      </div>
      <div class="row">
        ${chk('wBlend', '帧混合', on('use_frame_blend'), "WULI.cfg.use_frame_blend=this.checked")}
        <input class="input" style="width:70px" type="number" step="0.01" value="${num('frame_blend_ratio', 0.03)}" onchange="WULI.cfg.frame_blend_ratio=parseFloat(this.value)||0.03">
        <span class="hint">比例 0.01~0.1</span>
        <span style="margin-left:22px"></span>
        ${chk('wBlur', '边缘模糊', on('use_edge_blur'), "WULI.cfg.use_edge_blur=this.checked")}
        <input class="input" style="width:70px" type="number" step="1" value="${num('edge_blur_strength', 8)}" onchange="WULI.cfg.edge_blur_strength=parseFloat(this.value)||8">
        <span class="hint">强度</span>
      </div>
      <div class="row">
        <label class="k">分段时长：</label>
        <input class="input" style="width:80px" type="number" step="1" value="${num('segment_duration', 18)}" onchange="WULI.cfg.segment_duration=parseFloat(this.value)||18">
        <span class="hint">秒（每段独立取随机参数，再拼接）</span>
      </div>
      <div class="hr"></div>
      <div class="row">${chk('wSweep', '扫光', on('use_sweep_light'), "WULI.cfg.use_sweep_light=this.checked")}</div>
      <div class="row" style="margin-left:88px">
        <label class="k" style="width:auto">透明度</label>
        <input class="input" style="width:70px" type="number" value="${num('sweep_transparency', 90)}" onchange="WULI.cfg.sweep_transparency=parseFloat(this.value)||90">
        <label class="k" style="width:auto;margin-left:14px">速度</label>
        <input class="input" style="width:70px" type="number" step="0.05" value="${num('sweep_speed', 0.3)}" onchange="WULI.cfg.sweep_speed=parseFloat(this.value)||0.3">
        <label class="k" style="width:auto;margin-left:14px">宽度</label>
        <input class="input" style="width:70px" type="number" step="0.5" value="${num('sweep_width', 2)}" onchange="WULI.cfg.sweep_width=parseFloat(this.value)||2">
        <span class="hint">%（光带宽度占画面短边）</span>
      </div>
      <div class="row">${chk('wPip', '画中画蒙版（素材铺底 + 选中区域显示正片）', on('use_pip_mask'), "WULI.cfg.use_pip_mask=this.checked")}</div>
      <div class="row" style="margin-left:88px">
        <button class="btn ghost sm" onclick="wuliPickPip()">导入素材</button>
        <button class="btn ghost sm" onclick="wuliClearPip()">清空素材</button>
        <span class="hint" id="wuliPipInfo">${(c.pip_materials || []).length ? `已导入 ${(c.pip_materials || []).length} 个素材` : '未导入素材'}</span>
      </div>
      <div class="row" style="margin-left:88px">
        <label class="k" style="width:auto">蒙版区域 X/Y/W/H</label>
        <input class="input" style="width:62px" type="number" value="${num('pip_mask_x', 10)}" onchange="WULI.cfg.pip_mask_x=parseFloat(this.value)||0">
        <input class="input" style="width:62px" type="number" value="${num('pip_mask_y', 10)}" onchange="WULI.cfg.pip_mask_y=parseFloat(this.value)||0">
        <input class="input" style="width:62px" type="number" value="${num('pip_mask_w', 80)}" onchange="WULI.cfg.pip_mask_w=parseFloat(this.value)||0">
        <input class="input" style="width:62px" type="number" value="${num('pip_mask_h', 80)}" onchange="WULI.cfg.pip_mask_h=parseFloat(this.value)||0">
        <span class="hint">%（相对画面）</span>
      </div>
      <div class="row" style="margin-left:88px">
        <label class="k" style="width:auto">羽化</label>
        <input class="input" style="width:62px" type="number" value="${num('pip_feather', 15)}" onchange="WULI.cfg.pip_feather=parseFloat(this.value)||15">
        <label class="k" style="width:auto;margin-left:14px">不透明度</label>
        <input class="input" style="width:62px" type="number" value="${num('pip_opacity', 50)}" onchange="WULI.cfg.pip_opacity=parseFloat(this.value)||50">
        <span class="hint">%</span>
      </div>
    </div>
  </section>

  <section class="card">
    <div class="card-head" onclick="toggleCard(this)"><span class="caret">▾</span><h3>3 · 输出与处理</h3></div>
    <div class="card-body">
      <div class="row">
        <label class="k">保存目录：</label>
        <input class="input grow" id="wuliOut" value="${esc(c.output_dir || '')}" placeholder="留空＝系统输出目录" onchange="WULI.cfg.output_dir=this.value">
        <button class="btn ghost sm" onclick="wuliPickOut()">选择</button>
        <button class="btn ghost sm" onclick="wuliSaveCfg()">保存配置</button>
      </div>
      <div class="row">
        <button class="btn primary" onclick="wuliStart()" ${WULI.busy ? 'disabled' : ''}>开始处理</button>
        <span class="hint" style="margin-left:10px;color:#9fd0ff">${esc(WULI.busy ? '处理中，请勿关闭页面…' : WULI.msg)}</span>
      </div>
      ${qcResultsHtml(WULI.results)}
    </div>
  </section>`;
  qcRenderFiles();
}

function qcResultsHtml(list) {
  if (!list || !list.length) return '';
  const rows = list.map(r => r.ok
    ? `<tr><td style="padding:3px 6px">${esc(r.name)}</td>
        <td style="padding:3px 6px;color:#3ddc84">完成${r.segments ? ` · ${r.segments} 段` : ''}${r.width ? ` · ${r.width}×${r.height}` : ''}${r.bitrate_kbps ? ` · ${r.bitrate_kbps}k` : ''}</td>
        <td style="padding:3px 6px">${r.url ? `<a href="${r.url}" target="_blank" style="color:#7fb4ff">打开</a>` : ''}</td></tr>`
    : `<tr><td style="padding:3px 6px">${esc(r.name)}</td><td style="padding:3px 6px;color:#ff6b6b" colspan="2">${esc(r.error)}</td></tr>`).join('');
  const okc = list.filter(x => x.ok).length;
  return `<div class="hr"></div>
    <div class="hint" style="margin:6px 0 4px">成功 ${okc} 个，失败 ${list.length - okc} 个</div>
    <div style="max-height:220px;overflow:auto"><table style="font-size:12px;width:100%">${rows}</table></div>`;
}

function qcRenderFiles() {
  const list = document.getElementById('multiList');
  const cnt = document.getElementById('qcCount');
  if (cnt) cnt.textContent = toolFiles.length ? `共 ${toolFiles.length} 个视频` : '未导入视频';
  if (list) list.innerHTML = toolFiles.map((x, i) => `${i + 1}. ${esc(x.split('\\').pop())}`).join('<br>');
}
function qcPickFiles() {
  pickerMode = { multi: true, kind: 'video', cb: null, target: null, key: null, multiCb: toolFiles, onAdd: qcRenderFiles };
  folderMode = false;
  showBrowser(prevDir || '', true);
}
function qcClearFiles() { toolFiles = []; qcRenderFiles(); }

function wuliPickPip() {
  pickerMode = { multi: false, kind: 'image', cb: p => {
    WULI.cfg.pip_materials = (WULI.cfg.pip_materials || []).slice();
    if (!WULI.cfg.pip_materials.includes(p)) WULI.cfg.pip_materials.push(p);
    const el = document.getElementById('wuliPipInfo');
    if (el) el.textContent = `已导入 ${WULI.cfg.pip_materials.length} 个素材`;
    toast(`已加入画中画素材（共 ${WULI.cfg.pip_materials.length} 个）`, 'ok');
  }, target: null, key: null };
  folderMode = false;
  showBrowser(prevDir || '', false);
}
function wuliClearPip() {
  WULI.cfg.pip_materials = [];
  const el = document.getElementById('wuliPipInfo');
  if (el) el.textContent = '未导入素材';
}
function wuliPickOut() {
  pickerMode = { multi: false, kind: 'video', cb: p => {
    WULI.cfg.output_dir = p;
    const el = document.getElementById('wuliOut');
    if (el) el.value = p;
  }, target: null, key: null };
  folderMode = false;
  showBrowser(prevDir || '', false, true);
}
async function wuliSaveCfg() {
  const r = await api('/api/quchong/wuli/save', { cfg: WULI.cfg });
  toast(r.ok ? '配置已保存' : (r.error || '保存失败'), r.ok ? 'ok' : 'err');
}
async function wuliStart() {
  if (!toolFiles.length) { toast('请先导入待处理的视频', 'err'); return; }
  WULI.busy = true; WULI.msg = '处理中…'; WULI.results = [];
  drawWuli();
  const r = await api('/api/quchong/wuli', {
    inputs: toolFiles, cfg: WULI.cfg,
    out_dir: (document.getElementById('wuliOut') || {}).value || ''
  });
  WULI.busy = false;
  if (!r.ok) { WULI.msg = r.error || '处理失败'; drawWuli(); toast(WULI.msg, 'err'); return; }
  WULI.results = r.results || [];
  WULI.msg = `成功 ${r.success} 个，失败 ${r.failed} 个`;
  drawWuli();
  toast(WULI.msg, r.failed ? 'err' : 'ok');
}

async function renderHeikeji() {
  toolFiles = [];
  HEIK.results = [];
  drawHeikeji();
}

function drawHeikeji() {
  $('#view').innerHTML = `
  <section class="card">
    <div class="card-head" onclick="toggleCard(this)"><span class="caret">▾</span><h3>1 · 选择去重内核</h3></div>
    <div class="card-body">
      <div class="row" style="gap:14px">
        <div class="hk-kernel on" onclick="toast('天宫1号内核已选中', 'ok')">
          <div class="t">天宫1号</div><div class="hint">固定 1080×1922 · 30fps · 基线档重编码</div></div>
        <div class="hk-kernel" onclick="toast('天宫1号内核正在开发中，暂不可用。', 'err')">
          <div class="t">天宫2号</div><div class="hint">开发中</div></div>
      </div>
    </div>
  </section>

  <section class="card">
    <div class="card-head" onclick="toggleCard(this)"><span class="caret">▾</span><h3>2 · 导入视频</h3></div>
    <div class="card-body">
      <div class="row">
        <button class="btn blue" onclick="qcPickFiles()">导入视频</button>
        <button class="btn ghost" onclick="qcClearFiles()">清空列表</button>
        <span class="hint" style="margin-left:8px" id="qcCount"></span>
      </div>
      <div class="path-list" id="multiList" style="max-height:150px;overflow:auto"></div>
    </div>
  </section>

  <section class="card">
    <div class="card-head" onclick="toggleCard(this)"><span class="caret">▾</span><h3>3 · 保存位置与处理</h3></div>
    <div class="card-body">
      <div class="row">
        <label class="k">保存位置：</label>
        <div class="grow" style="display:flex;gap:18px;align-items:center">
          ${rad('hkSave', 0, '与源文件同目录', HEIK.sameDir ? 0 : 1, "HEIK.sameDir=true;drawHeikeji()")}
          ${rad('hkSave', 1, '自定义目录', HEIK.sameDir ? 0 : 1, "HEIK.sameDir=false;drawHeikeji()")}
        </div>
      </div>
      <div class="row" style="margin-left:88px">
        <input class="input grow" id="hkOut" value="${esc(HEIK.dir)}" placeholder="自定义保存目录" ${HEIK.sameDir ? 'disabled' : ''} onchange="HEIK.dir=this.value">
        <button class="btn ghost sm" onclick="heikPickOut()" ${HEIK.sameDir ? 'disabled' : ''}>选择</button>
      </div>
      <div class="row">
        <button class="btn primary" onclick="heikStart()" ${HEIK.busy ? 'disabled' : ''}>开始处理</button>
        <span class="hint" style="margin-left:10px;color:#9fd0ff">${esc(HEIK.busy ? '处理中，请勿关闭页面…' : HEIK.msg)}</span>
      </div>
      ${qcResultsHtml(HEIK.results)}
    </div>
  </section>`;
  qcRenderFiles();
}

function heikPickOut() {
  pickerMode = { multi: false, kind: 'video', cb: p => {
    HEIK.dir = p;
    const el = document.getElementById('hkOut');
    if (el) el.value = p;
  }, target: null, key: null };
  folderMode = false;
  showBrowser(prevDir || '', false, true);
}
async function heikStart() {
  if (!toolFiles.length) { toast('请先导入待处理的视频', 'err'); return; }
  if (!HEIK.sameDir && !(document.getElementById('hkOut') || {}).value) {
    toast('请先设置文件保存目录', 'err'); return;
  }
  HEIK.dir = (document.getElementById('hkOut') || {}).value || HEIK.dir;
  HEIK.busy = true; HEIK.msg = '处理中…'; HEIK.results = [];
  drawHeikeji();
  const r = await api('/api/quchong/heikeji', { inputs: toolFiles, same_dir: HEIK.sameDir, out_dir: HEIK.dir });
  HEIK.busy = false;
  if (!r.ok) { HEIK.msg = r.error || '处理失败'; drawHeikeji(); toast(HEIK.msg, 'err'); return; }
  HEIK.results = r.results || [];
  HEIK.msg = `成功 ${r.success} 个，失败 ${r.failed} 个`;
  drawHeikeji();
  toast(HEIK.msg, r.failed ? 'err' : 'ok');
}

// ---------------------------------------------------------- 反推提示词复制
function copyRevText() {
  const el = document.getElementById('revText');
  if (!el || !el.value) { toast('暂无可复制的内容。', 'err'); return; }
  navigator.clipboard.writeText(el.value).then(
    () => toast('已复制到剪贴板。', 'ok'),
    () => { el.select(); document.execCommand('copy'); toast('已复制到剪贴板。', 'ok'); }
  );
}

// ---------------------------------------------------------- 导出剪映草稿（原版 ToolsJianyingExport）
let JY = { dir: '', msg: '', drafts: [], sel: '', exportDir: '', resultHtml: '' };
function jyReset() {
  const jy = (S.settings && S.settings.jianying) || {};
  JY = { dir: jy.jianying_dir || '', msg: '', drafts: [], sel: '', exportDir: '', resultHtml: '' };
}
function jyDraftsHtml() {
  if (!JY.drafts.length) {
    return `<div class="hint" style="padding:4px 0">${esc(JY.msg || '先填草稿目录并点「扫描草稿」')}</div>`;
  }
  return JY.drafts.map((d, i) => `<div class="jy-card${d.path === JY.sel ? ' on' : ''}" title="${esc(d.path)}" onclick="jySelect(${i})">
    <div class="n">${esc(d.name.length > 16 ? d.name.slice(0, 16) + '...' : d.name)}</div>
    <div class="t">${esc(d.time)}</div>
    ${d.has_content ? '' : '<div class="w">无数据</div>'}
  </div>`).join('');
}
function jySelect(i) {
  const d = JY.drafts[i] || {};
  JY.sel = d.path || '';
  const g = document.getElementById('jyDrafts');
  if (g) g.innerHTML = jyDraftsHtml();
  const st = document.getElementById('jyStatus');
  if (st && JY.sel) st.textContent = `已选择草稿：${JY.sel.split('\\').pop()}`;
}
async function jyScan() {
  const dir = (document.getElementById('jyDir') || {}).value || '';
  const st = document.getElementById('jyStatus');
  if (st) st.textContent = '正在扫描…';
  const r = await api('/api/jianying/drafts', { dir });
  const g = document.getElementById('jyDrafts');
  if (!r.ok) {
    JY.drafts = []; JY.sel = ''; JY.msg = r.error || '扫描失败';
    if (st) st.textContent = JY.msg;
    if (g) g.innerHTML = jyDraftsHtml();
    toast(JY.msg, 'err');
    return;
  }
  JY.dir = r.dir; JY.drafts = r.drafts || []; JY.sel = ''; JY.msg = `已扫描到 ${r.count} 个草稿`;
  if (st) st.textContent = JY.msg;
  if (g) g.innerHTML = jyDraftsHtml();
  toast(JY.msg, 'ok');
}
async function jyExport() {
  if (!JY.sel) { toast('请先选择一个草稿。', 'err'); return; }
  const dir = ((document.getElementById('jyExportDir') || {}).value || '').trim();
  if (!dir) { toast('请先选择导出目录。', 'err'); return; }
  JY.exportDir = dir;
  const st = document.getElementById('jyStatus');
  const box = document.getElementById('jyResult');
  if (st) st.textContent = '正在导出…';
  if (box) box.innerHTML = '<div class="hint">导出中，请勿关闭窗口…</div>';
  const r = await api('/api/jianying/export_draft', { draft: JY.sel, export_dir: dir });
  if (!r.ok) {
    JY.resultHtml = `<div class="hint" style="color:#ff6b6b">${esc(r.error || '导出失败')}</div>`;
  } else {
    const ok = (r.outputs || []).map(o =>
      `<div style="padding:2px 0"><a class="link" href="${o.url}" target="_blank">${esc(o.name)}</a></div>`).join('');
    const bad = (r.errors || []).map(e => `<div class="hint" style="color:#ff6b6b">${esc(e)}</div>`).join('');
    JY.resultHtml = `<div class="hint" style="margin-bottom:6px">共 ${r.total} 个片段 · 成功 ${r.success} · 失败 ${r.failed}<br>输出目录：${esc(r.out_dir)}</div>${ok}${bad}`;
    if (st) st.textContent = `导出完成！成功 ${r.success} 个，失败 ${r.failed} 个。`;
  }
  const b2 = document.getElementById('jyResult');
  if (b2) b2.innerHTML = JY.resultHtml;
  toast(r.ok ? `导出完成：成功 ${r.success}，失败 ${r.failed}` : (r.error || '导出失败'), r.ok && !r.failed ? 'ok' : 'err');
}

function renderJobs() {
  const el = $('#jobList');
  if (!el) return;
  const jobs = S.jobs || [];
  $('#jobCount').textContent = jobs.length ? `共 ${jobs.length} 个` : '';
  if (!jobs.length) {
    el.innerHTML = `<div class="hint" style="padding:6px 2px">暂无任务。导入视频后点「开始处理」，这里会实时显示每一段耗时。</div>`;
    return;
  }
  el.innerHTML = jobs.slice(0, 12).map(j => {
    const st = { queued: '排队中', running: '处理中', done: '已完成', error: '失败', cancelled: '已取消' }[j.status] || j.status;
    const stTxt = j.status === 'running' && j.stage ? `${st} · ${esc(j.stage)}` : st;
    const color = j.status === 'done' ? '#4ecb71' : j.status === 'error' ? '#ff6b6b' : '#7fb4ff';
    return `<div class="job-card">
      <div class="t"><span>${esc(j.input.split(/[\\/]/).pop())}</span>
        <span class="st" style="color:${color}">${stTxt}</span></div>
      <div class="bar"><i style="width:${Math.round((j.pct || 0) * 100)}%"></i></div>
      <div class="lg">${(j.logs || []).slice(-4).map(esc).join('<br>') || ''}</div>
      ${j.output ? `<div class="out"><span class="link" onclick="openPath('${esc(j.output)}')">打开成片目录</span>
        <span class="link" onclick="playFile('${esc(j.output)}')">播放</span>
        ${(j.covers || []).length ? `<span class="link" onclick="openPath('${esc(j.covers[0])}')">打开封面</span>` : ''}</div>` : ''}
      ${j.error ? `<div class="hint red" style="margin-top:6px">${esc(j.error).slice(0, 300)}</div>` : ''}
    </div>`;
  }).join('');
}

// ------------------------------------------------------------------ 任务队列
// 每条任务一张卡：原视频、生成视频、横版封面、竖版封面 + 进度与耗时
let queueSig = '';
function fileUrl(p) {
  return '/api/file?path=' + encodeURIComponent(p || '');
}
function coverOf(j, ratio) {
  const list = j.covers || [];
  // 文件名形如 xxx_封面_16x9.jpg / xxx_封面_9x16.jpg
  return list.find(c => c.replace(/\\/g, '/').toLowerCase().includes('_' + ratio)) || '';
}
// 新成片（左）与原视频（右）同时播放，用来比对画面/节奏是否一致
function syncPlay(id) {
  const card = document.getElementById('q-' + id);
  if (!card) return;
  const out = card.querySelector('video.q-video.out');
  const src = card.querySelector('video.q-video.src');
  const btn = card.querySelector('.q-foot [data-role="sync"]');
  if (!out || !src) { toast('这条任务还没有成片可比对', 'err'); return; }
  const label = t => { if (btn) btn.textContent = t; };
  const playing = !out.paused || !src.paused;
  if (playing) {
    out.pause(); src.pause();
    out.muted = false; src.muted = true;
    label('▶ 同步比对');
    return;
  }
  // 以原视频当前进度为基准对齐新成片，再一起播；两边都静音避免重声
  const t = src.currentTime || 0;
  try { if (isFinite(out.duration) && out.duration) out.currentTime = Math.min(t, out.duration - 0.05); } catch (e) {}
  src.muted = true; out.muted = true;
  const done = () => label('▶ 同步比对');
  Promise.resolve(src.play()).catch(done);
  Promise.resolve(out.play()).catch(done);
  label('⏸ 停止比对');
  out.addEventListener('pause', done, { once: true });
  src.addEventListener('pause', done, { once: true });
}
// ===== 任务队列：大批量「一行一条」折叠列表 =====
let qOpen = new Set();
try { qOpen = new Set(JSON.parse(localStorage.getItem('sujian.qOpen') || '[]')); } catch (e) { qOpen = new Set(); }
let qFilter = 'all', qQuery = '', qLimit = 60;
let qsTimer = 0;
function qSaveOpen() { try { localStorage.setItem('sujian.qOpen', JSON.stringify([...qOpen].slice(-400))); } catch (e) {} }
function qStyle(j) {
  const map = {
    queued: ['排队中', '#f0b83c'], running: ['处理中', '#7fb4ff'], done: ['已完成', '#4ecb71'],
    error: ['失败', '#ff6b6b'], cancelled: ['已取消', '#8a8a8a']
  };
  return map[j.status] || [j.status || '-', '#8a8a8a'];
}
function qStatusText(j) {
  return qStyle(j)[0] + (j.status === 'running' && j.stage ? ' · ' + j.stage : '');
}
function qCost(j) {
  const ms = j.total_ms || 0;
  return ms ? (ms / 1000).toFixed(1) + 's' : (j.status === 'running' ? '计时中' : '-');
}
function qAll() {
  let js = (S.jobs || []).slice().sort((a, b) => (b.started_at || '').localeCompare(a.started_at || ''));
  if (qFilter === 'active') js = js.filter(j => j.status === 'running' || j.status === 'queued');
  else if (qFilter === 'done') js = js.filter(j => j.status === 'done');
  else if (qFilter === 'err') js = js.filter(j => j.status === 'error' || j.status === 'cancelled');
  if (qQuery) {
    const q = qQuery.toLowerCase();
    js = js.filter(j => ((j.name || '') + ' ' + (j.title || '') + ' ' + (j.input || '')).toLowerCase().includes(q));
  }
  return js;
}
// 展开时才创建 video/img 大图：几十上百条任务也只有折叠行，不卡
function qBody(j) {
  const c16 = coverOf(j, '16x9'), c916 = coverOf(j, '9x16');
  const idq = esc(j.id);
  return `<div class="q-media">
      <div class="q-cell">
        <div class="q-label">封面 · 横版 16:9</div>
        ${c16 ? `<img class="q-cover" src="${fileUrl(c16)}" onclick="playFile('${esc(c16)}')">` : `<div class="q-ph">未生成</div>`}
      </div>
      <div class="q-cell">
        <div class="q-label">封面 · 竖版 9:16</div>
        ${c916 ? `<img class="q-cover tall" src="${fileUrl(c916)}" onclick="playFile('${esc(c916)}')">` : `<div class="q-ph">未生成</div>`}
      </div>
      <div class="q-cell bbox">
        <div class="q-label"><span class="new">生成视频（新）</span></div>
        ${j.output ? `<video class="q-video out" preload="metadata" controls playsinline src="${fileUrl(j.output)}#t=0.3"></video>` : `<div class="q-ph">${j.status === 'running' || j.status === 'queued' ? '生成中…' : '无成片'}</div>`}
      </div>
      <div class="q-cell bbox">
        <div class="q-label">原视频</div>
        <video class="q-video src" preload="metadata" controls muted playsinline src="${fileUrl(j.input)}#t=0.3"></video>
      </div>
    </div>
    <div class="q-foot">
      <span class="q-dim">${esc(j.title || '')}</span>
      <span class="q-acts big">
        ${j.output ? `<a onclick="syncPlay('${idq}')" data-role="sync">▶ 同步比对</a>
        <a onclick="playFile('${esc(j.output)}')">播放成片</a>
        <a onclick="openPath('${esc(j.output)}')">打开目录</a>` : ''}
        ${j.draft ? `<a onclick="openPath('${esc(j.draft)}')">打开剪映草稿</a>` : ''}
        ${j.status === 'running' || j.status === 'queued' ? `<a class="red" onclick="cancelJob('${idq}')">取消</a>` : ''}
      </span>
    </div>
    ${j.error ? `<div class="q-err">${esc(j.error).slice(0, 300)}</div>` : ''}
    <div class="q-log">${(j.logs || []).slice(-3).map(esc).join('<br>')}</div>`;
}
function qRow(j) {
  const open = qOpen.has(j.id);
  const [st, color] = qStyle(j);
  const pct = Math.round((j.pct || 0) * 100);
  const c16 = coverOf(j, '16x9');
  const name = j.name || (j.input || '').split(/[\\/]/).pop();
  const when = (j.started_at || '').replace('T', ' ').slice(5, 16);
  const idq = esc(j.id);
  return `<div class="q-card${open ? ' open' : ''}" id="q-${idq}">
    <div class="q-row" onclick="toggleQ('${idq}')">
      <span class="q-caret">▸</span>
      <span class="q-thumb">${c16 ? `<img loading="lazy" decoding="async" src="${fileUrl(c16)}">` : `<span class="q-thumb-ph">无封面</span>`}</span>
      <span class="q-main">
        <b class="q-name" title="${esc(j.input)}">${esc(name)}</b>
        <span class="q-sub">${esc(profileMeta(j.profile).title)} · ${esc(when)}${j.title ? ' · ' + esc(j.title) : ''}</span>
      </span>
      <span class="q-badge" data-role="st" style="color:${color};border-color:${color}44">${esc(qStatusText(j))}</span>
      <span class="q-pw"><i data-role="bar" style="width:${pct}%"></i></span>
      <span class="q-pct" data-role="pct">${pct}%</span>
      <span class="q-cost" data-role="cost">${qCost(j)}</span>
      <span class="q-acts">
        ${j.output ? `<a onclick="event.stopPropagation();syncPlay('${idq}')" data-role="sync">比对</a>
        <a onclick="event.stopPropagation();playFile('${esc(j.output)}')">播放</a>
        <a onclick="event.stopPropagation();openPath('${esc(j.output)}')">目录</a>` : ''}
        ${j.draft ? `<a onclick="event.stopPropagation();openPath('${esc(j.draft)}')">剪映</a>` : ''}
        ${j.status === 'running' || j.status === 'queued' ? `<a class="red" onclick="event.stopPropagation();cancelJob('${idq}')">取消</a>` : ''}
      </span>
    </div>
    <div class="q-body">${open ? qBody(j) : ''}</div>
  </div>`;
}
function toggleQ(id) {
  const card = document.getElementById('q-' + id);
  if (qOpen.has(id)) {
    qOpen.delete(id);
    // 收起时清空媒体，释放视频解码
    if (card) { card.classList.remove('open'); const b = card.querySelector('.q-body'); if (b) b.innerHTML = ''; }
  } else {
    qOpen.add(id);
    const j = (S.jobs || []).find(x => x.id === id);
    if (card && j) {
      card.classList.add('open');
      const b = card.querySelector('.q-body');
      if (b) b.innerHTML = qBody(j);
    }
  }
  qSaveOpen();
}
function qSetFilter(k) { qFilter = k; qLimit = 60; renderQueue(); }
function qDoSearch(v) {
  qQuery = v;
  clearTimeout(qsTimer);
  qsTimer = setTimeout(() => { qLimit = 60; renderQueue(); }, 260);
}
function qExpandAll(flag) {
  let list = qAll().slice(0, qLimit);
  if (flag && list.length > 6) {
    list = list.slice(0, 6);
    toast('一次最多展开 6 条，避免同时解码太多视频', 'err');
  }
  list.forEach(j => { if (flag) qOpen.add(j.id); else qOpen.delete(j.id); });
  qSaveOpen();
  renderQueue();
}
function qMore() { qLimit += 120; renderQueue(); }
function qClearFinished() {
  showModal('清理历史', `<div class="hint" style="line-height:1.9">将删除所有「已完成 / 失败 / 已取消」的任务记录（成片、封面文件不会被删除）。<br>正在处理和排队的任务会保留。</div>`,
    [{ t: '取消', fn: closeModal }, { t: '确认清理', cls: 'red', fn: qDoClearFinished }]);
}
async function qDoClearFinished() {
  const r = await api('/api/jobs/clear', {});
  if (!r.ok) { toast(r.error || '清理失败', 'err'); return; }
  qOpen.clear(); qSaveOpen();
  const st = await api('/api/state');
  if (st.ok) S.jobs = st.jobs || [];
  closeModal();
  renderQueue();
  toast(`已清理 ${r.dropped} 条历史记录`, 'ok');
}
function renderQueue() {
  const all = (S.jobs || []).slice().sort((a, b) => (b.started_at || '').localeCompare(a.started_at || ''));
  const run = all.filter(j => j.status === 'running').length;
  const qd = all.filter(j => j.status === 'queued').length;
  const done = all.filter(j => j.status === 'done').length;
  const err = all.filter(j => j.status === 'error').length;
  const list = qAll();
  const show = list.slice(0, qLimit);
  queueSig = all.map(j => j.id).join(',');
  const sy = window.scrollY || 0;
  const hadFocus = document.activeElement && document.activeElement.id === 'qSearch';
  const tabs = [['all', '全部 ' + all.length], ['active', '进行中 ' + (run + qd)], ['done', '完成 ' + done], ['err', '失败 ' + err]];
  $('#view').innerHTML = `
  <section class="card q-panel">
    <div class="card-head"><h3>全部任务</h3>
      <span class="hint" style="margin-left:auto">处理中 ${run} · 排队 ${qd} · 完成 ${done} · 共 ${all.length}</span></div>
    <div class="q-tools">
      <input id="qSearch" class="q-search" placeholder="搜索任务名 / 标题 / 路径" value="${esc(qQuery)}" oninput="qDoSearch(this.value)">
      <div class="q-tabs">${tabs.map(([k, t]) => `<span class="q-tab${qFilter === k ? ' on' : ''}" onclick="qSetFilter('${k}')">${t}</span>`).join('')}</div>
      <button class="btn ghost sm" onclick="qExpandAll(1)">展开全部</button>
      <button class="btn ghost sm" onclick="qExpandAll(0)">收起全部</button>
      <button class="btn ghost sm" onclick="qClearFinished()">清理已结束</button>
      <span class="hint" style="margin-left:auto">显示 ${Math.min(qLimit, list.length)}/${list.length}</span>
    </div>
    <div class="q-head-row"><span></span><span>封面</span><span>任务 / 时间</span><span>状态</span><span>进度</span><span></span><span>耗时</span><span>操作</span></div>
    <div class="q-list" id="qList">
      ${show.length ? show.map(qRow).join('') : `<div class="hint" style="padding:16px 12px">${all.length ? '没有匹配的任务。' : '还没有任务。到「短剧解说 / 批量二创」页导入视频并开始处理。'}</div>`}
    </div>
    ${list.length > show.length ? `<div class="q-more"><button class="btn ghost sm" onclick="qMore()">加载更多（还有 ${list.length - show.length} 条）</button></div>` : ''}
  </section>`;
  window.scrollTo(0, sy);
  if (hadFocus) { const el = $('#qSearch'); if (el) { el.focus(); el.setSelectionRange(el.value.length, el.value.length); } }
}
// 只改文本/进度，不重建 DOM：否则轮询会把正在播放的视频打断
function refreshQueue() {
  const jobs = S.jobs || [];
  const sig = jobs.slice().sort((a, b) => (b.started_at || '').localeCompare(a.started_at || '')).map(j => j.id).join(',');
  if (sig !== queueSig || !$('#qList')) { renderQueue(); return; }
  jobs.forEach(j => {
    const card = document.getElementById('q-' + j.id);
    if (!card) return;
    const pct = Math.round((j.pct || 0) * 100);
    const bar = card.querySelector('[data-role="bar"]');
    if (bar) bar.style.width = pct + '%';
    const pctEl = card.querySelector('[data-role="pct"]');
    if (pctEl) pctEl.textContent = pct + '%';
    const st = card.querySelector('[data-role="st"]');
    if (st) {
      const [t, color] = qStyle(j);
      st.textContent = qStatusText(j);
      st.style.color = color; st.style.borderColor = color + '44';
    }
    const cost = card.querySelector('[data-role="cost"]');
    if (cost) cost.textContent = qCost(j);
  });
}
async function cancelJob(id) {
  const r = await api('/api/job/cancel', { id });
  toast(r.ok ? '已取消' : (r.error || '取消失败'), r.ok ? 'ok' : 'err');
}

function profileMeta(profile) {
  const m = {
    duanju: { title: '短剧解说', jianying: true, batch: false, desc: '导入短剧原片，自动识别台词→改写解说→配音→字幕→成片/剪映草稿' },
    yingshi: { title: '影视解说', jianying: true, batch: false, desc: '导入影视原片，自动解析剧情→生成解说文案→配音→成片' },
    quchong_jianying: { title: '二创去重 · 剪映版', jianying: true, batch: false, desc: '爆款视频解说二创，产出剪映草稿，继续在剪映里精修' },
    quchong_zhichu: { title: '二创去重 · 直出版', jianying: false, batch: false, desc: '爆款视频解说二创，直接导出成片 + 封面 + 标题' },
    batch_jianying: { title: '批量二创去重 [剪映版]', jianying: true, batch: true, desc: '整目录批量处理，逐个产出剪映草稿' },
    batch_zhichu: { title: '批量二创去重 [直出版]', jianying: false, batch: true, desc: '整目录批量处理，逐个导出成片 + 封面 + 标题' },
    batch_duanju: { title: '批量生成短剧解说', jianying: true, batch: true, desc: '多个短剧文件夹按集数顺序批量生成解说' }
  };
  return m[profile] || m.quchong_zhichu;
}

function renderCreate(page) {
  const s = S.settings, t = s.task, jy = s.jianying;
  const meta = profileMeta(page.profile);
  const isBatch = page.kind === 'batch';
  const rewrite = t.rewrite_deep ? 'deep' : (t.rewrite_no_change ? 'no_change' : 'simple');
  // 原版直出单页（QuChongZhiChu）没有「是否修改文案」勾选框（该开关属于批量直出页 PiliangZhiChu）
  const showModify = page.profile !== 'quchong_zhichu';
  $('#view').innerHTML = `
  <!-- 1 导入视频 -->
  <section class="card">
    <div class="card-head" onclick="toggleCard(this)"><span class="caret">▾</span><h3>1 · 导入视频</h3>
      <span class="hint" style="margin-left:auto">${meta.desc}</span></div>
    <div class="card-body">
      <div class="row">
        <button class="btn blue" onclick="pickFiles(${isBatch})">导入视频</button>
        <button class="btn ${isBatch ? 'blue' : 'ghost'}" onclick="importFolder(${isBatch})" ${isBatch ? '' : 'disabled title="仅批量页支持整目录导入"'}>导入文件夹</button>
        <button class="btn ghost" onclick="batchRename()">批量处理文件名</button>
        <button class="btn red" onclick="clearFiles()">清空列表</button>
      </div>
      <table class="tbl">
        <thead><tr>
          <th style="width:20%">文件名</th><th>编码格式</th><th>时长</th><th>视频信息</th>
          <th style="width:20%">字幕</th><th>字幕分析</th><th style="width:14%">原字幕位置</th><th>Logo 遮罩</th><th>操作</th><th>任务状态</th>
        </tr></thead>
        <tbody id="fileRows"></tbody>
      </table>
    </div>
  </section>

  <!-- 2 任务设置 -->
  <section class="card">
    <div class="card-head" onclick="toggleCard(this)"><span class="caret">▾</span><h3>2 · 任务设置</h3></div>
    <div class="card-body">
      ${showModify ? `<div class="row" style="margin-top:4px">
        ${chk('useModifyWenan', '是否修改文案', t.use_modify_wenan, "onTask('use_modify_wenan', this.checked)")}
        <span class="hint" style="margin-left:8px">不勾选则不做配音/字幕/关键词/花字/BGM/标题/遮挡，只做扫光 + 画中画蒙版</span>
      </div>` : ''}

      <div class="row">
        <label class="k">文案改写：</label>
        <div class="grow" style="display:flex;gap:22px;flex-wrap:wrap">
          ${rad('rw', 'simple', '简单修改', rewrite, "onRewrite('simple')")}
          ${rad('rw', 'deep', '深度修改', rewrite, "onRewrite('deep')")}
          ${rad('rw', 'no_change', '不改解说文案', rewrite, "onRewrite('no_change')")}
        </div>
      </div>

      ${page.profile === 'quchong_zhichu' ? `
      <div class="row">
        <label class="k">改写模式：</label>
        <div class="grow" style="display:flex;gap:22px;flex-wrap:wrap">
          ${rad('rwm', '0', '普通改写（按原剧情改写）', t.rewrite_disrupt ? '1' : '0', "onTask('rewrite_disrupt', false)")}
          ${rad('rwm', '1', '扰动改写（重构剧情·按时长重写脚本）', t.rewrite_disrupt ? '1' : '0', "onTask('rewrite_disrupt', true)")}
        </div>
      </div>
      ${t.rewrite_disrupt ? `
      <div class="row">
        <label class="k">改写方式：</label>
        <div class="grow" style="display:flex;gap:22px;flex-wrap:wrap">
          ${rad('dm', '0', '深度改写', t.disrupt_main_line ? '1' : '0', "onTask('disrupt_main_line', false)")}
          ${rad('dm', '1', '主线剧情', t.disrupt_main_line ? '1' : '0', "onTask('disrupt_main_line', true)")}
        </div>
      </div>
      <div class="row">
        <label class="k">保留原片比例：</label>
        <select class="input" style="width:110px" onchange="onTask('original_ratio_index', +this.value)">
          ${Array.from({ length: 11 }, (_, i) => `<option value="${i}" ${(+t.original_ratio_index || 0) === i ? 'selected' : ''}>${i * 10}%</option>`).join('')}
        </select>
        <span class="hint" style="margin-left:14px">目标时长：</span>
        <div style="width:260px">${slider('durPct', 10, 100, 5, +t.duration_percent || 50, "onTask('duration_percent', this.valueAsNumber)", 'v => Math.round(v) + "%"')}</div>
      </div>
      <div class="row" style="margin-left:88px">
        ${chk('keepOpening', '保留开头（开头 5 秒内的片段不改写）', t.keep_opening, "onTask('keep_opening', this.checked)")}
      </div>
      <div class="row">
        <label class="k">自定义改写提示词：</label>
        <textarea class="input grow" style="height:70px" placeholder="留空 = 按「改写方式」使用原版默认提示词（深度改写 / 主线剧情）" onchange="onTask('rewrite_prompt', this.value)">${esc(t.rewrite_prompt || '')}</textarea>
      </div>` : ''}` : ''}

      ${(page.profile === 'quchong_zhichu' || page.profile === 'quchong_jianying') ? `
      <div class="row" style="margin-left:88px">
        ${chk('reviewWenan', '审核（改写完成后弹窗确认/修改每段文案，再继续配音）', t.review, "onTask('review', this.checked)")}
      </div>` : ''}

      <div class="row">
        <label class="k"></label>
        <div class="grow" style="display:flex;gap:22px">
          ${rad('keep', '1', '保留原片对话', t.keep_original ? '1' : '0', "onTask('keep_original', true)")}
          ${rad('keep', '0', '不保留，全文进行解说', t.keep_original ? '1' : '0', "onTask('keep_original', false)")}
        </div>
      </div>

      <div class="row" style="margin-left:88px">
        ${chk('deepThink', '是否深度思考（生成会慢很多）', t.deep_think, "onTask('deep_think', this.checked)")}
      </div>

      <div class="row">
        <label class="k">输出语言：</label>
        <select class="input" style="width:190px" onchange="onTask('language_code', this.value)">
          ${[['zh', '中文'], ['en', '英语'], ['ja', '日语']].map(([v, n]) =>
    `<option value="${v}" ${t.language_code === v ? 'selected' : ''}>${n}</option>`).join('')}
        </select>
      </div>

      <div class="row">
        <label class="k">固定人声高度：</label>
        <div class="grow">${slider('voiceVol', 0.5, 4, 0.1, t.voice_volume, "onTask('voice_volume', this.valueAsNumber)", 'v => v.toFixed(1)')}</div>
      </div>

      <div class="row">
        <label class="k">配音员：</label>
        <div class="grow" style="display:flex;align-items:center;gap:8px;flex-wrap:wrap">${voiceBtnHtml()}</div>
      </div>

      <div class="hr"></div>
      <div class="row"><label class="k" style="width:auto;flex:none;color:#8a8a8a">字幕效果</label></div>
      <div class="row">
        <label class="k">字幕效果：</label>
        <span class="hint">字体</span>
        <select class="input" style="width:150px" onchange="onTask('sub_font_name', this.value)">
          ${['默认随机', '微软雅黑', '黑体', '宋体', '楷体', '俊言体'].map(f =>
      `<option ${t.sub_font_name === f ? 'selected' : ''}>${f}</option>`).join('')}
        </select>
        <span class="hint">大小</span>
        <input class="input" type="number" style="width:64px" value="${t.sub_font_size}" onchange="onTask('sub_font_size', +this.value)">
        <span class="hint">文字颜色</span>
        <span class="color-chip" style="background:${t.sub_text_color}"><input type="color" value="${t.sub_text_color}" onchange="onTask('sub_text_color', this.value)"></span>
        <span class="hint">外框颜色</span>
        <span class="color-chip" style="background:${t.sub_border_color}"><input type="color" value="${t.sub_border_color}" onchange="onTask('sub_border_color', this.value)"></span>
      </div>

      <div class="row">
        ${chk('useKeyword', '是否标记关键词', t.use_keyword, "onTask('use_keyword', this.checked)")}
      </div>
      <div class="row">
        <label class="k">字体</label>
        <select class="input" style="width:150px" onchange="onTask('kw_font_name', this.value)">
          ${['默认随机', '微软雅黑', '黑体', '宋体', '楷体'].map(f =>
        `<option ${t.kw_font_name === f ? 'selected' : ''}>${f}</option>`).join('')}
        </select>
        <span class="hint">大小</span>
        <input class="input" type="number" style="width:64px" value="${t.kw_font_size}" onchange="onTask('kw_font_size', +this.value)">
        <span class="hint">文字颜色</span>
        <span class="color-chip" style="background:${t.kw_text_color}"><input type="color" value="${t.kw_text_color}" onchange="onTask('kw_text_color', this.value)"></span>
        <span class="hint">外框颜色</span>
        <span class="color-chip" style="background:${t.kw_border_color}"><input type="color" value="${t.kw_border_color}" onchange="onTask('kw_border_color', this.value)"></span>
      </div>

      <div class="row">
        ${chk('useHuazi', '是否弹出花字（核心关键词逐字放大显示 + 音效）', t.use_huazi, "onTask('use_huazi', this.checked)")}
      </div>

      <div class="hr"></div>
      <div class="row">
        ${chk('useBgm', '是否自动匹配 BGM', t.use_bgm, "onTask('use_bgm', this.checked)")}
      </div>
      <div class="row" style="margin-left:0">
        <span class="hint" style="margin-left:88px">匹配后单曲循环铺满，背景音量调低、低于 10 秒的曲子不用</span>
      </div>
      <div class="row"><span class="hint green" style="margin-left:88px" id="bgmState">BGM素材库已加载成功</span></div>
      <div class="row">
        <label class="k">BGM声音高度：</label>
        <div class="grow">${slider('bgmVol', 0, 1, 0.05, t.bgm_volume, "onTask('bgm_volume', this.valueAsNumber)")}</div>
      </div>

      <div class="hr"></div>
      <div class="row">
        ${chk('maskOriginal', '是否遮挡原字幕', t.mask_original, "onTask('mask_original', this.checked)")}
        <span class="hint" style="margin-left:8px">在下方素材表格中，逐条视频手动框选原字幕位置（得到 x/y/w/h）</span>
      </div>
      <div class="row">
        <label class="k">原字幕位置：</label>
        <span class="hint" id="maskRegionInfo">${maskRegionText(t)}</span>
        <button class="btn ghost sm" onclick="openRegionPicker('mask')">设置原字幕位置</button>
        <button class="btn ghost sm" onclick="clearMaskRegion()">清除</button>
        <button class="btn ghost sm" onclick="onTask('mask_blur', ${!t.mask_blur})">${t.mask_blur ? '遮挡方式：模糊（点此改纯黑）' : '遮挡方式：纯黑（点此改模糊）'}</button>
      </div>

      <div class="row">
        ${chk('logoMask', '是否遮挡 Logo/水印', t.logo_mask, "onTask('logo_mask', this.checked)")}
        <span class="hint" style="margin-left:8px">多形状（矩形/椭圆）遮罩：底层放大模糊 + 形状区域羽化遮挡</span>
      </div>
      <div class="row">
        <label class="k">Logo 遮罩：</label>
        <span class="hint" id="logoShapeInfo">${logoShapesText(t)}</span>
        <button class="btn ghost sm" onclick="openLogoMaskEditor()">设置 Logo 遮罩形状</button>
        <button class="btn ghost sm" onclick="clearLogoShapes()">清除</button>
      </div>

      <div class="row">
        ${chk('useDedup', '是否需要对单独画面进行去重', t.use_dedup, "onTask('use_dedup', this.checked)")}
        <span class="hint" style="margin-left:8px">按解说分段独立处理，随机参数</span>
      </div>
      <div class="row" style="background:#1b1b1b;border:1px solid #2b2b2b;border-radius:6px;padding:8px 12px;gap:18px">
        ${chk('d1', '缩放', t.dedup_scale, "onTask('dedup_scale', this.checked)")}
        ${chk('d2', '旋转', t.dedup_rotate, "onTask('dedup_rotate', this.checked)")}
        ${chk('d3', '翻转', t.dedup_flip, "onTask('dedup_flip', this.checked)")}
        ${chk('d4', '亮度', t.dedup_brightness, "onTask('dedup_brightness', this.checked)")}
        ${chk('d5', '对比度', t.dedup_contrast, "onTask('dedup_contrast', this.checked)")}
        ${chk('d6', '锐化', t.dedup_sharpen, "onTask('dedup_sharpen', this.checked)")}
      </div>

      <div class="row" style="margin-top:16px">
        ${chk('useSweep', '是否加扫光去重', t.use_sweep_light, "onTask('use_sweep_light', this.checked)")}
        <span class="hint" style="margin-left:8px">合并成片后对整段视频加一道 45° 斜向扫光（非逐段）</span>
        <button class="btn ghost sm" onclick="testFx('sweep')">测试扫光</button>
      </div>

      <div class="row" style="margin-top:16px">
        ${chk('usePip', '是否需要画中画蒙版', t.use_pip_mask, "onTask('use_pip_mask', this.checked)")}
        <span class="hint" style="margin-left:8px">素材拉伸铺满全屏作背景（黑底）；选中区域显示正片，其它区域显示素材去重</span>
        <button class="btn ghost sm" onclick="testFx('pip')">测试画中画</button>
      </div>
      <div class="row">
        <label class="k">画中画区域：</label>
        <span class="hint" id="pipRegionInfo">${pipRegionText(t)}</span>
        <button class="btn ghost sm" onclick="openRegionPicker('pip_portrait')">设置竖版区域</button>
        <button class="btn ghost sm" onclick="openRegionPicker('pip_landscape')">设置横版区域</button>
      </div>
      <div class="row">
        <label class="k">画中画素材：</label>
        <span class="hint" id="pipMatInfo">${pipMatText(t)}</span>
        <button class="btn ghost sm" onclick="importPipMaterials('video')">导入视频素材</button>
        <button class="btn ghost sm" onclick="importPipMaterials('image')">导入图片素材</button>
        <button class="btn ghost sm" onclick="clearPipMaterials()">清空素材</button>
      </div>

      <div class="hr"></div>
      <div class="row">
        ${chk('autoTitle', '是否生成新标题（AI 自动生成）', t.auto_title, "onTask('auto_title', this.checked)")}
      </div>
      <div class="row">
        <label class="k">标题处理方式：</label>
        <div class="grow" style="display:flex;gap:22px">
          ${rad('titleFrom', '0', '根据原标题修改', t.title_from_content ? '1' : '0', "onTask('title_from_content', false)")}
          ${rad('titleFrom', '1', '当前原文生成', t.title_from_content ? '1' : '0', "onTask('title_from_content', true)")}
        </div>
      </div>

      <div class="row">
        ${chk('autoCover', '是否生成封面', t.auto_cover, "onTask('auto_cover', this.checked)")}
      </div>
      <div class="row">
        <label class="k">封面生成方式：</label>
        <div class="grow" style="display:flex;gap:18px;flex-wrap:wrap">
          ${rad('coverMode', 'frame', '首帧底图生成（无需算力）', (!t.cover_ai && !t.cover_title_only_ai) ? 'frame' : 'x', "onCoverMode('frame')")}
          ${rad('coverMode', 'frame_ai', '首帧参考+标题AI生成（需要算力）', (t.cover_ai && !t.cover_title_only_ai) ? 'frame_ai' : 'x', "onCoverMode('frame_ai')")}
          ${rad('coverMode', 'title_ai', '根据标题AI生成（需要算力）', t.cover_title_only_ai ? 'title_ai' : 'x', "onCoverMode('title_ai')")}
        </div>
      </div>
      ${(t.cover_ai || t.cover_title_only_ai) ? `<div class="row"><span class="hint" style="margin-left:88px;line-height:1.8">AI 模式：文案模型出「主标题 + 副标题 + 画面主体 + 色调」，生图模型再按内容类型（影视 / 历史 / 生活 / 科普 / 情感 / 悬疑 / 搞笑）分别设计横版与竖版，标题区自动压暗保证可读。<br>每个比例约 15~25 秒、消耗生图额度；成品图保留平台「AI生成」标识（发布时请勾选 AI 内容声明）；生图失败自动回退首帧版式。</span></div>` : ''}
      <div class="row">
        <label class="k">封面尺寸：</label>
        <div class="grow" style="display:flex;gap:18px">
          ${chk('c169', '16:9', t.cover169, "onTask('cover169', this.checked)")}
          ${chk('c916', '9:16', t.cover916, "onTask('cover916', this.checked)")}
          ${chk('c11', '1:1', t.cover11, "onTask('cover11', this.checked)")}
          ${chk('c43', '4:3', t.cover43, "onTask('cover43', this.checked)")}
          ${chk('c34', '3:4', t.cover34, "onTask('cover34', this.checked)")}
        </div>
      </div>
      <div class="row">
        <label class="k">封面标题文字：</label>
        <button class="btn ghost sm" onclick="addCoverLine()">点击添加一行</button>
      </div>
      <div class="row"><span class="hint" style="margin-left:88px">左对齐、底部留安全距离。点击「添加一行」可切换一段式/二段式/三段式；背景颜色可留空。</span></div>
      ${t.cover_title_line_settings.map((l, i) => `
      <div class="row">
        <label class="k">第${i + 1}行</label>
        <span class="hint">字体</span>
        <input class="input" style="width:120px" value="${esc(l.font_name)}" onchange="onCoverLine(${i},'font_name',this.value)">
        <span class="hint">文字颜色</span>
        <span class="color-chip" style="background:${l.text_color}"><input type="color" value="${l.text_color}" onchange="onCoverLine(${i},'text_color',this.value)"></span>
        <span class="hint">外框颜色</span>
        <span class="color-chip" style="background:${l.border_color}"><input type="color" value="${l.border_color}" onchange="onCoverLine(${i},'border_color',this.value)"></span>
        <span class="hint">背景颜色</span>
        <span class="color-chip" style="background:${l.bg_color || '#000000'}"><input type="color" value="${l.bg_color || '#000000'}" onchange="onCoverLine(${i},'bg_color',this.value)"></span>
        <span class="hint">${l.bg_color ? '' : '无'}</span>
      </div>`).join('')}

      <div class="hr"></div>
      <div class="row"><label class="k" style="width:auto;flex:none;color:#8a8a8a">保存路径</label></div>
      <div class="row">
        <label class="k">输出目录：</label>
        <input class="input" id="outDir" value="${esc(t.output_path)}" onchange="onTask('output_path', this.value)">
        <button class="btn ghost" onclick="pickDir('outDir','output_path')">浏览</button>
      </div>
      <div class="row" style="gap:10px;margin-top:18px">
        <button class="btn ghost" style="height:38px;padding:0 22px" onclick="saveTask()">保存配置</button>
        <button class="btn primary" style="height:38px;padding:0 30px" onclick="startTask('${page.profile}')">
          ${isBatch ? '开始批量处理' : '开始创作'}</button>
        <span class="hint" id="taskHint">${meta.jianying ? '本次将同时导出剪映草稿' : '本次直接导出成片'}</span>
      </div>
    </div>
  </section>`;
  renderFileRows();
}

function toggleCard(head) {
  head.classList.toggle('collapsed');
  const body = head.nextElementSibling;
  if (body) body.style.display = head.classList.contains('collapsed') ? 'none' : '';
}

// ------------------------------------------------------------------ 原字幕位置 / Logo 遮罩 / 画中画（原版框选交互）
async function onTaskMany(patch) {
  const r = await api('/api/settings', { task: patch });
  if (r.ok) S.settings = r.settings; else toast(r.error || '保存失败', 'err');
  return r;
}
function maskRegionText(t) {
  return (t.mask_region_w > 0 && t.mask_region_h > 0)
    ? `x=${t.mask_region_x}, y=${t.mask_region_y}, w=${t.mask_region_w}, h=${t.mask_region_h}`
    : '未设置';
}
function logoShapesText(t) {
  const n = (t.logo_shapes || []).length;
  return n ? `${n} 个形状（${(t.logo_shapes || []).map(s => (s.type === 'circle' ? '椭圆' : '矩形')).join('、')}）` : '未设置';
}
function pipRegionText(t) {
  const p = t.pip_portrait_has_sel ? `竖版 ${t.pip_portrait_x},${t.pip_portrait_y},${t.pip_portrait_w},${t.pip_portrait_h}` : '竖版 未设置';
  const l = t.pip_landscape_has_sel ? `横版 ${t.pip_landscape_x},${t.pip_landscape_y},${t.pip_landscape_w},${t.pip_landscape_h}` : '横版 未设置';
  return `${p} ｜ ${l}`;
}
function pipMatText(t) {
  const n = (t.pip_materials || []).length;
  return n ? `${n} 个：${(t.pip_materials || []).map(p => p.split('\\').pop()).slice(0, 3).join('、')}${n > 3 ? ' …' : ''}` : '未导入';
}
async function clearMaskRegion() {
  await onTaskMany({ mask_region_x: 0, mask_region_y: 0, mask_region_w: 0, mask_region_h: 0 });
  const el = $('#maskRegionInfo'); if (el) el.textContent = maskRegionText(S.settings.task);
}
async function clearLogoShapes() {
  await onTaskMany({ logo_shapes: [] });
  const el = $('#logoShapeInfo'); if (el) el.textContent = logoShapesText(S.settings.task);
}
async function clearPipMaterials() {
  await onTaskMany({ pip_materials: [] });
  const el = $('#pipMatInfo'); if (el) el.textContent = pipMatText(S.settings.task);
}
function importPipMaterials(kind) {
  pickerMode = { multi: true, kind: kind === 'image' ? 'image' : 'video', cb: null, target: null, key: null, pip: true };
  showBrowser(prevDir || '', true);
}
const apiFileUrl = p => '/api/file?path=' + encodeURIComponent(p);

// 原字幕位置 / 画中画区域框选：在预览画面上拖框，按目标坐标系（字幕=源像素；画中画=1920×1080 / 1080×1920 基准）保存
let rpState = null;
function openRegionPicker(kind, fileIdx) {
  const files = S.files || [];
  if (!files.length) { toast('请先导入视频', 'err'); return; }
  const perFile = (typeof fileIdx === 'number' && files[fileIdx]) ? fileIdx : null;
  const t = S.settings.task;
  let cur = null;
  if (kind === 'mask') {
    const fm = perFile !== null ? files[perFile].mask : null;
    cur = fm ? [fm.x, fm.y, fm.w, fm.h] : [t.mask_region_x, t.mask_region_y, t.mask_region_w, t.mask_region_h];
  } else if (kind === 'pip_portrait') cur = t.pip_portrait_has_sel ? [t.pip_portrait_x, t.pip_portrait_y, t.pip_portrait_w, t.pip_portrait_h] : null;
  else cur = t.pip_landscape_has_sel ? [t.pip_landscape_x, t.pip_landscape_y, t.pip_landscape_w, t.pip_landscape_h] : null;
  rpState = {
    kind, file: files[perFile !== null ? perFile : 0], perFile, vw: 0, vh: 0,
    rect: cur && cur[2] > 0 ? { x: cur[0], y: cur[1], w: cur[2], h: cur[3] } : null,
  };
  const title = (kind === 'mask'
    ? (perFile !== null ? `设置原字幕位置 · ${files[perFile].name}` : '设置原字幕位置')
    : (kind === 'pip_portrait' ? '设置竖版画中画蒙版区域' : '设置横版画中画蒙版区域'));
  const opts = files.map((f, i) => `<option value="${i}" ${i === (perFile !== null ? perFile : 0) ? 'selected' : ''}>${esc(f.name)}</option>`).join('');
  showModal(title, `
    <div class="row" style="gap:10px;align-items:center">
      <span class="hint">预览视频</span>
      <select class="input" id="rpFile" style="max-width:340px">${opts}</select>
      <span class="hint" id="rpInfo"></span>
    </div>
    <div id="rpWrap" style="position:relative;display:inline-block;max-width:100%;margin-top:8px;user-select:none;cursor:crosshair">
      <video id="rpVideo" src="${apiFileUrl(files[0].path)}" muted playsinline style="max-width:100%;max-height:56vh;display:block;background:#000"></video>
      <div id="rpBox" style="position:absolute;border:2px solid #ffd400;background:rgba(255,212,0,.18);display:none;pointer-events:none"></div>
    </div>
    <div class="hint" style="margin-top:8px">在画面上按住鼠标左键拖动框选区域（可先拖视频进度条到有字幕/水印的画面再框）。保存后立即生效。</div>
  `, [
    { t: '清除选区', cls: 'ghost', fn: () => { if (rpState) { rpState.rect = null; drawRpBox(); } } },
    { t: '保存', cls: 'primary', fn: saveRegionPicker },
    { t: '取消', cls: 'ghost', fn: closeModal },
  ]);
  const v = $('#rpVideo'), wrap = $('#rpWrap');
  const basis = () => {
    if (rpState.kind === 'mask') return [rpState.vw || v.videoWidth, rpState.vh || v.videoHeight];
    return rpState.kind === 'pip_portrait' ? [1080, 1920] : [1920, 1080];
  };
  v.addEventListener('loadedmetadata', () => {
    rpState.vw = v.videoWidth; rpState.vh = v.videoHeight;
    $('#rpInfo').textContent = `${v.videoWidth}×${v.videoHeight}`;
    drawRpBox();
  });
  $('#rpFile').onchange = (e) => {
    const idx = +e.target.value;
    rpState.file = files[idx];
    if (rpState.perFile !== null) {
      rpState.perFile = idx;
      const fm = rpState.file.mask;
      rpState.rect = fm ? { ...fm } : null;
      drawRpBox();
    }
    v.src = apiFileUrl(rpState.file.path); v.load();
  };
  let drag = null;
  const pt = ev => {
    const r = v.getBoundingClientRect();
    const cx = Math.max(0, Math.min(r.width, ev.clientX - r.left));
    const cy = Math.max(0, Math.min(r.height, ev.clientY - r.top));
    const [bw, bh] = basis();
    return { x: cx / r.width * bw, y: cy / r.height * bh };
  };
  const upd = (a, b) => {
    rpState.rect = { x: Math.min(a.x, b.x), y: Math.min(a.y, b.y), w: Math.abs(a.x - b.x), h: Math.abs(a.y - b.y) };
    drawRpBox();
  };
  wrap.onmousedown = ev => { if (ev.target !== v) return; drag = pt(ev); upd(drag, drag); ev.preventDefault(); };
  wrap.onmousemove = ev => { if (drag) upd(drag, pt(ev)); };
  window.onmouseup = () => { drag = null; };
  window.onresize = drawRpBox;
  drawRpBox();
}
function drawRpBox() {
  const box = $('#rpBox'), v = $('#rpVideo');
  if (!box || !v || !rpState) return;
  const r = rpState.rect;
  const [bw, bh] = rpState.kind === 'mask' ? [rpState.vw || v.videoWidth, rpState.vh || v.videoHeight] : (rpState.kind === 'pip_portrait' ? [1080, 1920] : [1920, 1080]);
  if (!r || r.w < 1 || r.h < 1 || !bw || !bh) { box.style.display = 'none'; return; }
  box.style.display = 'block';
  box.style.left = (r.x / bw * 100) + '%';
  box.style.top = (r.y / bh * 100) + '%';
  box.style.width = (r.w / bw * 100) + '%';
  box.style.height = (r.h / bh * 100) + '%';
}
async function saveRegionPicker() {
  const st = rpState;
  if (!st || !st.rect || st.rect.w < 2 || st.rect.h < 2) { toast('请先在画面上框选区域', 'err'); return; }
  const r = { x: Math.round(st.rect.x), y: Math.round(st.rect.y), w: Math.round(st.rect.w), h: Math.round(st.rect.h) };
  if (st.kind === 'mask') {
    const f = (S.files || []).find(x => x.path === st.file.path);
    if (f) { f.mask = r; }
    if (st.perFile !== null) {
      // 批量页逐任务区域（原版 ZhiChuTaskItem.HasRegion）：只改这一条任务，不覆盖全局设置
      renderFileRows();
      closeModal();
      toast('已保存该任务的原字幕位置', 'ok');
      return;
    }
    await onTaskMany({ mask_region_x: r.x, mask_region_y: r.y, mask_region_w: r.w, mask_region_h: r.h, mask_original: true });
    renderFileRows();
    const el = $('#maskRegionInfo'); if (el) el.textContent = maskRegionText(S.settings.task);
  } else if (st.kind === 'pip_portrait') {
    await onTaskMany({ pip_portrait_has_sel: true, pip_portrait_x: r.x, pip_portrait_y: r.y, pip_portrait_w: r.w, pip_portrait_h: r.h, use_pip_mask: true });
    const el = $('#pipRegionInfo'); if (el) el.textContent = pipRegionText(S.settings.task);
  } else {
    await onTaskMany({ pip_landscape_has_sel: true, pip_landscape_x: r.x, pip_landscape_y: r.y, pip_landscape_w: r.w, pip_landscape_h: r.h, use_pip_mask: true });
    const el = $('#pipRegionInfo'); if (el) el.textContent = pipRegionText(S.settings.task);
  }
  closeModal();
  toast('区域已保存', 'ok');
}

// Logo 多形状遮罩编辑（矩形 / 椭圆，可叠加多个）
let lmState = null;
function openLogoMaskEditor(fileIdx) {
  const files = S.files || [];
  if (!files.length) { toast('请先导入视频', 'err'); return; }
  const perFile = (typeof fileIdx === 'number' && files[fileIdx]) ? fileIdx : null;
  const t = S.settings.task;
  const srcShapes = perFile !== null ? (files[perFile].logoShapes || []) : (t.logo_shapes || []);
  lmState = {
    file: files[perFile !== null ? perFile : 0], perFile, vw: 0, vh: 0,
    shapes: srcShapes.map(s => ({ type: s.type === 'circle' ? 'circle' : 'rect', x: +s.x, y: +s.y, w: +s.w, h: +s.h })),
  };
  const opts = files.map((f, i) => `<option value="${i}" ${i === (perFile !== null ? perFile : 0) ? 'selected' : ''}>${esc(f.name)}</option>`).join('');
  showModal(perFile !== null ? `设置 Logo 遮罩形状 · ${files[perFile].name}` : '设置 Logo 遮罩形状', `
    <div class="row" style="gap:10px;align-items:center">
      <span class="hint">预览视频</span>
      <select class="input" id="lmFile" style="max-width:280px">${opts}</select>
      <span class="hint">新形状</span>
      <select class="input" id="lmType" style="width:110px"><option value="rect">矩形</option><option value="circle">椭圆/圆形</option></select>
      <span class="hint" id="lmInfo"></span>
    </div>
    <div id="lmWrap" style="position:relative;display:inline-block;max-width:100%;margin-top:8px;user-select:none;cursor:crosshair">
      <video id="lmVideo" src="${apiFileUrl(files[0].path)}" muted playsinline style="max-width:100%;max-height:48vh;display:block;background:#000"></video>
      <div id="lmOverlay" style="position:absolute;left:0;top:0;right:0;bottom:0;overflow:hidden"></div>
    </div>
    <div class="hint" style="margin-top:6px">在画面上按住鼠标拖动画出遮挡形状（形状类型看上方「新形状」）；已画形状列在下方，可微调坐标或删除。</div>
    <div id="lmList" style="margin-top:8px;max-height:150px;overflow:auto"></div>
  `, [
    { t: '保存', cls: 'primary', fn: saveLogoShapes },
    { t: '取消', cls: 'ghost', fn: closeModal },
  ]);
  const v = $('#lmVideo');
  v.addEventListener('loadedmetadata', () => { lmState.vw = v.videoWidth; lmState.vh = v.videoHeight; $('#lmInfo').textContent = `${v.videoWidth}×${v.videoHeight}`; drawLogoShapes(); });
  $('#lmFile').onchange = e => {
    const idx = +e.target.value;
    lmState.file = files[idx];
    if (lmState.perFile !== null) {
      lmState.perFile = idx;
      lmState.shapes = (lmState.file.logoShapes || []).map(s => ({ type: s.type === 'circle' ? 'circle' : 'rect', x: +s.x, y: +s.y, w: +s.w, h: +s.h }));
    } else {
      lmState.shapes = [];
    }
    v.src = apiFileUrl(lmState.file.path); v.load(); drawLogoShapes();
  };
  let drag = null;
  const pt = ev => {
    const r = v.getBoundingClientRect();
    return { x: Math.max(0, Math.min(r.width, ev.clientX - r.left)) / r.width * (lmState.vw || 1),
             y: Math.max(0, Math.min(r.height, ev.clientY - r.top)) / r.height * (lmState.vh || 1) };
  };
  $('#lmWrap').onmousedown = ev => { if (ev.target !== v) return; drag = pt(ev); drag.type = $('#lmType').value; ev.preventDefault(); };
  $('#lmWrap').onmousemove = ev => { if (!drag) return; const p = pt(ev); lmState.preview = { type: drag.type, x: Math.min(drag.x, p.x), y: Math.min(drag.y, p.y), w: Math.abs(drag.x - p.x), h: Math.abs(drag.y - p.y) }; drawLogoShapes(); };
  window.onmouseup = () => {
    if (drag && lmState.preview && lmState.preview.w >= 4 && lmState.preview.h >= 4) lmState.shapes.push(lmState.preview);
    drag = null; lmState.preview = null; drawLogoShapes();
  };
  drawLogoShapes();
}
function drawLogoShapes() {
  const ov = $('#lmOverlay'), v = $('#lmVideo');
  if (!ov || !v || !lmState) return;
  const vw = lmState.vw || 1, vh = lmState.vh || 1;
  const list = lmState.shapes.concat(lmState.preview ? [{ ...lmState.preview, _p: true }] : []);
  ov.innerHTML = list.map((s, i) => {
    const st = `left:${s.x / vw * 100}%;top:${s.y / vh * 100}%;width:${s.w / vw * 100}%;height:${s.h / vh * 100}%;`
      + `position:absolute;${s._p ? 'border:1px dashed #4d9cf5;' : 'border:1px solid #ffd400;background:rgba(255,212,0,.15);'}`
      + (s.type === 'circle' ? 'border-radius:50%;' : '');
    return `<div style="${st}"></div>`;
  }).join('');
  const l = $('#lmList');
  if (l) l.innerHTML = lmState.shapes.length ? lmState.shapes.map((s, i) => `
    <div class="row" style="gap:6px;align-items:center;margin:4px 0">
      <span class="hint" style="width:64px">#${i + 1} ${s.type === 'circle' ? '椭圆' : '矩形'}</span>
      <span class="hint">x</span><input class="input" type="number" style="width:78px" value="${s.x}" onchange="lmEdit(${i},'x',+this.value)">
      <span class="hint">y</span><input class="input" type="number" style="width:78px" value="${s.y}" onchange="lmEdit(${i},'y',+this.value)">
      <span class="hint">w</span><input class="input" type="number" style="width:78px" value="${s.w}" onchange="lmEdit(${i},'w',+this.value)">
      <span class="hint">h</span><input class="input" type="number" style="width:78px" value="${s.h}" onchange="lmEdit(${i},'h',+this.value)">
      <span class="link" style="color:#ff6b6b" onclick="lmDel(${i})">删除</span>
    </div>`).join('') : '<div class="hint">还没有形状：在画面上拖动即可添加。</div>';
}
function lmEdit(i, k, v) { const s = lmState.shapes[i]; if (!s) return; s[k] = Math.max(0, Math.round(v)); if (k === 'w' || k === 'h') s[k] = Math.max(1, s[k]); drawLogoShapes(); }
function lmDel(i) { lmState.shapes.splice(i, 1); drawLogoShapes(); }
async function saveLogoShapes() {
  const shapes = (lmState ? lmState.shapes : []).map(s => ({ type: s.type, x: Math.round(s.x), y: Math.round(s.y), w: Math.round(s.w), h: Math.round(s.h) }));
  if (lmState && lmState.perFile !== null) {
    // 批量页逐任务 Logo 形状：只挂在这条任务上，不覆盖全局设置
    const f = (S.files || []).find(x => x.path === lmState.file.path);
    if (f) { f.logoShapes = shapes; f.logoMask = shapes.length > 0; }
    renderFileRows();
    closeModal();
    toast(shapes.length ? `该任务已保存 ${shapes.length} 个 Logo 遮罩形状` : '该任务已清空 Logo 遮罩形状', 'ok');
    return;
  }
  await onTaskMany({ logo_shapes: shapes, logo_mask: shapes.length > 0 });
  const el = $('#logoShapeInfo'); if (el) el.textContent = logoShapesText(S.settings.task);
  const cb = $('#logoMask'); if (cb) cb.checked = shapes.length > 0;
  closeModal();
  toast(shapes.length ? `已保存 ${shapes.length} 个 Logo 遮罩形状` : '已清空 Logo 遮罩形状', 'ok');
}

function renderFileRows() {
  const tb = $('#fileRows');
  if (!tb) return;
  if (!S.files.length) {
    tb.innerHTML = `<tr><td colspan="10" class="empty">暂无文件，点「导入视频」选择，或直接选一个文件夹批量导入</td></tr>`;
    return;
  }
  tb.innerHTML = S.files.map((f, i) => {
    // 字幕：原版素材行「字幕三选一」= 手动导入SRT【免费】/ 本地识别SRT【免费】/ AI提取SRT【方便】
    const srtCell = `<select class="input" style="width:170px" onchange="subMode(${i}, this.value); this.value=''">
        <option value="">${f.srtPath ? `已识别${f.srtCount ? `（${f.srtCount} 段）` : ''}` : '选择字幕来源'}</option>
        <option value="manual">手动导入SRT【免费】</option>
        <option value="local">本地识别SRT【免费】</option>
        <option value="ai">AI提取SRT【方便】</option>
      </select>
      ${(f.outSrt || f.srtPath) ? `· <span class="link" title="查看 SRT JSON" onclick="showFileJson(${i},'srt')">SRT JSON</span>` : ''}`;
    // 字幕分析：任务跑完后的 gaixie_video.json（原版 RunAnalysisAsync 落盘）
    const anCell = `${f.outGaixie
      ? `<span class="link" title="查看改写分析 JSON（gaixie_video.json）" onclick="showFileJson(${i},'gaixie')">改写 JSON</span>`
      : '待分析'}
      · <span class="link" title="识别该视频的画面（切镜头 → 抽帧 → 多模态识别，原版行内「正在识别画面内容…」）" onclick="recognizeFrames(${i})">画面识别</span>`;
    const maskCell = `${f.mask ? `${f.mask.x},${f.mask.y},${f.mask.w},${f.mask.h}` : '未设置'}
      · <span class="link" title="为该任务框选原字幕位置（逐任务独立）" onclick="openRegionPicker('mask', ${i})">框选</span>`;
    const logoN = (f.logoShapes || []).length;
    const logoCell = `${logoN ? `${logoN} 个形状` : '未设置'}
      · <span class="link" title="为该任务设置 Logo 遮罩形状（逐任务独立）" onclick="openLogoMaskEditor(${i})">形状</span>`;
    return `<tr>
    <td title="${esc(f.path)}">${esc(f.name)}</td>
    <td>${esc(f.codec || '-')}</td>
    <td>${f.dur ? fmtDur(f.dur) : '-'}</td>
    <td>${esc(f.brief || '-')}</td>
    <td>${srtCell}</td>
    <td>${anCell}</td>
    <td>${maskCell}</td>
    <td>${logoCell}</td>
    <td><span class="link" onclick="probeFile(${i})">探测</span> ·
        <span class="link" onclick="removeFile(${i})">移除</span></td>
    <td>${esc(f.status || '待处理')}</td>
  </tr>`;
  }).join('');
}

// 逐任务「识别字幕」：调 /api/recognize 写入字幕缓存，返回 srt.json 路径挂到该任务（提交时作为 per_input.srt_json）
// mode: '' 按设置走 | 'local' 本地识别SRT | 'ai' AI提取SRT
async function recognizeFile(i, silent, mode) {
  const f = S.files[i];
  if (!f) return false;
  if (!silent) { f.status = mode === 'ai' ? 'AI提取字幕中…' : '识别字幕中…'; renderFileRows(); }
  const r = await api('/api/recognize', mode ? { path: f.path, mode } : { path: f.path });
  if (r && r.ok) {
    f.srtPath = r.srt_path;
    f.srtCount = r.count;
    f.status = r.cached ? `已识别（缓存 ${r.count} 段）` : `已识别（${r.count} 段）`;
    if (!silent) { renderFileRows(); toast(`字幕识别完成：${r.count} 段${r.engine ? ' · ' + r.engine : ''}`, 'ok'); }
    return true;
  }
  f.status = '识别失败';
  f.srtPath = '';
  if (!silent) { renderFileRows(); toast((r && r.error) || '字幕识别失败', 'err'); }
  return false;
}

// 素材行「字幕三选一」入口（原版 SubtitleModal：手动导入SRT【免费】/ 本地识别SRT【免费】/ AI提取SRT【方便】）
function subMode(i, mode) {
  if (mode === 'manual') return importSrtFor(i);
  if (mode === 'local' || mode === 'ai') return recognizeFile(i, false, mode);
}
function importSrtFor(i) {
  const f = S.files[i];
  if (!f) return;
  pickerMode = {
    multi: false, kind: 'srt', cb: async (p) => {
      const r = await api('/api/recognize/import', { path: f.path, srt: p });
      if (!r.ok) { f.status = '导入SRT失败'; renderFileRows(); return toast(r.error, 'err'); }
      f.srtPath = r.srt_path; f.srtCount = r.count; f.outSrt = r.srt_path;
      f.status = `已导入SRT（${r.count} 段）`; renderFileRows();
      toast(`SRT 已导入：${r.count} 段`, 'ok');
    }
  };
  showBrowser(prevDir || '', false);
}

// 素材行「画面识别」（原版行内模态「正在识别画面内容…」）：切镜头 → 抽帧 → 多模态识别 → _hua.json
async function recognizeFrames(i) {
  const f = S.files[i];
  if (!f) return;
  f.status = '识别画面中…'; renderFileRows();
  showModal('正在识别画面内容…', `<div class="hint" style="line-height:1.9">
    ${esc(f.name)}<br>切镜头 → 逐镜头抽帧 → 多模态识别画面，长视频较慢，请勿关闭。</div>`);
  const r = await api('/api/tool', { tool: 'frame_recog', files: [f.path], auto_story: false });
  const it = (r && r.items || [])[0] || {};
  if (!r.ok || !it.ok) {
    f.status = '画面识别失败'; renderFileRows();
    showModal('画面识别失败', `<div class="hint red">${esc((r && r.error) || it.error || it.status || '未知错误')}</div>`,
      [{ t: '关闭', cls: 'ghost', fn: closeModal }]);
    return;
  }
  f.huaJson = it.hua || '';
  f.status = `画面识别完成（${it.count} 段）`; renderFileRows();
  showModal('画面识别完成 · ' + f.name, `<div class="hint">${it.count} 段画面
    ${it.url ? ` · <a class="link" href="${esc(it.url)}" target="_blank">_hua.json</a>` : ''}</div>`,
    [{ t: '关闭', cls: 'ghost', fn: closeModal }]);
}

// 查看 srt.json / gaixie_video.json（原版 DialogHelper.ShowJsonViewer 的等价实现）
async function showFileJson(i, which) {
  const f = S.files[i];
  if (!f) return;
  const p = which === 'gaixie' ? f.outGaixie : (f.outSrt || f.srtPath);
  if (!p) { toast('还没有可查看的 JSON（任务跑完后才会生成改写 JSON）', 'err'); return; }
  try {
    const res = await fetch('/api/file?path=' + encodeURIComponent(p));
    const text = await res.text();
    if (!res.ok) { toast('读取失败：' + text.slice(0, 80), 'err'); return; }
    showModal(which === 'gaixie' ? `改写分析 JSON · ${f.name}` : `字幕 SRT JSON · ${f.name}`,
      `<div class="hint" style="margin-bottom:6px;word-break:break-all">${esc(p)}</div>
       <pre style="max-height:58vh;overflow:auto;white-space:pre-wrap;word-break:break-all;background:#111;border:1px solid #2b2b2b;border-radius:6px;padding:10px;font-size:12px;line-height:1.5;margin:0">${esc(text)}</pre>`,
      [{ t: '关闭', cls: 'ghost', fn: closeModal }]);
  } catch (e) { toast('读取失败', 'err'); }
}

// 测试扫光 / 测试画中画（原版批量页 TestSweepBtn_Click / TestPipMaskBtn_Click）
async function testFx(kind) {
  const files = S.files || [];
  if (!files.length) { toast('请先导入视频', 'err'); return; }
  showModal(kind === 'sweep' ? '测试扫光' : '测试画中画', '<div class="hint">正在用第一个视频的前 5 秒生成预览…</div>', [{ t: '关闭', cls: 'ghost', fn: closeModal }]);
  const r = await api('/api/test_fx', { path: files[0].path, kind, seconds: 5 });
  if (!r || !r.ok) { closeModal(); toast((r && r.error) || '生成预览失败', 'err'); return; }
  showModal(kind === 'sweep' ? `扫光效果预览（前 5 秒）· ${files[0].name}` : `画中画效果预览（前 5 秒）· ${files[0].name}`,
    `<video src="${r.url}" controls autoplay playsinline style="max-width:100%;max-height:62vh;display:block;background:#000;border-radius:6px"></video>
     <div class="hint" style="margin-top:6px">按当前设置生成：${kind === 'sweep' ? '扫光' : '画中画蒙版（素材 + 羽化区域）'}；仅预览，不影响正式成片。</div>`,
    [{ t: '关闭', cls: 'ghost', fn: closeModal }]);
}

// ------------------------------------------------------------------ 常用工具
const TOOLS = [
  { g: '自媒体相关', items: [
    { n: '批量提取无水印视频', d: '粘贴视频分享链接，批量解析并下载无水印视频', c: 'blue', ic: '⤓', k: 'dl' },
    { n: '批量提取短视频文案', d: '导入短视频，批量提取其中的文案并导出 TXT 文件', c: 'green', ic: '▤', k: 'text' },
    { n: '批量提取视频字幕', d: '导入视频，批量识别语音并生成 SRT 字幕或 TXT 文本', c: 'cyan', ic: '▣', k: 'sub' },
    { n: '批量无痕处理移动水印', d: '导入视频，AI 无痕去除画面中的移动水印及字幕', c: 'yellow', ic: '⌗', k: 'wm' },
    { n: '三联图封面制作', d: '导入 16:9 封面图，一键裁剪为三张 3:4 抖音封面', c: 'purple', ic: '▥', k: 'triple' },
    { n: '批量对视频进行画质增强', d: '导入多个视频，AI 批量进行画质增强处理', c: 'purple', ic: '◈', k: 'qual' },
    { n: '批量压缩视频', d: '短边压到 480p、AAC 96k，硬件编码优先，体积大幅缩小', c: 'cyan', ic: '⤵', k: 'compress' },
    { n: '批量视频转码', d: '统一转成 H.264（音频原样保留），解决播放器不兼容', c: 'blue', ic: '⇄', k: 'transcode' },
    { n: '批量重命名文件', d: '清理文件名（去话题串、空格、特殊符号），可选 AI 改标题', c: 'yellow', ic: '✍', k: 'rename' },
    { n: '图片生成口播视频', d: '一张人物图 + 一段音频，生成数字人口播视频（标准版/高清版）', c: 'purple', ic: '☺', k: 'lipimg' },
    { n: '视频对口型', d: '人物口播视频 + 一段音频，生成口型对齐的新视频', c: 'cyan', ic: '☻', k: 'lipvideo' }
  ]},
  { g: '短剧相关', items: [
    { n: '批量合并多部短剧', d: '导入多个短剧文件夹，按集数顺序自动合并为整部视频', c: 'purple', ic: '⧉', k: 'mergebatch' },
    { n: '视频信息提取', d: '检查识别缓存，把视频与字幕/画面/剧情缓存一起导出', c: 'green', ic: 'ⓘ', k: 'vinfo' },
    { n: '消重专家', d: '随机缩放/变速/色相/帧率 + 同码率重编码，逐文件参数都不同', c: 'red', ic: '⧗', k: 'dedupexpert' },
    { n: '批量视频去重', d: '亮度/对比/饱和/锐化/缩放/旋转/镜像/帧率逐段随机 + 固定或倍率码率', c: 'blue', ic: '⧈', k: 'dedup' },
    { n: '短剧生成开头', d: '导入正片，AI 生成狗血开头解说剧本并拼接导出剪映', c: 'blue', ic: '❝', k: 'opening' },
    { n: '短剧 AI 对话', d: '导入短剧，与 AI 对话分析剧情、台词与解说思路', c: 'green', ic: '✉', k: 'chat' },
    { n: '导出剪映草稿', d: '扫描剪映草稿目录，把草稿主轨道片段逐段导出为 mp4', c: 'green', ic: '⇱', k: 'jyexport' },
    { n: '短剧批量解析', d: '导入多集短剧，批量做画面识别，生成场景组 _duanju_scene.json', c: 'purple', ic: '❖', k: 'djparse' }
  ]},
  { g: 'AI相关', items: [
    { n: '文案改写', d: '把原始台词改写成可直接朗读的解说稿', c: 'blue', ic: '✎', k: 'rewrite' },
    { n: 'AI 生成标题', d: '根据文案生成带钩子的短视频标题', c: 'green', ic: '★', k: 'title' },
    { n: '字幕分行', d: '按「字幕最多字数」把长文案切成一句一行', c: 'cyan', ic: '≡', k: 'split' },
    { n: '反推视频提示词', d: '导入视频，AI 反推可直接复用的视频生成提示词', c: 'purple', ic: '↺', k: 'revprompt' },
    { n: 'AI 生成图片', d: '输入画面描述，按所选比例生成图片（走 AI模型配置里的生图通道）', c: 'green', ic: '🖼', k: 'aiimg' },
    { n: 'AI 生成视频', d: '输入画面描述生成视频（需厂商视频生成通道，未接入时给出提示）', c: 'purple', ic: '🎞', k: 'aivideo' },
    { n: '帧识别', d: '导入视频，切镜头后逐镜头抽帧识别画面，生成 _hua.json（可选背景与剧情）', c: 'cyan', ic: '▦', k: 'framerec' }
  ]}
];

function renderTools() {
  $('#view').innerHTML = TOOLS.map(g => `
    <div class="tool-group">
      <h2>${g.g}</h2>
      <div class="tool-grid">
        ${g.items.map(t => `<div class="tool-card">
          <div class="ic" style="background:${icBg(t.c)};color:${icFg(t.c)}">${t.ic}</div>
          <h4>${t.n}</h4><p>${t.d}</p>
          <button class="btn ${t.c}" onclick="useTool('${t.k}','${t.n}')">使用</button>
        </div>`).join('')}
      </div>
    </div>`).join('');
}
function icBg(c) {
  return { blue: '#14263e', green: '#13291c', cyan: '#0d2b31', yellow: '#33270c', purple: '#221a3a', red: '#33181a' }[c] || '#242424';
}
function icFg(c) {
  return { blue: '#4d9cf5', green: '#3ddc84', cyan: '#3ad9e8', yellow: '#f0b83c', purple: '#9d7bff', red: '#ff6b6b' }[c] || '#bbb';
}

// ------------------------------------------------------------------ AI 模型配置
function renderAiModel() {
  const m = S.settings.models;
  const rows = [
    ['search_bg', '联网搜索背景信息'], ['plot', '分析剧情'], ['script', '生成文案'],
    ['match_shot', '匹配画面'], ['find_shot', '寻找画面'], ['huazi_sfx', '匹配花字音效'],
    ['rewrite_analysis', '一键改写分析'], ['translate', '翻译模型'], ['video_analysis', '视频画面分析模型']
  ];
  $('#view').innerHTML = `
  <div class="setting-wrap">
    <div class="setting-title">AI模型配置</div>
    <div class="setting-sub">为每个功能模块单独指定 AI 模型，修改后即时生效。</div>
    <div class="setting-panel" style="margin-bottom:14px">
      <div class="model-row">
        <span class="name">接口地址</span>
        <input class="input" id="apiBase" value="${esc(S.settings.api_base)}" placeholder="https://api.openlux.ai/v1">
      </div>
      <div class="model-row">
        <span class="name">API Key</span>
        <input class="input" id="apiKey" type="password" value="${esc(S.settings.api_key)}" placeholder="sk-...">
        <button class="btn ghost" onclick="toggleKey()">显示</button>
      </div>
      <div class="row" style="margin-top:10px;align-items:center;gap:12px">
        <button class="btn ghost" onclick="saveApiKey()">保存地址与 Key</button>
        <button class="btn primary" onclick="testAiConn()">测试连接</button>
        <button class="btn ghost" onclick="pullModels()">拉取模型列表</button>
        <span class="hint" id="aiTestOut" style="flex:1"></span>
      </div>
      <div class="hint" style="margin-top:8px">任意 OpenAI 兼容中转都可以用（例：https://api.openlux.ai/v1）。模型名直接填中转支持的模型，如 gpt-5.5-pro、deepseek-chat。</div>
    </div>
    <div class="setting-panel">
      ${rows.map(([k, n]) => `<div class="model-row">
        <span class="name">${n}</span>
        <input class="input" id="m_${k}" value="${esc(m[k].model)}">
        <button class="btn ghost" onclick="switchModel('${k}')">切换模型</button>
      </div>`).join('')}
      <div class="row" style="margin-top:14px">
        <button class="btn primary" style="padding:0 30px" onclick="saveModels()">保存配置</button>
        <span class="hint" style="margin-left:12px">修改后即时生效；文案改写/标题生成都走这里的「生成文案」模型</span>
      </div>
    </div>
  </div>`;
}
function switchModel(k) {
  const cur = $('#m_' + k).value;
  const v = prompt('输入模型名（当前：' + cur + '）\n例如 deepseek-chat / qwen-max / gpt-4o-mini', cur);
  if (v) $('#m_' + k).value = v.trim();
}
async function saveModels() {
  const keys = ['search_bg', 'plot', 'script', 'match_shot', 'find_shot', 'huazi_sfx', 'rewrite_analysis', 'translate', 'video_analysis'];
  const models = {};
  keys.forEach(k => models[k] = { label: '', model: $('#m_' + k).value.trim() });
  const r = await api('/api/settings', { models });
  if (r.ok) { S.settings = r.settings; toast('模型配置已保存', 'ok'); } else toast(r.error || '保存失败', 'err');
}

// ------------------------------------------------------------------ 配音管理
function renderVoice() {
  const s = S.settings, t = s.task;
  const list = platformVoices(t.voice_platform);
  $('#view').innerHTML = `
  <div class="setting-sub" style="margin:0 0 12px">选择配音方式与配音员，输入文案一键生成配音。</div>
  <div class="voice-wrap">
    <div>
      <div class="panel">
        <div class="row" style="margin:0">
          <span style="color:#b8b8b8;font-size:13px">配音方式</span>
          <select class="input" style="flex:1" onchange="switchVoicePlatform(this.value)">
            ${VOICE_PLATFORMS.map(([v, n]) => `<option value="${esc(v)}" ${t.voice_platform === v ? 'selected' : ''}>${esc(n)}</option>`).join('')}
          </select>
        </div>
        <div class="hint" style="margin:10px 0 0;line-height:1.7">${platformHint(t.voice_platform)}</div>
        <div style="margin-top:10px"><span class="link" onclick="voiceParams()">参数配置 ⌄</span></div>
      </div>

      <div class="panel" style="margin-top:12px">
        <h3>配音员 <span class="hint">收藏的排前面</span></h3>
        <input class="input" placeholder="输入配音员名字搜索" style="width:100%" oninput="filterVoice(this.value)">
        <div class="voice-list" id="voiceList">
          ${favFirst(list).map(v => voiceItem(v, t.voice_name)).join('') || '<div class="hint">未加载到配音员列表</div>'}
        </div>
      </div>
    </div>

    <div>
      <div class="panel">
        <h3>配音文案</h3>
        <textarea class="input" id="ttsText" style="width:100%;height:398px" placeholder="粘贴或输入要配音的文案，一句一行最好"></textarea>
        <div style="margin-top:14px">
          <h3>配音参数</h3>
          <div class="row"><label class="k">语速</label><div class="grow">${slider('spd', 0.5, 2, 0.05, t.speed, "onTask('speed', this.valueAsNumber)")}</div></div>
          <div class="row"><label class="k">语调</label><div class="grow">${slider('pit', 0.5, 2, 0.05, t.pitch, "onTask('pitch', this.valueAsNumber)")}</div></div>
          <div class="row"><label class="k">音量</label><div class="grow">${slider('vol', 0.2, 2, 0.05, t.volume, "onTask('volume', this.valueAsNumber)")}</div></div>
        </div>
        <button class="btn grad wide" style="margin-top:14px" onclick="genVoice()">生成配音</button>
        <div class="status-line" id="ttsStatus">就绪</div>
      </div>
    </div>

    <div>
      <div class="panel" style="display:flex;flex-direction:column;height:100%">
        <h3>配音记录 <span class="hint" id="recCount">(0)</span></h3>
        <div class="rec-list" id="recList"><div class="rec-empty">暂无音频文件</div></div>
        <button class="btn red-outline wide" style="margin-top:10px" onclick="clearRecs()">清除历史音频</button>
      </div>
    </div>
  </div>`;
}

function isEdgePlatform(p) {
  return !!p && (p.includes('微软') || p.toLowerCase().includes('edge'));
}
function isCloudClonePlatform(p) {
  return !!p && (p.includes('云端') || p.toLowerCase().includes('cloud'));
}
function isAliyunPlatform(p) {
  return !!p && !isCloudClonePlatform(p) && (p.includes('阿里') || p.toLowerCase().includes('aliyun'));
}
function isTencentPlatform(p) {
  return !!p && (p.includes('腾讯') || p.toLowerCase().includes('tencent'));
}
// 取当前配音方式的音色表（原版每个平台各一份，不能串用 code）
function platformVoices(p) {
  if (isEdgePlatform(p)) return S.edgeVoices || [];
  if (isCloudClonePlatform(p)) return S.cloudCloneVoices || [];
  if (isAliyunPlatform(p)) return S.aliyunVoices || [];
  if (isTencentPlatform(p)) return S.tencentVoices || [];
  if (isLocalClonePlatform(p)) return S.cloneVoices || [];
  return S.voices || [];
}
// 各平台说明（文案与原版配音页一致：只讲通道与凭据，不再标示「未接入」）
function platformHint(p) {
  if (isEdgePlatform(p)) return '微软 Edge「大声朗读」在线配音：免 Key、免登录，10 个中文音色（含方言），每句 2 秒内合成。（本版新增平台，原版没有）';
  if (isCloudClonePlatform(p)) return '阿里云端声音克隆：走算力平台 cosyvoice-v3.5-plus，需在「参数配置」填平台 Key 与克隆 voice_id。';
  if (isAliyunPlatform(p)) return '阿里云 NLS 语音合成：需在「参数配置」填 AccessKeyId / AccessKeySecret / Appkey，音色表与原版 149 个一致。';
  if (isTencentPlatform(p)) return '腾讯云语音合成：需在「参数配置」填 SecretId / SecretKey，音色表与原版 60 个一致。';
  if (isLocalClonePlatform(p)) return '本地 CosyVoice2 克隆，需指定 3~10 秒参考音（本机识别 + 克隆，不花钱）；服务没起会自动拉起。';
  return '豆包语音合成 2.0（原版同一条单向流式通道、同 85 个音色），仅需配置火山 APIKey。';
}
function isLocalClonePlatform(p) {
  return !!p && (p.toLowerCase().includes('cosy') || p.includes('克隆'));
}

// 切换配音方式：除了存平台，还要把音色切到该平台的第一项，否则 code 会串平台
async function switchVoicePlatform(p) {
  const list = platformVoices(p);
  const cur = (S.settings.task.voice_code || '').trim();
  const stillValid = list.some(v => v.code === cur);
  const patch = { voice_platform: p };
  if (list.length && !stillValid) {
    patch.voice_name = list[0].name;
    patch.voice_code = list[0].code;
  }
  const r = await api('/api/settings', { task: patch });
  if (r.ok) S.settings = r.settings; else toast(r.error, 'err');
  go('voice');
}

function voiceItem(v, sel) {
  const fav = (S.settings.fav_voices || []).includes(v.name);
  return `<div class="voice-item ${v.name === sel ? 'sel' : ''}" onclick="chooseVoice('${esc(v.name)}')">
    <div style="flex:1;min-width:0">
      <div class="vn">${esc(v.name)}</div>
      <div class="vd">${esc(v.desc)}</div>
    </div>
    <div class="act">
      <span title="试听（本地预置样音）" onclick="event.stopPropagation();tryVoice('${esc(v.name)}')">▶</span>
      <span class="fav ${fav ? 'on' : ''}" title="${fav ? '取消收藏' : '收藏'}" onclick="event.stopPropagation();toggleFav('${esc(v.name)}')">♥</span>
    </div>
  </div>`;
}

/// 收藏（原版 `PeiyinFav`）：写回 settings.fav_voices，收藏的排在列表最前
async function toggleFav(name) {
  const cur = (S.settings.fav_voices || []).slice();
  const i = cur.indexOf(name);
  if (i >= 0) cur.splice(i, 1); else cur.push(name);
  const r = await api('/api/settings', { favVoices: cur });
  if (!r.ok) return toast(r.error, 'err');
  S.settings = r.settings;
  go('voice');
}
/// 收藏优先排序（原版列表「收藏的排前面」）
function favFirst(list) {
  const fav = S.settings.fav_voices || [];
  return list.slice().sort((a, b) => (fav.includes(b.name) ? 1 : 0) - (fav.includes(a.name) ? 1 : 0));
}

function filterVoice(q) {
  const src = platformVoices(S.settings.task.voice_platform);
  const list = src.filter(v => !q || v.name.includes(q) || v.code.includes(q));
  $('#voiceList').innerHTML = favFirst(list).map(v => voiceItem(v, S.settings.task.voice_name)).join('');
}
function chooseVoice(name) {
  const src = platformVoices(S.settings.task.voice_platform);
  const v = src.find(x => x.name === name);
  onTask('voice_name', name);
  if (v) onTask('voice_code', v.code);
  $$('.voice-item').forEach(e => e.classList.toggle('sel', e.querySelector('.vn').textContent === name));
}

// ---------------------------------------------- 任务页通用「选择配音员」按钮 + 面板
// 原版 7 个任务页统一是「选择配音员」按钮 + 内嵌面板：配音方式下拉 / 搜索 / 配音员列表 /
// 语速·语调·音量 / 取消·确认。选定后写回 S.settings.task，导出时后端按 voice_platform 分发。
// [存盘值, 显示名]：与原版「配音方式」下拉一致（火山 / 阿里 / 腾讯 / 本地CosyVoice2克隆 / 云端阿里克隆）。
// 存盘值保持历史写法不变，避免老配置失效。微软是本版新增平台，原版没有。
const VOICE_PLATFORMS = [
  ['火山配音', '火山配音'],
  ['阿里配音', '阿里配音'],
  ['腾讯配音', '腾讯配音'],
  ['本机 CosyVoice', '本地CosyVoice2克隆'],
  ['云端阿里克隆', '云端阿里克隆'],
  ['微软在线配音', '微软在线配音（本版新增）']
];
const VOICE_LABELS = Object.fromEntries(VOICE_PLATFORMS.map(([v, n]) => [v, n]));
function voicePlatformLabel(p) { return VOICE_LABELS[p] || p || ''; }
let VPK = { q: '', sel: null };

function voiceBtnHtml() {
  const t = S.settings.task;
  const n = (t.voice_name || '').trim();
  return `<button class="btn ghost" onclick="openVoicePicker()">选择配音员</button>
    <span class="hint" style="margin-left:8px">${n ? esc(n + ' · ' + voicePlatformLabel(t.voice_platform)) : '未选择配音员'}</span>`;
}

function openVoicePicker() { VPK.q = ''; VPK.sel = null; vpRender(); }

function vpList() {
  const t = S.settings.task;
  const src = platformVoices(t.voice_platform);
  return favFirst(src.filter(v => !VPK.q || (v.name || '').includes(VPK.q) || (v.code || '').includes(VPK.q)));
}

function vpRowsHtml() {
  const cur = VPK.sel || (S.settings.task.voice_name || '').trim();
  const rows = vpList().map(v => `<div class="voice-item ${v.name === cur ? 'sel' : ''}" onclick="vpChoose('${esc(v.name)}')">
      <div style="flex:1;min-width:0"><div class="vn">${esc(v.name || '')}</div><div class="vd">${esc(v.desc || '')}</div></div>
      <div class="act"><span title="试听" onclick="event.stopPropagation();tryVoice('${esc(v.name)}')">▶</span></div>
    </div>`).join('');
  return rows || '<div class="hint">未加载到配音员列表</div>';
}

function vpRender() {
  const t = S.settings.task;
  showModal('选择配音员', `
    <div class="row"><label class="k">配音方式</label>
      <select class="input" style="width:200px" onchange="vpPlatform(this.value)">
        ${VOICE_PLATFORMS.map(([v, n]) => `<option value="${esc(v)}" ${t.voice_platform === v ? 'selected' : ''}>${esc(n)}</option>`).join('')}
      </select>
      <span class="hint">参数与试听在「配音管理」页</span></div>
    <div class="row"><label class="k">搜索</label>
      <input class="input grow" placeholder="输入配音员名字搜索" oninput="VPK.q=this.value; document.getElementById('vpList').innerHTML=vpRowsHtml()"></div>
    <div class="voice-list" id="vpList" style="max-height:300px;overflow:auto">${vpRowsHtml()}</div>
    <div class="row"><label class="k">语速</label><div class="grow">${slider('vpSpd', 0.5, 2, 0.05, t.speed, "onTask('speed', this.valueAsNumber)")}</div></div>
    <div class="row"><label class="k">语调</label><div class="grow">${slider('vpPit', 0.5, 2, 0.05, t.pitch, "onTask('pitch', this.valueAsNumber)")}</div></div>
    <div class="row"><label class="k">音量</label><div class="grow">${slider('vpVol', 0.2, 2, 0.05, t.volume, "onTask('volume', this.valueAsNumber)")}</div></div>
    <div class="row" style="justify-content:flex-end">
      <button class="btn ghost" onclick="closeModal()">取消</button>
      <button class="btn primary" onclick="vpConfirm()">确认</button></div>`);
}

function vpChoose(name) {
  const v = vpList().find(x => x.name === name);
  VPK.sel = name;
  onTask('voice_name', name);
  if (v && v.code) onTask('voice_code', v.code);
  const box = document.getElementById('vpList');
  if (box) box.innerHTML = vpRowsHtml();
}

async function vpPlatform(p) {
  const list = platformVoices(p);
  const cur = (S.settings.task.voice_code || '').trim();
  const patch = { voice_platform: p };
  if (list.length && !list.some(v => v.code === cur)) {
    patch.voice_name = list[0].name;
    patch.voice_code = list[0].code;
  }
  const r = await api('/api/settings', { task: patch });
  if (!r.ok) return toast(r.error, 'err');
  S.settings = r.settings; VPK.q = ''; VPK.sel = null; vpRender();
}

function vpConfirm() { closeModal(); go(S.current); }
// 试听：与原版一致——先取本地预置样音（PeiYinDemo\<平台>\<code>.mp3），命中就秒播；
// 没有样音才现场合成（并在状态栏说明），不做无声失败。
async function tryVoice(name) {
  setStatus('正在试听…');
  const r = await api('/api/tts', { text: '这是配音试听，效果自然不自然听了就知道。', voice: name });
  if (!r.ok) { setStatus('试听失败'); toast(r.error, 'err'); return; }
  const a = new Audio(r.url);
  a.play();
  addRec(r.url, name);
  setStatus(r.local
    ? '试听完成 · 本地预置样音（原版同款）· ' + Math.round((r.bytes || 0) / 1024) + ' KB'
    : '试听完成 · 现场合成 · ' + Math.round(r.bytes / 1024) + ' KB · ' + r.ms + ' ms');
}
// 强制走合成（本地没有样音、或想听自己配的语速语气时用）
async function tryVoiceSynth(name) {
  setStatus('正在合成试听…');
  const r = await api('/api/tts', { text: '这是配音试听，效果自然不自然听了就知道。', voice: name, force_synth: true });
  if (!r.ok) { setStatus('试听失败'); toast(r.error, 'err'); return; }
  new Audio(r.url).play();
  addRec(r.url, name);
  setStatus('试听完成 · 现场合成 · ' + Math.round(r.bytes / 1024) + ' KB · ' + r.ms + ' ms');
}
async function genVoice() {
  const text = $('#ttsText').value.trim();
  if (!text) { toast('请先输入配音文案', 'err'); return; }
  const btn = document.querySelector('#view button[onclick="genVoice()"]');
  if (btn && btn.disabled) return;
  if (btn) { btn.disabled = true; btn.dataset.old = btn.textContent; btn.textContent = '生成中…'; }
  setStatus('正在生成配音…（本机 CosyVoice 每句约 30~120 秒）');
  let okCount = 0, lastUrl = '';
  try {
    const lines = await api('/api/tool', { tool: 'split_lines', text, max_chars: S.settings.jianying.sub_max_chars });
    const arr = lines.lines || [text];
    for (const line of arr) {
      setStatus(`正在生成第 ${okCount + 1}/${arr.length} 句：${line.slice(0, 18)}…`);
      const r = await api('/api/tts', { text: line });
      if (r.ok) {
        okCount++; lastUrl = r.url;
        // 每句成功就先落进记录，不必等全部跑完
        addRec(r.url, S.settings.task.voice_name, line);
      } else { toast(r.error, 'err'); break; }
      setStatus(`已生成 ${okCount}/${arr.length} 句`);
    }
    setStatus(lastUrl ? `生成完成：${okCount}/${arr.length} 句` : '未生成任何音频');
    if (lastUrl) toast(`配音完成：${okCount} 句`, 'ok');
  } finally {
    if (btn) { btn.disabled = false; btn.textContent = btn.dataset.old || '生成配音'; }
  }
}
function setStatus(t) { const e = $('#ttsStatus'); if (e) e.textContent = t; }

// 任何前端异常都要让用户看见，不允许"点了没反应"
window.addEventListener('error', e => toast('脚本异常：' + (e.message || e.error), 'err'));
window.addEventListener('unhandledrejection', e => toast('请求异常：' + (e.reason && e.reason.message || e.reason), 'err'));

// 本机服务（字幕识别 / 配音）：状态 + 一键启动
async function svcStatus() {
  const r = await api('/api/service', { action: 'status' });
  return r;
}
async function startSvc(name, label) {
  toast(`正在启动${label}…首次加载模型可能要 30~90 秒，这里会自动更新状态`);
  const r = await api('/api/service', { action: 'start', name });
  if (!r.ok) { toast(`${label}启动失败：${r.error || ''}`, 'err'); return r; }
  // 后端已立即返回，端口就绪靠轮询
  for (let i = 0; i < 60; i++) {
    await new Promise(res => setTimeout(res, 3000));
    const st = await svcStatus();
    if (st && st[name] && st[name].open) { toast(`${label}已就绪（:${r.port}）`, 'ok'); refreshSvcState(st); return r; }
  }
  toast(`${label}180 秒内未就绪，模型可能还在加载，稍后点「测试」再看`, 'err');
  return r;
}
function addRec(url, voice, lineText) {
  const box = $('#recList');
  if (!box) return;
  const empty = box.querySelector('.rec-empty');
  if (empty) empty.remove();
  const d = document.createElement('div');
  d.className = 'rec-item';
  d.innerHTML = `<div style="flex:1;min-width:0"><div>${esc(voice)}</div>
    <div class="hint">${new Date().toLocaleTimeString()}${lineText ? ' · ' + esc(lineText.slice(0, 16)) : ''}</div></div><audio controls src="${url}"></audio>`;
  box.prepend(d);
  $('#recCount').textContent = `(${box.querySelectorAll('.rec-item').length})`;
}
function clearRecs() {
  const box = $('#recList');
  box.innerHTML = '<div class="rec-empty">暂无音频文件</div>';
  $('#recCount').textContent = '(0)';
  toast('已清除记录（磁盘文件保留在 work/tts）');
}
function voiceParams() {
  const s = S.settings;
  showModal('配音参数配置', `
    <div class="row"><label class="k">火山 APIKey</label><input class="input grow" id="vKey" value="${esc(s.volcano_tts_api_key || '')}" placeholder="豆包语音 2.0 的 X-Api-Key（原版 Config/huoshan.txt 的 ApiKey）"></div>
    <div class="row"><label class="k">火山 U_id</label><input class="input grow" id="vUid" value="${esc(s.volcano_tts_uid || '')}" placeholder="可留空，留空用 AppID 兜底"></div>
    <div class="row"><label class="k">火山 AppID</label><input class="input grow" id="vApp" value="${esc(s.volcano_tts_app_id)}"></div>
    <div class="row"><label class="k">火山 Token</label><input class="input grow" id="vTok" value="${esc(s.volcano_tts_token)}"></div>
    <div class="row"><label class="k">Cluster</label><input class="input grow" id="vClu" value="${esc(s.volcano_cluster || 'volcano_tts')}"></div>
    <div class="hr"></div>
    <div class="row"><label class="k">本机配音地址</label><input class="input grow" id="vUrl" value="${esc(s.tts_url)}">
      <button class="btn ghost" onclick="testService('tts')">测试</button>
      <button class="btn blue" onclick="startSvc('cosyvoice','本机配音服务')">启动</button></div>
    <div class="row"><label class="k">参考音 wav</label><input class="input grow" id="vRef" value="${esc(s.voice_ref_wav || '')}" placeholder="3~10 秒干净人声"><button class="btn ghost" onclick="pickFileInto('vRef',false,[])">选择</button></div>
    <div class="row"><label class="k">样音目录</label><input class="input grow" id="vSmp" value="${esc(s.voice_sample_dir || '')}" placeholder="原版运行目录下的 PeiYinDemo，留空自动在程序目录找"><button class="btn ghost" onclick="pickDir('vSmp',null,'voice_sample_dir')">浏览</button></div>
    <div class="hr"></div>
    <div class="row"><label class="k">阿里 AK ID</label><input class="input grow" id="vAliId" value="${esc(s.aliyun_access_key_id || '')}" placeholder="原版 Config/aliyun.txt 的 AccessKeyId"></div>
    <div class="row"><label class="k">阿里 AK 密钥</label><input class="input grow" id="vAliSec" value="${esc(s.aliyun_access_key_secret || '')}" placeholder="AccessKeySecret（换 Token 用，HMAC-SHA1）"></div>
    <div class="row"><label class="k">阿里 Appkey</label><input class="input grow" id="vAliApp" value="${esc(s.aliyun_nls_appkey || '')}" placeholder="NLS 项目 appkey（合成用）"></div>
    <div class="hr"></div>
    <div class="row"><label class="k">腾讯 SecretId</label><input class="input grow" id="vTenId" value="${esc(s.tencent_secret_id || '')}" placeholder="原版 Config/tencent.txt 的 SecretId"></div>
    <div class="row"><label class="k">腾讯 SecretKey</label><input class="input grow" id="vTenKey" value="${esc(s.tencent_secret_key || '')}" placeholder="SecretKey（TC3-HMAC-SHA256 签名）"></div>
    <div class="hr"></div>
    <div class="row"><label class="k">克隆网关</label><input class="input grow" id="vClBase" value="${esc(s.clone_api_base || '')}" placeholder="留空用原版 https://api.xinruiai.cn"></div>
    <div class="row"><label class="k">克隆 Key</label><input class="input grow" id="vClKey" value="${esc(s.clone_api_key || '')}" placeholder="算力平台 Key"></div>
    <div class="row"><label class="k">克隆模型</label><input class="input grow" id="vClModel" value="${esc(s.clone_model_code || 'cosyvoice-v3.5-plus')}" placeholder="cosyvoice-v3.5-plus"></div>
    <div class="row"><label class="k">克隆 voice_id</label><input class="input grow" id="vClVoice" value="${esc(s.clone_voice_id || '')}" placeholder="云端克隆出来的声音 ID，留空则用当前音色 code"></div>
    <div class="hint">火山配音：填 APIKey 走豆包语音 2.0（与原版同一条通道、同音色），旧的 AppID/Token 只在没填 APIKey 时兜底。试听优先播本地预置样音（原版同款），没有才现场合成。</div>
  `, [
    { t: '保存', cls: 'primary', fn: async () => {
        const patch = {
          volcanoTtsAppId: $('#vApp').value.trim(), volcanoTtsToken: $('#vTok').value.trim(),
          volcanoCluster: $('#vClu').value.trim(), ttsUrl: $('#vUrl').value.trim(),
          volcanoTtsApiKey: $('#vKey').value.trim(), volcanoTtsUid: $('#vUid').value.trim(),
          voiceSampleDir: $('#vSmp').value.trim(),
          aliyunAccessKeyId: $('#vAliId').value.trim(), aliyunAccessKeySecret: $('#vAliSec').value.trim(),
          aliyunNlsAppkey: $('#vAliApp').value.trim(),
          tencentSecretId: $('#vTenId').value.trim(), tencentSecretKey: $('#vTenKey').value.trim(),
          cloneApiBase: $('#vClBase').value.trim(), cloneApiKey: $('#vClKey').value.trim(),
          cloneModelCode: $('#vClModel').value.trim(), cloneVoiceId: $('#vClVoice').value.trim()
        };
        const r = await api('/api/settings', patch);
        const r2 = await api('/api/config', { voice_ref_wav: $('#vRef').value.trim() });
        if (r.ok) { S.settings = r.settings; closeModal(); toast('参数已保存', 'ok'); }
        else toast(r.error, 'err');
      } }
  ]);
}

// ------------------------------------------------------------------ 导出剪映配置
function renderJianyingCfg() {
  const jy = S.settings.jianying;
  $('#view').innerHTML = `
  <div class="setting-wrap">
    <div class="setting-title">配置剪映导出设置模板</div>
    <div class="setting-sub">配置导出参数，保存为默认模板</div>
    <div class="setting-panel">
      <div class="row">
        <label class="k" style="width:74px">剪映目录</label>
        <input class="input grow" id="jyDir" value="${esc(jy.jianying_dir)}">
        <button class="btn ghost" onclick="pickDir('jyDir',null,'jianying_dir')">浏览</button>
      </div>
      <div class="row"><span class="link" style="margin-left:74px" onclick="jyHelp()">如何设置剪映目录？点击查看教程</span></div>

      <div class="row">${chk('usePack', '是否需要草稿包装', jy.use_packaging, "onJy('use_packaging', this.checked)")}</div>

      <div class="setting-panel" style="background:#1c1c1c;margin-top:6px">
        <div style="color:#d6d6d6;font-size:13px;margin:6px 0 10px">1. 字幕效果</div>
        <div class="row"><label class="k">字体选择</label>
          <select class="input grow" onchange="onJy('sub_font', this.value)">
            ${['默认', '俊言体', '微软雅黑', '黑体', '宋体'].map(f => `<option ${((jy.sub_font || '俊言体') === f) ? 'selected' : ''}>${f}</option>`).join('')}
          </select></div>
        <div class="row"><label class="k">字体大小</label><input class="input" style="width:90px" type="number" value="${jy.sub_font_size}" onchange="onJy('sub_font_size', +this.value)"></div>
        <div class="row"><label class="k">入场动画</label>
          <select class="input grow" onchange="onJy('sub_in_anim', this.value)">
            ${['无动画', '淡入', '放大', '向上滑入'].map(x => `<option ${((jy.sub_in_anim || '无动画') === x) ? 'selected' : ''}>${x}</option>`).join('')}
          </select></div>
        <div class="row"><label class="k">出场动画</label>
          <select class="input grow" onchange="onJy('sub_out_anim', this.value)">
            ${['无动画', '淡出', '缩小', '向下滑出'].map(x => `<option ${((jy.sub_out_anim || '无动画') === x) ? 'selected' : ''}>${x}</option>`).join('')}
          </select></div>
        <div class="row"><label class="k">文字颜色</label>
          <span class="color-chip" style="background:${jy.sub_text_color}"><input type="color" value="${jy.sub_text_color}" onchange="onJy('sub_text_color', this.value)"></span>
          <span class="hint">${jy.sub_text_color}</span></div>
        <div class="row"><label class="k">外框颜色</label>
          <span class="color-chip" style="background:${jy.sub_border_color}"><input type="color" value="${jy.sub_border_color}" onchange="onJy('sub_border_color', this.value)"></span>
          <span class="hint">${jy.sub_border_color}</span></div>
        <div class="hr"></div>
        <div class="row">${chk('jyKw', '是否标记出关键词', jy.use_keyword, "onJy('use_keyword', this.checked)")}</div>
        <div class="row">${chk('jyHz', '是否弹出花字', jy.use_huazi, "onJy('use_huazi', this.checked)")}</div>
      </div>

      <div class="row" style="margin-top:16px">${chk('jyBgm', '自动匹配BGM', jy.use_bgm, "onJy('use_bgm', this.checked)")}</div>
      <div class="setting-panel" style="background:#1c1c1c">
        <div style="color:#d6d6d6;font-size:13px;margin:6px 0 10px">3. BGM 背景音乐</div>
        <div class="row"><label class="k">选择BGM</label>
          <select class="input grow" onchange="onJy('bgm_index', +this.value)">
            <option value="0" ${jy.bgm_index === 0 ? 'selected' : ''}>AI自动挑选</option>
            <option value="1" ${jy.bgm_index === 1 ? 'selected' : ''}>随机</option>
            <option value="2" ${jy.bgm_index === 2 ? 'selected' : ''}>不添加</option>
          </select></div>
        <div class="row"><label class="k">背景声强度</label>
          <div class="grow">${slider('bgmDb', -30, 0, 0.1, jy.bgm_volume_db, "onJy('bgm_volume_db', this.valueAsNumber)", 'v => v.toFixed(1) + \' dB\'')}</div></div>
      </div>

      <div class="row" style="margin-top:14px">
        <label class="k">配音结尾停顿</label>
        <input class="input" style="width:90px" type="number" value="${jy.end_padding_ms}" onchange="onJy('end_padding_ms', +this.value)">
        <span class="hint">毫秒</span>
      </div>
      <div class="row">
        <label class="k">字幕导出最多字数</label>
        <input class="input" style="width:90px" type="number" value="${jy.sub_max_chars}" onchange="onJy('sub_max_chars', +this.value)">
        <span class="hint">字</span>
      </div>

      <button class="btn primary wide" style="margin-top:16px" onclick="saveJy()">保存配置</button>
    </div>
  </div>`;
}

function jyHelp() {
  showModal('如何设置剪映目录', `
    <div class="hint" style="line-height:1.9">
      1. 打开剪映专业版 → 设置 → 草稿位置，复制那个目录（例如：<br>
      <code style="color:#9fd0ff">C:\\Users\\你的用户名\\AppData\\Local\\JianyingPro\\User Data\\Projects\\com.lveditor.draft</code>）<br>
      2. 粘到「剪映目录」里，点「保存配置」。<br>
      3. 之后每个成片都会在这个目录下新建一个草稿文件夹（内含 draft_content.json），剪映里直接可见。<br><br>
      提示：本软件只写草稿文件，不会改动剪映本体；草稿目录不存在时会自动创建。
    </div>`, [{ t: '知道了', cls: 'primary', fn: closeModal }]);
}

// ------------------------------------------------------------------ 字幕提取配置
function renderZimu() {
  const s = S.settings;
  $('#view').innerHTML = `
  <div class="setting-wrap">
    <div class="setting-title">字幕提取配置</div>
    <div class="setting-sub">选择字幕提取方式：本机电脑本地识别，或调用火山引擎云端识别。</div>
    <div class="setting-panel">
      <div class="row"><label class="k" style="width:74px">提取方式</label>
        <div class="grow" style="display:flex;gap:26px">
          ${rad('subSrc', 'local', '本机电脑提取', s.subtitle_source === 'local' ? 'local' : 'x', "onTop('subtitle_source','local')")}
          ${rad('subSrc', 'volcano', '火山字幕提取', s.subtitle_source === 'volcano' ? 'volcano' : 'x', "onTop('subtitle_source','volcano')")}
        </div>
      </div>
      <div class="row"><label class="k" style="width:74px">本机引擎</label>
        <div class="grow" style="display:flex;gap:26px">
          ${rad('asrEng', 'whisper', 'Whisper large-v3（准，慢）', (s.asr_engine || 'whisper') === 'whisper' ? 'whisper' : 'x', "switchAsrEngine('whisper')")}
          ${rad('asrEng', 'sensevoice', 'SenseVoice（快一倍，略错字）', s.asr_engine === 'sensevoice' ? 'sensevoice' : 'x', "switchAsrEngine('sensevoice')")}
        </div>
      </div>
      <div class="row"><label class="k">识别地址</label>
        <input class="input grow" value="${esc((s.asr_engine === 'sensevoice') ? s.sensevoice_url : s.whisper_url)}"
          onchange="onTask('${(s.asr_engine === 'sensevoice') ? 'sensevoice_url' : 'whisper_url'}', this.value)">
        <button class="btn ghost" onclick="testService('${(s.asr_engine === 'sensevoice') ? 'sensevoice' : 'whisper'}')">测试</button>
        <button class="btn blue" onclick="startSvc('${(s.asr_engine === 'sensevoice') ? 'sensevoice' : 'whisper'}','本机字幕识别')">启动</button>
      </div>
      <div class="hint" style="margin-left:74px">两个引擎可同时装有、随时切换；同一时间只跑选中的那个，避免抢 CPU。选「火山字幕提取」且填了火山 ApiKey 时，字幕识别走火山 openspeech bigmodel（原版流程：抽 mp3 → 上传 → 提交 → 轮询），否则自动回退本机引擎。</div>
      <div class="row"><label class="k">火山 ApiKey</label>
        <input class="input grow" type="password" value="${esc(s.zimu_api_key || '')}" onchange="onTop('zimu_api_key', this.value)">
      </div>
      <div class="row"><label class="k">ResourceId</label>
        <input class="input grow" value="${esc(s.zimu_resource_id || 'volc.seedasr.auc')}" onchange="onTop('zimu_resource_id', this.value)">
      </div>
      <div class="hint" style="margin-left:74px">ApiKey / ResourceId 对应火山「录音文件识别大模型」凭据（默认 ResourceId：volc.seedasr.auc）。上传音频用首页的接口地址与 API Key。</div>
      <div class="row"><label class="k">火山 AppID</label>
        <input class="input grow" value="${esc(s.volcano_app_id)}" onchange="onTop('volcano_app_id', this.value)">
      </div>
      <div class="row"><label class="k">火山 Token</label>
        <input class="input grow" value="${esc(s.volcano_token)}" onchange="onTop('volcano_token', this.value)">
      </div>
      <div class="hint" style="margin-left:74px">AppID / Token 用于火山配音（TTS）。未配置火山字幕 ApiKey 时，字幕识别自动回退到「本机电脑提取」。</div>
      <div class="hr"></div>
      <div class="row">
        <label class="k">基础数据目录</label>
        <input class="input grow" id="baseData" value="${esc(S.baseData || '')}" placeholder="BaseData 目录（含 Whisper / CosyVoice）">
        <button class="btn ghost" onclick="pickDir('baseData', null)">浏览</button>
        <button class="btn ghost" onclick="saveZimu()">指定</button>
      </div>
      <div class="row">
        <label class="k">本机服务</label>
        <span class="hint" id="svcState">检测中…</span>
        <button class="btn ghost" style="margin-left:auto" onclick="startSvc('whisper','本机字幕识别')">启动字幕识别</button>
        <button class="btn ghost" onclick="startSvc('cosyvoice','本机配音')">启动配音</button>
      </div>
      <button class="btn primary" style="margin-top:16px;padding:0 30px" onclick="saveZimu()">保存</button>
    </div>
  </div>`;
  refreshSvcState();
}

async function refreshSvcState() {
  const r = await svcStatus();
  S.baseData = r.base_data || '';
  const el = $('#svcState');
  if (!el) return;
  const one = (x, n) => `${n}${x.open ? ' ✅' : (x.found ? ' ⬜ 可启动' : ' ❌ 未找到')}`;
  const eng = (S.settings && S.settings.asr_engine) === 'sensevoice' ? 'sensevoice' : 'whisper';
  const asrBox = eng === 'sensevoice' ? (r.sensevoice || r.whisper) : r.whisper;
  el.textContent = `${one(asrBox, eng === 'sensevoice' ? 'SenseVoice' : 'Whisper')} · ${one(r.cosyvoice, '配音')}`;
  el.className = 'hint ' + ((asrBox.open || r.cosyvoice.open) ? 'green' : 'red');
}

// ------------------------------------------------------------------ 设置写回
async function onTask(key, val) {
  const r = await api('/api/settings', { task: { [key]: val } });
  if (r.ok) {
    S.settings = r.settings;
    // 直出单页的「改写模式/改写方式」会切换下方可见控件，改完立即重绘本页
    const pg = PAGES.find(p => p.id === S.current);
    if (pg && pg.kind === 'create' && pg.profile === 'quchong_zhichu' && ['rewrite_disrupt', 'disrupt_main_line', 'keep_opening'].includes(key) && !$('#modalRoot').innerHTML) renderCreate(pg);
  } else toast(r.error, 'err');
}
// 顶层设置（不在 task 下的字段：subtitle_source / 火山字幕凭据 / api_key 等）
async function onTop(key, val) {
  const r = await api('/api/settings', { [key]: val });
  if (r.ok) S.settings = r.settings; else toast(r.error, 'err');
}
async function onJy(key, val) {
  const r = await api('/api/settings', { jianying: { [key]: val } });
  if (r.ok) S.settings = r.settings; else toast(r.error, 'err');
}
async function onRewrite(mode) {
  await api('/api/settings', {
    task: { use_modify_wenan: true, rewrite_deep: mode === 'deep', rewrite_no_change: mode === 'no_change' }
  }).then(r => { if (r.ok) S.settings = r.settings; });
}
async function onCoverMode(mode) {
  const patch = {
    cover_ai: mode === 'frame_ai',
    cover_title_only_ai: mode === 'title_ai'
  };
  const r = await api('/api/settings', { task: patch });
  if (r.ok) S.settings = r.settings;
}
async function onCoverLine(i, key, val) {
  const lines = S.settings.task.cover_title_line_settings.slice();
  while (lines.length <= i) lines.push({ font_name: '默认', text_color: '#FFFFFF', border_color: '#000000', bg_color: '' });
  const map = { font_name: 'FontName', text_color: 'TextColor', border_color: 'BorderColor', bg_color: 'BgColor' };
  lines[i] = { ...lines[i], [key]: val };
  const r = await api('/api/settings', { task: { cover_title_line_settings: lines } });
  if (r.ok) S.settings = r.settings;
}
async function addCoverLine() {
  const n = (S.settings.task.cover_title_line_settings.length % 3) + 1;
  const r = await api('/api/settings', { task: { cover_title_lines: n } });
  if (r.ok) { S.settings = r.settings; renderCreate(PAGES.find(p => p.id === S.current)); }
}
async function saveTask() {
  const r = await api('/api/settings', { task: S.settings.task });
  if (r.ok) { S.settings = r.settings; toast('任务配置已保存', 'ok'); } else toast(r.error, 'err');
}
async function saveJy() {
  const r = await api('/api/settings', { jianying: S.settings.jianying });
  if (r.ok) { S.settings = r.settings; toast('剪映导出模板已保存', 'ok'); } else toast(r.error, 'err');
}
async function saveZimu() {
  const r = await api('/api/settings', {
    subtitle_source: S.settings.subtitle_source,
    asr_engine: S.settings.asr_engine || 'whisper',
    sensevoice_url: S.settings.sensevoice_url,
    whisper_url: S.settings.whisper_url,
    zimu_api_key: S.settings.zimu_api_key || '',
    zimu_resource_id: S.settings.zimu_resource_id || 'volc.seedasr.auc'
  });
  const bd = $('#baseData') ? $('#baseData').value.trim() : '';
  const r2 = await api('/api/config', { base_data: bd, asr_engine: S.settings.asr_engine || 'whisper' });
  if (r.ok && r2.ok) { S.settings = r.settings; toast('已保存', 'ok'); refreshSvcState(); }
  else toast(r.error || r2.error || '保存失败', 'err');
}
// 切换本机识别引擎：存设置 + 拉起对应服务（另一个不关，避免人为打断正在跑的任务）
async function switchAsrEngine(eng) {
  const r = await api('/api/settings', { asr_engine: eng });
  if (!r.ok) { toast(r.error || '切换失败', 'err'); return; }
  S.settings = r.settings;
  await api('/api/config', { asr_engine: eng });
  await startSvc(eng, eng === 'sensevoice' ? 'SenseVoice 识别' : 'Whisper 识别');
  go('zimu');
}
// Key 默认打码，点一下才明文（避免截图/录屏泄露）
function toggleKey() {
  const i = $('#apiKey');
  if (!i) return;
  i.type = i.type === 'password' ? 'text' : 'password';
}
async function saveApiKey() {
  const v = $('#apiKey').value.trim();
  const b = ($('#apiBase') || {}).value ? $('#apiBase').value.trim() : S.settings.api_base;
  const r = await api('/api/settings', { api_key: v, api_base: b });
  if (r.ok) { S.settings = r.settings; toast('接口地址与 API Key 已保存', 'ok'); } else toast(r.error, 'err');
}
// 用当前（或表单里刚填的）base/key/model 发一次最小请求，明确告诉你通不通、卡在哪
// 拉中转站真实可用的模型名，塞进 datalist，模型输入框点一下就能选
async function pullModels() {
  const out = $('#aiTestOut');
  if (out) out.textContent = '正在拉取模型列表…';
  const r = await api('/api/ai/models', {
    api_base: ($('#apiBase') || {}).value ? $('#apiBase').value.trim() : '',
    api_key: ($('#apiKey') || {}).value ? $('#apiKey').value.trim() : ''
  });
  if (!r.ok) { if (out) out.textContent = r.error || '拉取失败'; toast('拉取模型失败', 'err'); return; }
  let dl = $('#modelList');
  if (!dl) {
    dl = document.createElement('datalist');
    dl.id = 'modelList';
    document.body.appendChild(dl);
  }
  dl.innerHTML = r.models.map(m => `<option value="${esc(m)}"></option>`).join('');
  document.querySelectorAll('#view input[id^="m_"]').forEach(i => i.setAttribute('list', 'modelList'));
  if (out) out.textContent = `已拉取 ${r.count} 个模型，模型输入框可直接下拉选择`;
  toast(`可用模型 ${r.count} 个`, 'ok');
}
async function testAiConn() {
  const out = $('#aiTestOut');
  const line = $('#aiTestLine');
  const btn = event && event.target ? event.target : null;
  if (line) line.style.display = 'flex';
  if (out) out.textContent = '正在请求…';
  if (btn) { btn.disabled = true; btn.textContent = '测试中…'; }
  try {
    const modelEl = $('#m_script');
    const r = await api('/api/ai/test', {
      api_base: ($('#apiBase') || {}).value ? $('#apiBase').value.trim() : '',
      api_key: ($('#apiKey') || {}).value ? $('#apiKey').value.trim() : '',
      model: modelEl ? modelEl.value.trim() : ''
    });
    if (r.ok) {
      if (out) out.textContent = `连接正常 · ${r.ms}ms · 模型 ${r.model} · 返回「${r.reply}」`;
      toast('文案模型连接正常', 'ok');
    } else {
      if (out) out.textContent = r.error || '连接失败';
      toast('连接失败，原因见下方', 'err');
    }
  } finally {
    if (btn) { btn.disabled = false; btn.textContent = '测试连接'; }
  }
}
async function testService(which) {
  const r = await api('/api/doctor', {});
  const items = r.items || [];
  const hit = items.find(i => (which === 'whisper' || which === 'sensevoice') ? i.name.includes('字幕识别') : true);
  toast(hit ? `${hit.name}: ${hit.ok ? '在线' : '离线'} · ${hit.detail}` : '测试完成', hit && hit.ok ? 'ok' : 'err');
}

// ------------------------------------------------------------------ 文件选择
let pickerMode = { multi: false, cb: null, kind: 'video', target: null, key: null };
function pickFiles(multi) {
  folderMode = false;
  pickerMode = { multi, kind: 'video', cb: null, target: null, key: null };
  showBrowser(prevDir || '', true);
}
function pickFileInto(targetId, multi, accept, key = null, kind = 'video') {
  pickerMode = { multi, kind, cb: null, target: targetId, key };
  showBrowser(prevDir || '', multi);
}
function pickDir(targetId, taskKey, jyKey = null) {
  folderMode = false;
  // 目录选择：必须把 targetId 带进 pickerMode，否则 choosePath 会当成"选了一个视频文件"
  pickerMode = { multi: false, kind: 'video', cb: null, target: targetId, key: taskKey, jyKey };
  showBrowser(prevDir || '', false, true);
}

// 批量页：选一个文件夹，把里面（含子目录）的视频一次性加入列表
let folderMode = false;
function importFolder(isBatch) {
  if (!isBatch) { toast('仅批量页支持整目录导入', 'err'); return; }
  folderMode = true;
  pickerMode = { multi: false, kind: 'video', cb: null, target: null, key: null };
  showBrowser(prevDir || '', false, true);
}
async function addFolderFiles(dir) {
  const r = await api('/api/scan', { path: dir, recursive: true });
  if (!r.ok) { toast(r.error, 'err'); return; }
  if (!r.count) { toast('该目录下没有视频', 'err'); return; }
  let added = 0;
  (r.files || []).forEach(f => {
    if (!S.files.find(x => x.path === f.path)) {
      S.files.push({ path: f.path, name: f.name, status: '待处理' });
      added++;
    }
  });
  renderFileRows();
  closePicker();
  toast(`已加入 ${added} 个视频（共 ${S.files.length} 个）`, 'ok');
  fillProbe();
}

// 批量导入后补齐「时长 / 编码 / 视频信息」三列（逐条 probe，避免并发炸 ffprobe）
async function fillProbe() {
  for (let i = 0; i < S.files.length; i++) {
    const f = S.files[i];
    if (!f || f.brief || f.noProbe) continue;
    const r = await api('/api/probe', { path: f.path });
    if (r.ok) {
      f.brief = r.brief;
      f.codec = r.info.vcodec + (r.info.acodec ? '/' + r.info.acodec : '');
      f.dur = r.info.duration || 0;
    } else {
      f.noProbe = true;
    }
    if (i % 5 === 0 && $('#fileRows')) renderFileRows();
  }
  if ($('#fileRows')) renderFileRows();
}
let prevDir = '';
// 目录浏览器的模式要跨「进入子目录/上级」保留，否则一点目录就退回「选视频」模式
let bMode = { multi: false, dirMode: false };
function browseInto(p) {
  showBrowser(p, bMode.multi, bMode.dirMode, pickerMode.target, pickerMode.key);
}

async function showBrowser(dir, multi, dirMode = false, targetId = null, taskKey = null, jyKey = null) {
  const r = await api('/api/browse', { path: dir || '', kind: pickerMode.kind });
  if (!r.ok) { toast(r.error, 'err'); return; }
  prevDir = r.path;
  bMode = { multi: !!multi, dirMode: !!dirMode };
  const crumb = `<div class="hint" style="margin-bottom:8px">${esc(r.path)}</div>`;
  const drives = (r.drives || []).map(d => `<span class="path-item" onclick="browseInto('${d.replace(/\\/g, '\\\\')}')">${d}</span>`).join('');
  const dirs = (r.dirs || []).slice(0, 200).map(d => `<div class="path-item" onclick="browseInto('${esc(joinPath(r.path, d)).replace(/\\/g, '\\\\')}')">📁 ${esc(d)}</div>`).join('');
  const files = (r.files || []).map(f => `<div class="path-item" onclick="choosePath('${esc(joinPath(r.path, f.name)).replace(/\\/g, '\\\\')}', ${multi})">
      ${dirMode ? '🗂' : (pickerMode.kind === 'image' ? '🖼' : (pickerMode.kind === 'audio' ? '🎵' : (pickerMode.kind === 'srt' ? '📝' : '🎬')))} ${esc(f.name)}<span class="sz">${fmtSize(f.size)}</span></div>`).join('');
  showPicker(dirMode ? '选择目录' : (pickerMode.kind === 'image' ? '选择图片' : (pickerMode.kind === 'audio' ? '选择音频' : (pickerMode.kind === 'srt' ? '选择 SRT 字幕' : '选择视频'))), `
    ${crumb}
    <div class="row" style="margin:0 0 8px">
      <button class="btn ghost sm" onclick="browseInto('${esc(r.parent).replace(/\\/g, '\\\\')}')">↑ 上级</button>
      ${dirMode ? `<button class="btn primary sm" onclick="choosePath('${esc(r.path).replace(/\\/g, '\\\\')}', false)">${folderMode ? '导入当前目录全部视频' : '选择当前目录'}</button>` : ''}
    </div>
    <div class="path-list">${drives}${dirs}${files || '<div class="path-item">（空）</div>'}</div>
    ${dirMode ? '' : '<div class="hint" style="margin-top:8px">多选请按顺序点击；每点一个就加入列表。</div>'}
  `, [{ t: '关闭', cls: 'ghost', fn: closePicker }]);
}
// 选择器独立一层（#pickerRoot），不覆盖工具/任务弹窗
function showPicker(title, body, buttons = []) {
  $('#pickerRoot').innerHTML = `<div class="modal-mask" onclick="if(event.target===this)closePicker()">
    <div class="modal">
      <div class="modal-head"><h3>${esc(title)}</h3><span class="x" onclick="closePicker()">✕</span></div>
      <div class="modal-body">${body}</div>
      <div class="modal-foot">${buttons.map((b, i) => `<button class="btn ${b.cls || ''}" data-i="${i}">${b.t}</button>`).join('')}</div>
    </div></div>`;
  $$('#pickerRoot .modal-foot .btn').forEach((el, i) => { el.onclick = buttons[i].fn; });
}
function closePicker() { $('#pickerRoot').innerHTML = ''; }
function closeAnyPicker() {
  if ($('#pickerRoot') && $('#pickerRoot').innerHTML.trim()) closePicker();
  else closeModal();
}
function joinPath(a, b) {
  return a.endsWith('\\') ? a + b : a + '\\' + b;
}
function fmtSize(n) {
  if (!n) return '';
  const u = ['B', 'KB', 'MB', 'GB'];
  let i = 0, v = n;
  while (v >= 1024 && i < 3) { v /= 1024; i++; }
  return v.toFixed(i ? 1 : 0) + u[i];
}
function choosePath(p, multi) {
  if (pickerMode.cb) { const fn = pickerMode.cb; pickerMode.cb = null; closePicker(); fn(p); return; }
  // 多选累加回调（去重页导入视频）：不关闭选择器，逐个加入
  if (pickerMode.multiCb) {
    if (!pickerMode.multiCb.includes(p)) pickerMode.multiCb.push(p);
    if (pickerMode.onAdd) pickerMode.onAdd();
    return;
  }
  if (folderMode && !pickerMode.target) {
    folderMode = false;
    addFolderFiles(p);
    return;
  }
  // 画中画素材导入：累加进 task.pip_materials（原版 _pipMaterials 列表）
  if (pickerMode.pip) {
    const cur = (S.settings.task.pip_materials || []).slice();
    if (!cur.includes(p)) cur.push(p);
    onTaskMany({ pip_materials: cur }).then(() => {
      const el = document.getElementById('pipMatInfo');
      if (el) el.textContent = pipMatText(S.settings.task);
      toast(`已加入画中画素材（共 ${cur.length} 个）`, 'ok');
    });
    if (!pickerMode.multi) closePicker();
    return;
  }
  if (pickerMode.target) {
    const el = document.getElementById(pickerMode.target);
    if (el) el.value = p;
    if (pickerMode.key) onTask(pickerMode.key, p);
    if (pickerMode.jyKey) onJy({ [pickerMode.jyKey]: p });
    closeAnyPicker();
    return;
  }
  // 工具弹窗里选文件：只回填工具表单，绝不能塞进创作页的文件列表
  if (pickerMode.tool) {
    if (pickerMode.multi) {
      if (!toolFiles.includes(p)) toolFiles.push(p);
      const list = document.getElementById('multiList');
      if (list) list.innerHTML = toolFiles.map((x, i) => `${i + 1}. ${esc(x.split('\\').pop())}`).join('<br>');
      closePicker();
    } else {
      const el = document.getElementById('toolPath');
      if (el) el.value = p;
      closePicker();
      if (document.getElementById('vinfoBox')) loadVinfo();
    }
    return;
  }
  const name = p.split('\\').pop();
  if (!S.files.find(f => f.path === p)) {
    S.files.push({ path: p, name, status: '待处理' });
  }
  renderFileRows();
  if (!multi) { closeModal(); }
  probeFile(S.files.length - 1);
}

async function probeFile(i) {
  const f = S.files[i];
  if (!f) return;
  const r = await api('/api/probe', { path: f.path });
  if (r.ok) {
    f.brief = r.brief;
    f.codec = r.info.vcodec + (r.info.acodec ? '/' + r.info.acodec : '');
    f.dur = r.info.duration || 0;
    f.status = '已探测';
  } else {
    f.status = '探测失败';
    toast(r.error, 'err');
  }
  renderFileRows();
}
function removeFile(i) { S.files.splice(i, 1); renderFileRows(); }
function clearFiles() { S.files = []; renderFileRows(); }
function batchRename() {
  showModal('批量处理文件名', `
    <div class="row"><label class="k">前缀</label><input class="input grow" id="rnPrefix" placeholder="例如 短剧01"></div>
    <div class="row"><label class="k">起始序号</label><input class="input" id="rnStart" type="number" value="1" style="width:100px"></div>
    <div class="hint">只改列表里显示的名字（用于成片命名参考），不会重命名磁盘文件。</div>
  `, [
    { t: '确定', cls: 'primary', fn: () => {
        const pre = $('#rnPrefix').value.trim() || 'video';
        let n = parseInt($('#rnStart').value || '1', 10);
        S.files.forEach(f => { f.name = `${pre}_${String(n++).padStart(3, '0')}.mp4`; });
        renderFileRows();
        closeModal();
      } },
    { t: '取消', cls: 'ghost', fn: closeModal }
  ]);
}

// ------------------------------------------------------------------ 开始任务
async function startTask(profile) {
  if (!S.files.length) { toast('请先导入视频', 'err'); return; }
  const meta = profileMeta(profile);
  const jianying = meta.jianying;
  const isBatch = meta.batch;
  const t = S.settings.task;
  const modifyWenan = t.use_modify_wenan !== false;
  if (!jianying) {
    const batchDirect = isBatch;
    if (batchDirect && modifyWenan) {
      // 原版 PiliangZhiChu：开始前对还没识别字幕的任务逐条识别（missingSrtTasks）
      const missing = S.files.map((f, i) => i).filter(i => !S.files[i].srtPath);
      for (const i of missing) {
        S.files[i].status = '识别字幕中…';
        renderFileRows();
        const ok = await recognizeFile(i, true);
        renderFileRows();
        if (!ok) {
          syncFileStatus();
          toast(`「${S.files[i].name}」字幕识别失败，已中止（请检查火山/本机字幕识别配置）`, 'err');
          return;
        }
      }
    }
    // 原版开始前门禁：直出版必须配齐「原字幕位置 / Logo 遮罩 / 画中画」，批量页逐任务校验
    if (t.mask_original && modifyWenan) {
      const hasGlobal = (t.mask_region_w > 0 && t.mask_region_h > 0) || S.files.some(f => f.mask && f.mask.w > 0 && f.mask.h > 0);
      if (batchDirect) {
        const noRegion = S.files.filter(f => !(f.mask && f.mask.w > 0 && f.mask.h > 0));
        if (!hasGlobal && noRegion.length) {
          toast(`以下任务尚未设置原字幕位置（请在任务行点「框选」）：${noRegion.map(f => f.name).join('、')}`, 'err');
          return;
        }
      } else if (!hasGlobal) {
        toast('已勾选「遮挡原字幕」但未设置原字幕位置，请先点「设置原字幕位置」框选', 'err');
        return;
      }
    }
    if (t.logo_mask && modifyWenan) {
      // Logo 遮罩只在「修改文案」链路生效（不修改文案时走 RenderVideoNoRewrite，不做遮挡）
      const hasGlobalLogo = (t.logo_shapes || []).length > 0 || S.files.some(f => (f.logoShapes || []).length > 0);
      const hasAnyFileLogo = S.files.some(f => (f.logoShapes || []).length > 0);
      if (batchDirect) {
        if (!hasGlobalLogo && !hasAnyFileLogo) { toast('已勾选「遮挡 Logo/水印」但未设置形状，请在任务行点「形状」框选', 'err'); return; }
      } else if (!hasGlobalLogo) {
        toast('已勾选「遮挡 Logo/水印」但未设置形状，请先点「设置 Logo 遮罩形状」', 'err');
        return;
      }
    }
    if (t.use_pip_mask && !(t.pip_materials || []).length) { toast('已勾选「画中画蒙版」但未导入素材，请先导入画中画素材', 'err'); return; }
  }
  // 逐任务覆盖（原版每条任务的独立 区域 / Logo 形状 / 已识别字幕）
  const per_input = S.files.map(f => {
    const o = {};
    if (f.mask && f.mask.w > 0 && f.mask.h > 0) { o.mask_x = f.mask.x; o.mask_y = f.mask.y; o.mask_w = f.mask.w; o.mask_h = f.mask.h; }
    if (Array.isArray(f.logoShapes)) o.logo_shapes = f.logoShapes;
    if (f.srtPath) o.srt_json = f.srtPath;
    return o;
  });
  const r = await api('/api/task', {
    inputs: S.files.map(f => f.path),
    names: S.files.map(f => (f.name || '').replace(/\.[^.]+$/, '')),
    profile,
    export_jianying: jianying,
    per_input
  });
  if (!r.ok) { toast(r.error, 'err'); return; }
  toast(`已提交 ${r.count} 个任务`, 'ok');
  S.files.forEach(f => f.status = '已提交');
  renderFileRows();
  pollJobs();
}

async function pollJobs() {
  const r = await api('/api/state');
  if (r.ok) {
    S.jobs = r.jobs || [];
    if (S.current === 'home') renderJobs();
    else if (S.current === 'queue') refreshQueue();
    else syncFileStatus();
    checkReviewModal();
  }
  setTimeout(pollJobs, 1500);
}

// ------------------------------------------------------------------ 人工审核（原版 ReviewCheck）
// 某个任务 status==='review' 时弹出：逐段展示解说文案可编辑，「确认并继续」提交后该任务继续配音；
// 「取消任务」等价原版关掉审核弹窗不再继续。
let reviewShowing = null;
function checkReviewModal() {
  const j = (S.jobs || []).find(x => x.status === 'review' && x.review && x.review.length);
  if (!j) {
    if (reviewShowing) { reviewShowing = null; const el = $('#reviewRoot'); if (el) el.innerHTML = ''; }
    return;
  }
  if (reviewShowing && reviewShowing.id === j.id) return;
  reviewShowing = { id: j.id };
  $('#reviewRoot').innerHTML = `<div class="modal-mask">
    <div class="modal" style="max-width:860px">
      <div class="modal-head"><h3>审核文案 · ${esc(j.name || j.input || j.id)}</h3></div>
      <div class="modal-body" style="max-height:70vh;overflow:auto">
        <div class="hint" style="margin-bottom:8px">改写已完成：确认或修改每段解说文案后点「确认并继续」，任务会接着配音与合成。</div>
        ${j.review.map((it, i) => `<div style="margin-bottom:10px">
          <div class="hint">${esc(it.label || ('解说 #' + (i + 1)))}</div>
          <textarea class="input review-item" data-i="${i}" style="width:100%;height:56px">${esc(it.text || '')}</textarea>
        </div>`).join('')}
      </div>
      <div class="modal-foot">
        <button class="btn ghost" id="rvCancel">取消任务</button>
        <button class="btn primary" id="rvOk">确认并继续</button>
      </div>
    </div></div>`;
  $('#rvOk').onclick = () => submitReview(j.id, false);
  $('#rvCancel').onclick = () => submitReview(j.id, true);
}
async function submitReview(id, cancel) {
  const texts = $$('#reviewRoot .review-item').map(el => el.value);
  const r = await api('/api/review', cancel ? { id, cancel: true } : { id, texts });
  if (!r.ok) { toast(r.error || '提交失败', 'err'); return; }
  reviewShowing = null;
  $('#reviewRoot').innerHTML = '';
  toast(cancel ? '已取消该任务' : '已确认，继续配音', cancel ? '' : 'ok');
}

// 创作页（含批量）把任务状态回写到文件表格，能直接看到 排队/进度/完成
function syncFileStatus() {
  if (!S.files.length) return;
  const byInput = {};
  // 同一个视频可能跑过多次：只认最新那一条，否则重跑时会一直显示上次的“完成”
  S.jobs.forEach(j => {
    const old = byInput[j.input];
    if (!old || String(j.started_at || '') > String(old.started_at || '')) byInput[j.input] = j;
  });
  let changed = false;
  S.files.forEach(f => {
    const j = byInput[f.path];
    if (!j) return;
    const st = j.status === 'queued' ? '排队中'
      : j.status === 'review' ? '等待审核文案'
      : j.status === 'running' ? `${j.stage} ${Math.round((j.pct || 0) * 100)}%`
      : j.status === 'done' ? '完成' : j.status === 'error' ? `失败：${(j.error || '').slice(0, 50)}`
      : j.status;
    if (f.status !== st) { f.status = st; changed = true; }
    // 任务跑完把工作目录里的 srt.json / gaixie_video.json 挂回文件行，点「SRT JSON / 改写 JSON」即可查看
    if (j.srt_json && f.outSrt !== j.srt_json) { f.outSrt = j.srt_json; changed = true; }
    if (j.gaixie_json && f.outGaixie !== j.gaixie_json) { f.outGaixie = j.gaixie_json; changed = true; }
  });
  if (changed && $('#fileRows')) renderFileRows();
}

// ------------------------------------------------------------------ 工具调用
function useTool(kind, name) {
  if (kind === 'jyexport') jyReset();
  // AI 生成视频（原版 ToolsAiVideo）：厂商视频生成通道未接入，明确告知而不是假装能用
  if (kind === 'aivideo') {
    showModal(name, `<div class="hint" style="line-height:1.9">
      原版这里走厂商「文生视频 / 图生视频」算力通道，本机还没有接入对应的视频生成接口。<br>
      已接入并可用的视频能力：图片/视频对口型、短剧生成开头、批量合并、消重专家、画面匹配解说。<br><br>
      如果你有可用的视频生成 API（OpenAI 兼容或火山方舟），告诉我接口地址与模型名，我可以照现在的生图通道方式接进来。
    </div>`, [{ t: '知道了', cls: 'primary', fn: closeModal }]);
    return;
  }
  const need = {
    text: { links: true, dir: true, hint: '每个视频链接一行（按回车区分），逐个提交云端提取文案，保存为 文案_n.txt' },
    sub: { multi: true, hint: '导入 mp3 / mp4，批量识别语音 → 在源文件旁生成 TXT 文本或 SRT 字幕（选了火山就走火山，否则本机模型）' },
    triple: { input: true, image: true, hint: '选择一张 16:9 封面图' },
    qual: { input: true, hint: '选择视频，按 2 倍超分增强画质' },
    wm: { input: true, hint: '选择视频并给出水印区域（像素）' },
    merge: { multi: true, hint: '按顺序选择要合并的视频（多选）' },
    mergebatch: { dirs: true, hint: '加入多个短剧文件夹（每个文件夹一部剧），每部按「第N集」自动排序合并' },
    vinfo: { input: true, hint: '选择视频，检查已识别的字幕/画面/剧情缓存，并与视频一起导出' },
    compress: { input: true, dir: true, hint: '选择视频，短边压到 480p（硬件编码优先，失败自动回退 CPU）' },
    transcode: { input: true, dir: true, hint: '选择视频，统一转成 H.264；音频直接复制不重编码' },
    rename: { multi: true, hint: '导入要重命名的文件（可多次选择，也可添加整个文件夹）' },
    dedupexpert: { multi: true, dir: true, hint: '导入多个视频，逐个随机缩放/变速/色相/帧率处理（输出参数互不相同）' },
    dedup: { multi: true, dir: true, hint: '导入视频，按参数区间逐文件随机处理后重编码（音频原样复制）' },
    rewrite: { text: true, hint: '粘贴原始台词，选改写强度' },
    title: { text: true, hint: '粘贴文案，生成标题' },
    split: { text: true, hint: '粘贴长文案，按字数分行' },
    opening: { none: true },
    chat: { none: true },
    revprompt: { input: true, hint: '选择视频，先压到短边 480 再由 AI 反推提示词（需先在首页配置算力 AIKey）' },
    aiimg: { text: true, hint: '输入画面描述（提示词），按所选比例出图；模型取「AI模型配置」里的生图槽位' },
    framerec: { multi: true, hint: '导入视频，切镜头后逐镜头抽 4~12 帧做画面识别，结果写 <原名>_hua.json（需程序目录有 video_split.exe）' },
    djparse: { multi: true, hint: '导入短剧视频（可多选；>100MB 的 mp4 会先压到短边 480），批量识别后写 <原名>_duanju_scene.json' },
    lipimg: { custom: true, hint: '导入一张核心人物图片 + 一段驱动音频（或切到文本驱动填文案），生成数字人口播视频（按音频时长计费）' },
    lipvideo: { custom: true, hint: '导入人物口播视频 + 一段音频，生成口型对齐的新视频（模型号留空自动取该功能第一个可用模型）' },
    jyexport: { jy: true, hint: '扫描剪映草稿目录 → 选一个草稿 → 把主轨道片段逐段导出为 mp4（libx264 / crf18）' },
    dl: { none: true }
  }[kind] || {};

  if (need.none) {
    showModal(name, `<div class="hint" style="line-height:1.9">
      这个功能依赖外部服务，当前版本未接入：<br>
      · 「批量提取无水印视频」需要解析分享链接的第三方接口（原版走厂商云端）<br>
      · 「短剧生成开头 / 短剧 AI 对话」需要大模型多轮对话 + 分镜规划<br><br>
      已实现并可用的同类能力：提取文案、提取字幕、合并短剧、三联图、画质增强、去水印、文案改写、生成标题、字幕分行、短剧批量解析。<br>
      配置好 API Key（首页算力AIKey）后，「文案改写 / 生成标题」即可直接用。
    </div>`, [{ t: '知道了', cls: 'primary', fn: closeModal }]);
    return;
  }

  showModal(name, `
    <div class="hint" style="margin-bottom:10px">${need.hint || ''}</div>
    ${need.input || need.multi ? `
      <div class="row"><label class="k">文件</label>
        <input class="input grow" id="toolPath" placeholder="点右侧选择">
        <button class="btn ghost" onclick="pickToolFiles(${need.multi ? 'true' : 'false'}, '${need.image ? 'image' : 'video'}')">选择</button>
      </div>
      <div id="multiList" class="hint"></div>${need.multi ? `<div class="hint" style="margin-top:4px"><span class="link" onclick="clearToolFiles()">清空已选</span></div>` : ''}` : ''}
    ${need.text ? `<textarea class="input" id="toolText" style="width:100%;height:180px" placeholder="在这里粘贴文本"></textarea>` : ''}
    ${need.links ? `<textarea class="input" id="toolLinks" style="width:100%;height:120px" placeholder="每个视频链接一行（按回车区分）"></textarea>` : ''}
    ${kind === 'sub' ? `<div class="row" style="margin-top:6px;gap:10px">
        <label class="k">格式</label>
        <select class="input" id="subFmt" style="width:110px"><option value="txt">TXT 文本</option><option value="srt">SRT 字幕</option></select>
        <label class="k"><input type="checkbox" id="subLine" checked> 每条换行</label>
      </div>` : ''}
    ${need.dirs ? `
      <div class="row"><label class="k">文件夹</label>
        <button class="btn ghost" onclick="toolPickDirs()">添加文件夹</button>
        <button class="btn ghost" onclick="toolClearDirs()">清空</button>
      </div>
      <div id="dirList" class="hint"></div>
      <div class="row" style="margin-top:8px"><label class="k">输出目录</label>
        <input class="input grow" id="toolDir" placeholder="留空则输出到任务输出目录">
        <button class="btn ghost" onclick="pickDir('toolDir')">选择</button>
      </div>
      <div class="hint" style="margin-top:4px">也可以不选文件夹，只选几个视频文件，按点击顺序直接合并。</div>` : ''}
    ${need.dir ? `
      <div class="row"><label class="k">导出目录</label>
        <input class="input grow" id="toolDir" placeholder="留空则输出到任务输出目录">
        <button class="btn ghost" onclick="pickDir('toolDir')">选择</button>
      </div>
      ${kind === 'compress' || kind === 'transcode' ? `<div class="row"><label class="k">文件名</label>
        <input class="input grow" id="toolName" placeholder="留空自动命名"></div>` : ''}
    ` : ''}
    ${kind === 'dedupexpert' ? `<div class="row" style="margin-top:6px">
        <label class="k"><input type="checkbox" id="dedupTitle"> AI 改标题（每个文件单独生成，30 字内）</label></div>` : ''}
    ${kind === 'dedup' ? `
      <div class="hint" style="margin:6px 0 4px">参数区间（每次随机取值，留默认即原版默认）</div>
      <div class="row" style="gap:6px;flex-wrap:wrap">
        <span>亮度<input class="input" id="ddBriMin" style="width:64px" value="-0.05">~<input class="input" id="ddBriMax" style="width:64px" value="0.05"></span>
        <span>对比<input class="input" id="ddConMin" style="width:64px" value="0.95">~<input class="input" id="ddConMax" style="width:64px" value="1.05"></span>
        <span>饱和<input class="input" id="ddSatMin" style="width:64px" value="0.95">~<input class="input" id="ddSatMax" style="width:64px" value="1.05"></span>
        <span>锐化<input class="input" id="ddShaMin" style="width:64px" value="1.0">~<input class="input" id="ddShaMax" style="width:64px" value="1.2"></span>
      </div>
      <div class="row" style="gap:6px;flex-wrap:wrap;margin-top:4px">
        <span>缩放<input class="input" id="ddZoomMin" style="width:64px" value="0.02">~<input class="input" id="ddZoomMax" style="width:64px" value="0.15"></span>
        <span>旋转<input class="input" id="ddRotMin" style="width:64px" value="-1.5">~<input class="input" id="ddRotMax" style="width:64px" value="1.5">度</span>
        <span>帧率<input class="input" id="ddFpsMin" style="width:64px" value="24">~<input class="input" id="ddFpsMax" style="width:64px" value="30"></span>
      </div>
      <div class="row" style="gap:6px;margin-top:4px">
        <label class="k"><input type="checkbox" id="ddFlip"> 随机水平镜像</label>
        <label class="k"><input type="checkbox" id="ddSplit"> 按镜头分段处理（需 video_split.exe）</label>
      </div>
      <div class="row" style="gap:6px;margin-top:4px">
        <label class="k"><input type="radio" name="ddBr" value="1" checked> 码率倍率</label>
        <input class="input" id="ddMultMin" style="width:64px" value="1.05">~<input class="input" id="ddMultMax" style="width:64px" value="1.95">
        <label class="k"><input type="radio" name="ddBr" value="2"> 固定码率</label>
        <input class="input" id="ddFixed" style="width:80px" value="3000">k
      </div>` : ''}
    ${kind === 'rename' ? `
      <div class="hint" style="margin-top:6px">规则：去掉 #话题 串、去空格，只保留汉字/字母数字/-/_</div>
      <div class="row" style="margin-top:6px">
        <label class="k"><input type="checkbox" id="renameTitle" onchange="$('#titleLenRow').style.display=this.checked?'':'none'"> AI 改标题</label>
        <span id="titleLenRow" style="display:none">标题字数
          <input class="input" id="titleLen" type="number" min="5" max="60" value="30" style="width:80px"></span>
      </div>
      <div class="row" style="margin-top:6px">
        <button class="btn ghost sm" onclick="toolPickFolderFiles()">导入整个文件夹</button>
        <button class="btn ghost sm" onclick="renamePreview()">预览新文件名</button>
      </div>
      <div id="renamePreview"></div>` : ''}
    ${kind === 'framerec' ? `
      <div class="row" style="margin-top:6px">
        <label class="k"><input type="checkbox" id="frameStory"> 同时识别背景与剧情（写 _background.json / _juqing.json）</label>
      </div>
      <div class="hint" style="margin-top:4px">画面识别固定用 qwen3-vl-flash；剧情用「AI模型配置 · 分析剧情」槽位。</div>` : ''}
    ${kind === 'lipimg' || kind === 'lipvideo' ? `
      <div class="row"><label class="k">${kind === 'lipimg' ? '人物图片' : '人物视频'}</label>
        <input class="input grow" id="lipPerson" placeholder="点右侧选择">
        <button class="btn ghost" onclick="pickFileInto('lipPerson', false, '${kind === 'lipimg' ? 'image' : 'video'}', null, '${kind === 'lipimg' ? 'image' : 'video'}')">选择</button>
      </div>
      <div class="row" style="margin-top:6px"><label class="k">${kind === 'lipimg' ? '驱动音频' : '音频文件'}</label>
        <input class="input grow" id="lipAudio" placeholder="mp3 / wav / m4a / aac / flac">
        <button class="btn ghost" onclick="pickFileInto('lipAudio', false, 'audio', null, 'audio')">选择</button>
      </div>
      ${kind === 'lipimg' ? `
        <div class="row" style="margin-top:6px;gap:10px">
          <label class="k">驱动方式</label>
          <select class="input" id="lipMode" style="width:130px"><option value="audio">音频驱动</option><option value="text">文本驱动</option></select>
          <label class="k">版本</label>
          <select class="input" id="lipQuality" style="width:110px"><option value="standard">标准版 0.06 元/秒</option><option value="max">高清版 0.08 元/秒</option></select>
        </div>
        <div class="row" style="margin-top:6px"><label class="k">提示词</label>
          <input class="input grow" id="lipPrompt" placeholder="可选，画面/动作描述"></div>
        <div class="row" style="margin-top:6px"><label class="k">配音文案</label>
          <input class="input grow" id="lipContent" placeholder="文本驱动时必填"></div>` : `
        <div class="row" style="margin-top:6px"><label class="k">模型号</label>
          <input class="input grow" id="lipModel" placeholder="留空自动取对口型功能第一个可用模型"></div>`}
      <div id="lipStatus" class="hint" style="margin-top:6px"></div>` : ''}
    ${kind === 'djparse' ? `
      <div class="row" style="margin-top:6px">
        <label class="k"><input type="checkbox" id="djOnlyPending" checked> 只解析未解析过的（已有缓存跳过）</label>
      </div>
      <div id="djStatus" class="hint"></div>` : ''}
    ${kind === 'vinfo' ? `
      <div class="row"><label class="k">保存目录</label>
        <input class="input grow" id="toolDir" placeholder="留空则输出到任务输出目录">
        <button class="btn ghost" onclick="pickDir('toolDir')">选择</button>
      </div>
      <div class="row"><label class="k">文件名</label>
        <input class="input grow" id="toolName" placeholder="默认用视频原名"></div>
      <div id="vinfoBox" style="margin-top:8px"></div>` : ''}
    ${kind === 'rewrite' || kind === 'title' ? `<div class="row"><label class="k">${kind === 'title' ? '标题风格' : '改写强度'}</label>
        <select class="input" id="toolMode" style="width:200px">
          <option value="simple">简单修改</option><option value="deep">深度修改</option><option value="no_change">不改写</option>
        </select></div>` : ''}
    ${kind === 'split' ? `<div class="row"><label class="k">每行字数</label>
        <input class="input" id="splitChars" type="number" min="4" max="60" value="${(S.settings && S.settings.jianying && S.settings.jianying.sub_max_chars) || 16}" style="width:100px"></div>` : ''}
    ${kind === 'wm' ? `<div class="row"><label class="k">水印区域</label>
        <input class="input" id="wmX" placeholder="x" style="width:70px" value="0">
        <input class="input" id="wmY" placeholder="y" style="width:70px" value="0">
        <input class="input" id="wmW" placeholder="w" style="width:70px" value="300">
        <input class="input" id="wmH" placeholder="h" style="width:70px" value="120"></div>` : ''}
    ${kind === 'aiimg' ? `<div class="row" style="margin-top:6px"><label class="k">画面比例</label>
        <select class="input" id="aiImgSize" style="width:190px">
          <option value="1080x1920">9:16 竖版</option>
          <option value="1920x1080">16:9 横版</option>
          <option value="1024x1024">1:1 方图</option>
        </select></div>` : ''}
    ${kind === 'qual' ? `<div class="row"><label class="k">放大倍数</label>
        <select class="input" id="qualScale" style="width:120px"><option>2</option><option>1</option></select></div>` : ''}
    ${need.jy ? `
      <div class="row"><label class="k">草稿目录</label>
        <input class="input grow" id="jyDir" value="${esc(JY.dir)}" placeholder="剪映草稿存放目录（如 …\\Documents\\JianyingPro\\User Data\\Projects\\com.lveditor.draft）">
        <button class="btn ghost" onclick="pickDir('jyDir')">选择</button>
        <button class="btn primary" onclick="jyScan()">扫描草稿</button>
      </div>
      <div class="hint" id="jyStatus">${esc(JY.msg || '')}</div>
      <div class="jy-grid" id="jyDrafts">${jyDraftsHtml()}</div>
      <div class="row" style="margin-top:8px"><label class="k">导出目录</label>
        <input class="input grow" id="jyExportDir" value="${esc(JY.exportDir)}" placeholder="片段导出到这里（必填）">
        <button class="btn ghost" onclick="pickDir('jyExportDir')">选择</button>
      </div>
      <div class="row" style="margin-top:8px"><button class="btn primary" onclick="jyExport()">导出</button></div>
      <div id="jyResult" style="margin-top:8px">${JY.resultHtml || ''}</div>` : ''}
    <div id="toolResult" style="margin-top:10px"></div>
  `, kind === 'jyexport'
    ? [{ t: '关闭', cls: 'ghost', fn: closeModal }]
    : [
      { t: '开始', cls: 'primary', fn: () => runTool(kind) },
      { t: '关闭', cls: 'ghost', fn: closeModal }
    ]);
}

let toolFiles = [];
function pickToolFiles(multi, kind) {
  // 多选是"往列表里继续加"，不要每次打开都清空；单选每次重置
  if (!multi) toolFiles = [];
  folderMode = false;
  pickerMode = { multi: !!multi, kind: kind || 'video', cb: null, target: null, key: null, tool: true };
  showBrowser(prevDir || '', !!multi);
}
function clearToolFiles() {
  toolFiles = [];
  const list = document.getElementById('multiList');
  if (list) list.innerHTML = '';
}

// 批量合并：选文件夹（每个文件夹一部剧）
let toolDirs = [];
function toolPickDirs() {
  pickerMode = { multi: false, kind: 'video', cb: p => {
    if (toolDirs.includes(p)) { toast('该文件夹已加入', 'err'); return; }
    toolDirs.push(p);
    renderToolDirs();
  }, target: null, key: null };
  folderMode = false;
  showBrowser(prevDir || '', false, true);
}
function toolClearDirs() { toolDirs = []; renderToolDirs(); }
function renderToolDirs() {
  const el = document.getElementById('dirList');
  if (el) el.innerHTML = toolDirs.length
    ? toolDirs.map((d, i) => `${i + 1}. ${esc(d)}`).join('<br>')
    : '';
}
// 重命名：导入整个文件夹里的文件（原版 Directory.GetFiles，不递归）
async function toolPickFolderFiles() {
  pickerMode = { multi: false, kind: 'video', cb: async p => {
    const r = await api('/api/tool', { tool: 'list_files', dir: p });
    if (!r.ok) { toast(r.error, 'err'); return; }
    let added = 0;
    (r.files || []).forEach(f => { if (!toolFiles.includes(f)) { toolFiles.push(f); added++; } });
    const list = document.getElementById('multiList');
    if (list) list.innerHTML = toolFiles.map((x, i) => `${i + 1}. ${esc(x.split('\\').pop())}`).join('<br>');
    toast(`已加入 ${added} 个文件（共 ${toolFiles.length} 个）`, 'ok');
  }, target: null, key: null };
  folderMode = false;
  showBrowser(prevDir || '', false, true);
}
async function renamePreview() {
  const box = document.getElementById('renamePreview');
  if (!toolFiles.length) { box.innerHTML = '<div class="hint red">请先导入要重命名的文件</div>'; return; }
  box.innerHTML = '<div class="hint">预览中…</div>';
  const r = await api('/api/tool', { tool: 'rename_preview', files: toolFiles });
  if (!r.ok) { box.innerHTML = `<div class="hint red">${esc(r.error)}</div>`; return; }
  const rows = r.items.map(it => {
    const same = it.old === it.new;
    return `<tr><td style="padding:3px 6px">${esc(it.old)}</td><td style="padding:3px 6px">→</td>
      <td style="padding:3px 6px;color:${same ? '#777' : '#3ddc84'}">${esc(it.new)}</td></tr>`;
  }).join('');
  box.innerHTML = `<div class="hint" style="margin:8px 0 4px">共 ${r.count} 个文件</div>
    <div style="max-height:220px;overflow:auto"><table style="font-size:12px;width:100%">${rows}</table></div>`;
}
async function loadVinfo() {
  const box = document.getElementById('vinfoBox');
  const path = document.getElementById('toolPath') ? document.getElementById('toolPath').value.trim() : '';
  if (!box || !path) return;
  box.innerHTML = '<div class="hint">检查中…</div>';
  const r = await api('/api/tool', { tool: 'vinfo', input: path });
  if (!r.ok) { box.innerHTML = `<div class="hint red">${esc(r.error)}</div>`; return; }
  const badge = (ok, label) => `<span style="display:inline-block;padding:2px 8px;border-radius:10px;margin-right:6px;font-size:12px;
      background:${ok ? '#13291c' : '#2a2a2a'};color:${ok ? '#3ddc84' : '#999'}">${label}${ok ? ' 已识别 ✓' : ' 未识别'}</span>`;
  const nameEl = document.getElementById('toolName');
  if (nameEl && !nameEl.value) nameEl.value = r.default_name || '';
  box.innerHTML = `<div class="hint" style="margin-bottom:6px">${esc(r.name)} · ${fmtDur(r.duration)} · ${r.width}×${r.height} · ${fmtSize(r.size)}</div>
    <div>${badge(r.has_subtitle, '字幕')}${badge(r.has_hua, '画面')}${badge(r.has_juqing, '剧情')}</div>`;
}
function fmtDur(s) {
  s = Math.max(0, Math.round(s || 0));
  const m = Math.floor(s / 60), ss = s % 60;
  return `${m}:${String(ss).padStart(2, '0')}`;
}
async function runTool(kind) {
  const MAP = { triple: 'triple_cover', qual: 'quality', wm: 'watermark', split: 'split_lines' };
  if (MAP[kind]) kind = MAP[kind];
  const out = $('#toolResult');
  out.innerHTML = '<span class="hint">处理中…</span>';
  const path = $('#toolPath') ? $('#toolPath').value.trim() : '';
  const text = $('#toolText') ? $('#toolText').value : '';

  // 视频信息：把视频与已识别缓存一起导出
  if (kind === 'vinfo') {
    if (!path) { out.innerHTML = '<span class="hint red">请先选择视频</span>'; return; }
    const body = { tool: 'vinfo_extract', input: path, dir: $('#toolDir') ? $('#toolDir').value.trim() : '', name: $('#toolName') ? $('#toolName').value.trim() : '' };
    const r = await api('/api/tool', body);
    if (!r.ok) { out.innerHTML = `<span class="hint red">${esc(r.error)}</span>`; return; }
    const miss = (r.skipped || []).length ? `<div class="hint" style="margin-top:4px">未识别（已跳过）：${esc(r.skipped.join('、'))}</div>` : '';
    out.innerHTML = `<div class="hint green">提取完成，共 ${r.count} 个文件</div>
      <div class="hint" style="margin-top:4px">${esc(r.dir)}</div>${miss}
      <div class="row" style="margin-top:6px"><span class="link" onclick="openPath('${esc(r.dir)}')">打开目录</span></div>`;
    return;
  }

  // 反推提示词（原版 ToolsReverseVideoPrompt）
  if (kind === 'revprompt') {
    if (!path) { out.innerHTML = '<span class="hint red">请先导入视频文件</span>'; return; }
    out.innerHTML = '<span class="hint">正在压缩视频并反推，可能需要几分钟…</span>';
    const r = await api('/api/tool', { tool: 'reverse_prompt', input: path });
    if (!r.ok) { out.innerHTML = `<span class="hint red">${esc(r.error)}</span>`; return; }
    out.innerHTML = `<div class="hint green">反推完成</div>
      <textarea class="input" id="revText" style="width:100%;height:200px;margin-top:8px">${esc(r.text)}</textarea>
      <div class="row"><span class="link" onclick="copyRevText()">复制</span></div>`;
    return;
  }

  // AI 生成图片（原版 ToolsAiImage）
  if (kind === 'aiimg') {
    const prompt = ($('#toolText') ? $('#toolText').value : '').trim();
    if (!prompt) { out.innerHTML = '<span class="hint red">请输入画面描述</span>'; return; }
    out.innerHTML = '<span class="hint">正在生成图片…</span>';
    const r = await api('/api/tool', { tool: 'imggen', prompt, size: $('#aiImgSize') ? $('#aiImgSize').value : '1024x1024' });
    if (!r.ok) { out.innerHTML = `<span class="hint red">${esc(r.error)}</span>`; return; }
    out.innerHTML = `<div class="hint green">已生成 · ${esc(r.size)} · ${Math.round((r.bytes || 0) / 1024)} KB · ${r.ms} ms</div>
      <img src="${esc(r.url)}" style="max-width:100%;max-height:56vh;margin-top:8px;border-radius:6px;display:block">
      <div class="hint" style="margin-top:6px;word-break:break-all">${esc(r.file)}</div>
      <div class="row" style="margin-top:6px">
        <span class="link" onclick="openPath('${esc(r.file).replace(/\\/g, '\\\\')}')">打开目录</span>
      </div>`;
    return;
  }

  // 帧识别（原版 ToolsFrameRecognition）
  if (kind === 'framerec') {
    if (!toolFiles.length) { out.innerHTML = '<span class="hint red">请先导入视频文件</span>'; return; }
    out.innerHTML = '<span class="hint">正在切镜头、抽帧识别画面，长视频较慢…</span>';
    const r = await api('/api/tool', {
      tool: 'frame_recog', files: toolFiles,
      auto_story: !!($('#frameStory') && $('#frameStory').checked)
    });
    if (!r.ok) { out.innerHTML = `<span class="hint red">${esc(r.error)}</span>`; return; }
    const rows = (r.items || []).map(it => {
      if (!it.ok) return `<div class="hint red">${esc(it.name)}：${esc(it.error)}</div>`;
      const bg = it.background ? ` · <span class="link" onclick="openPath('${esc(it.background)}')">背景</span>` : '';
      const jq = it.juqing ? ` · <span class="link" onclick="openPath('${esc(it.juqing)}')">剧情</span>` : '';
      const note = it.note ? `<div class="hint">${esc(it.note)}</div>` : '';
      return `<div class="hint">${esc(it.name)}：完成 · ${it.count} 段 · <a class="link" href="${esc(it.url)}" target="_blank">_hua.json</a>${bg}${jq}</div>${note}`;
    }).join('');
    out.innerHTML = `<div class="hint green">批量识别完成！成功 ${r.success} 个，失败 ${r.failed} 个，共 ${r.total} 个</div>${rows}`;
    return;
  }

  // 短剧批量解析（原版 ToolsDuanjuParseBatch）
  if (kind === 'djparse') {
    if (!toolFiles.length) { out.innerHTML = '<span class="hint red">请先导入短剧视频</span>'; return; }
    out.innerHTML = '<span class="hint">正在批量识别（每集几十秒到几分钟，请勿关闭）…</span>';
    const r = await api('/api/tool', {
      tool: 'duanju_parse', files: toolFiles,
      only_pending: !!($('#djOnlyPending') && $('#djOnlyPending').checked)
    });
    if (!r.ok) { out.innerHTML = `<span class="hint red">${esc(r.error)}</span>`; return; }
    const rows = (r.items || []).map(it => it.ok
      ? `<div class="hint">${esc(it.name)}：${it.skipped ? '已解析（跳过）' : `已解析 · ${it.groups} 个场景组 · <span class="link" onclick="openPath('${esc(it.sibling || '')}')">_duanju_scene.json</span>`}</div>`
      : `<div class="hint red">${esc(it.name)}：${esc(it.status)}</div>`).join('');
    out.innerHTML = `<div class="hint green">批量解析完成！成功 ${r.success} 个，失败 ${r.failed} 个，共 ${r.total} 个</div>${rows}`;
    return;
  }

  // 图片/视频对口型（原版 ToolsImgDuiKouXing / ToolsVideoDuiKouXing）
  if (kind === 'lipimg' || kind === 'lipvideo') {
    const person = ($('#lipPerson') ? $('#lipPerson').value : '').trim();
    const audio = ($('#lipAudio') ? $('#lipAudio').value : '').trim();
    if (!person) {
      out.innerHTML = `<span class="hint red">${kind === 'lipimg' ? '请先导入核心人物图片。' : '请先上传人物口播视频。'}</span>`;
      return;
    }
    const mode = kind === 'lipimg' && $('#lipMode') ? $('#lipMode').value : 'audio';
    const content = $('#lipContent') ? $('#lipContent').value.trim() : '';
    if (mode === 'text' && !content) { out.innerHTML = '<span class="hint red">文本驱动模式请先输入配音文案内容。</span>'; return; }
    if (mode !== 'text' && !audio) { out.innerHTML = `<span class="hint red">${kind === 'lipimg' ? '请先上传驱动音频/参考音色。' : '请先上传音频文件。'}</span>`; return; }
    if (kind === 'lipimg' && !window.__lipForce) {
      const cf = await api('/api/tool', { tool: 'lip_confirm', quality: $('#lipQuality') ? $('#lipQuality').value : 'standard', mode });
      if (cf.ok) {
        out.innerHTML = `<div class="hint" style="white-space:pre-line">${esc(cf.text)}</div>
          <div class="row" style="margin-top:8px"><button class="btn primary" onclick="window.__lipForce=1;runTool('lipimg')">确认开始生成</button></div>`;
        return;
      }
    }
    window.__lipForce = 0;
    out.innerHTML = '<span class="hint">正在上传素材并排队生成（5 秒查询一次，可能几分钟）…</span>';
    const body = {
      tool: 'lip_sync', kind: kind === 'lipimg' ? 'img' : 'video',
      person, audio, mode, content,
      prompt: $('#lipPrompt') ? $('#lipPrompt').value.trim() : '',
      quality: $('#lipQuality') ? $('#lipQuality').value : 'standard',
      model: $('#lipModel') ? $('#lipModel').value.trim() : ''
    };
    const r = await api('/api/tool', body);
    if (!r.ok) { out.innerHTML = `<span class="hint red">${esc(r.error)}</span>`; return; }
    out.innerHTML = `<div class="hint green">${esc(r.status || '生成完成')}</div>
      ${r.cover ? `<img src="${r.cover}" style="width:180px;border-radius:8px;border:1px solid #333;margin:6px 0">` : ''}
      <div class="row"><span class="link" onclick="openPath('${esc(r.file)}')">打开成片</span>
      <span class="link" onclick="window.open('${r.url}')">在线预览</span></div>`;
    return;
  }

  // 批量重命名
  if (kind === 'rename') {
    if (!toolFiles.length) { out.innerHTML = '<span class="hint red">请先导入文件</span>'; return; }
    const body = {
      tool: 'rename_run', files: toolFiles,
      rename_title: !!($('#renameTitle') && $('#renameTitle').checked),
      max_len: $('#titleLen') ? +$('#titleLen').value || 30 : 30
    };
    const r = await api('/api/tool', body);
    if (!r.ok) { out.innerHTML = `<span class="hint red">${esc(r.error)}</span>`; return; }
    const rows = (r.items || []).map(it => `<tr><td style="padding:2px 6px">${esc(it.old)}</td><td style="padding:2px 6px">→</td>
      <td style="padding:2px 6px">${esc(it.new || '')}</td><td style="padding:2px 6px;color:#888">${esc(it.status)}</td></tr>`).join('');
    out.innerHTML = `<div class="hint green">成功 ${r.done}，跳过 ${r.skipped}，失败 ${r.failed}</div>
      <div style="max-height:240px;overflow:auto;margin-top:6px"><table style="font-size:12px;width:100%">${rows}</table></div>`;
    toolFiles = [];
    const list = $('#multiList'); if (list) list.innerHTML = '';
    return;
  }

  // 批量合并（文件夹模式）
  if (kind === 'mergebatch') {
    if (toolDirs.length) {
      const body = { tool: 'merge_batch', dirs: toolDirs, dir: $('#toolDir') ? $('#toolDir').value.trim() : '' };
      const r = await api('/api/tool', body);
      if (!r.ok) { out.innerHTML = `<span class="hint red">${esc(r.error)}</span>`; return; }
      const ok = (r.files || []).map((f, i) => `<div class="row"><span class="hint">${esc(f.split('\\').pop())}</span>
        <span class="link" onclick="window.open('${r.urls[i]}')">打开</span></div>`).join('');
      const bad = (r.failed || []).map(x => `<div class="hint red">${esc(x.name)}：${esc(x.error)}</div>`).join('');
      out.innerHTML = `${ok || '<div class="hint">没有生成任何文件</div>'}${bad}`;
      return;
    }
    kind = 'merge';
  }

  // 视频去重（参数区间随机 + 码率模式）
  if (kind === 'dedup') {
    if (!toolFiles.length) { out.innerHTML = '<span class="hint red">请先导入视频</span>'; return; }
    const num = (id, d) => { const el = $('#' + id); const v = el ? parseFloat(el.value) : NaN; return isNaN(v) ? d : v; };
    const br = (document.querySelector('input[name="ddBr"]:checked') || {}).value === '2' ? 2 : 1;
    const cfg = {
      brightness_min: num('ddBriMin', -0.05), brightness_max: num('ddBriMax', 0.05),
      contrast_min: num('ddConMin', 0.95), contrast_max: num('ddConMax', 1.05),
      saturation_min: num('ddSatMin', 0.95), saturation_max: num('ddSatMax', 1.05),
      sharpen_min: num('ddShaMin', 1.0), sharpen_max: num('ddShaMax', 1.2),
      zoom_min: num('ddZoomMin', 0.02), zoom_max: num('ddZoomMax', 0.15),
      rotate_min: num('ddRotMin', -1.5), rotate_max: num('ddRotMax', 1.5),
      fps_min: num('ddFpsMin', 24), fps_max: num('ddFpsMax', 30),
      flip_enabled: !!($('#ddFlip') && $('#ddFlip').checked),
      split_mode: ($('#ddSplit') && $('#ddSplit').checked) ? 2 : 1,
      bitrate_mode: br,
      bitrate_mult_min: num('ddMultMin', 1.05), bitrate_mult_max: num('ddMultMax', 1.95),
      bitrate_fixed: num('ddFixed', 3000)
    };
    const r = await api('/api/tool', { tool: 'dedup', files: toolFiles, dir: $('#toolDir') ? $('#toolDir').value.trim() : '', cfg });
    if (!r.ok) { out.innerHTML = `<span class="hint red">${esc(r.error)}</span>`; return; }
    const rows = (r.items || []).map(it => {
      const p = it.params;
      const info = p ? `亮度 ${p.brightness.toFixed(3)} · 对比 ${p.contrast.toFixed(3)} · 饱和 ${p.saturation.toFixed(3)} · 锐化 ${p.sharpen.toFixed(2)} · 缩放 ${(p.zoom * 100).toFixed(1)}% · 旋转 ${p.rotate.toFixed(2)}° · ${p.flip ? '镜像 ' : ''}${p.fps.toFixed(1)}fps · ${p.bitrate_kbps}k` : esc(it.error || '');
      return `<tr><td style="padding:3px 6px">${esc(it.old)}</td>
        <td style="padding:3px 6px;color:#8ab4f8">${esc(it.new || '')}</td>
        <td style="padding:3px 6px;color:#888;font-size:11px">${info}</td></tr>`;
    }).join('');
    out.innerHTML = `<div class="hint green">成功 ${r.done}，失败 ${r.failed}</div>
      <div style="max-height:260px;overflow:auto;margin-top:6px"><table style="font-size:12px;width:100%">${rows}</table></div>`;
    return;
  }

  // 消重专家：多文件逐个随机化处理
  if (kind === 'dedupexpert') {
    if (!toolFiles.length) { out.innerHTML = '<span class="hint red">请先导入视频</span>'; return; }
    const r = await api('/api/tool', {
      tool: 'dedup_expert', files: toolFiles,
      dir: $('#toolDir') ? $('#toolDir').value.trim() : '',
      auto_title: !!($('#dedupTitle') && $('#dedupTitle').checked)
    });
    if (!r.ok) { out.innerHTML = `<span class="hint red">${esc(r.error)}</span>`; return; }
    const rows = (r.items || []).map(it => {
      const p = it.params;
      const info = p ? `缩放 ${(p.scale * 100).toFixed(1)}% · 速度 ${p.speed.toFixed(3)}× · 色相 ${p.hue.toFixed(1)} · ${p.fps.toFixed(1)}fps · ${p.width}×${p.height} · ${p.bitrate_kbps}k` : esc(it.error || '');
      return `<tr><td style="padding:3px 6px">${esc(it.old)}</td>
        <td style="padding:3px 6px;color:#8ab4f8">${esc(it.new || '')}</td>
        <td style="padding:3px 6px;color:#888;font-size:11px">${info}</td></tr>`;
    }).join('');
    out.innerHTML = `<div class="hint green">成功 ${r.done}，失败 ${r.failed}</div>
      <div style="max-height:260px;overflow:auto;margin-top:6px"><table style="font-size:12px;width:100%">${rows}</table></div>
      ${r.done ? `<div class="row" style="margin-top:6px"><span class="link" onclick="openPath('${esc((r.items.find(i => i.file) || {}).file || '')}')">打开目录</span></div>` : ''}`;
    return;
  }

  let body = { tool: kind, input: path, text };
  if (kind === 'compress' || kind === 'transcode') {
    body.dir = $('#toolDir') ? $('#toolDir').value.trim() : '';
    body.name = $('#toolName') ? $('#toolName').value.trim() : '';
    if (!path) { out.innerHTML = '<span class="hint red">请先选择视频</span>'; return; }
    const r = await api('/api/tool', body);
    if (!r.ok) { out.innerHTML = `<span class="hint red">${esc(r.error)}</span>`; return; }
    out.innerHTML = `<div class="hint green">完成（${esc(r.mode || '')}）</div>
      <div class="row"><span class="link" onclick="openPath('${esc(r.file)}')">打开</span>
      <span class="link" onclick="window.open('${r.url}')">播放</span></div>
      <video src="${r.url}" controls style="max-width:100%;border-radius:6px;margin-top:8px"></video>`;
    return;
  }
  if (kind === 'watermark') {
    body.regions = [{
      x: +$('#wmX').value || 0, y: +$('#wmY').value || 0,
      w: +$('#wmW').value || 300, h: +$('#wmH').value || 120
    }];
  }
  if (kind === 'quality') body.scale = +$('#qualScale').value || 2;
  if (kind === 'rewrite' || kind === 'title') body.mode = $('#toolMode') ? $('#toolMode').value : 'simple';
  if (kind === 'split_lines') body.max_chars = ($('#splitChars') ? +$('#splitChars').value : 0) || S.settings.jianying.sub_max_chars;
  if (kind === 'merge') body.inputs = toolFiles.length ? toolFiles : (path ? [path] : []);
  // 批量提取视频文案（原版 ToolsTextExtract：链接 → 云端提取 → 文案_n.txt）
  if (kind === 'text') {
    const links = ($('#toolLinks') ? $('#toolLinks').value : '').trim();
    if (!links) { out.innerHTML = '<span class="hint red">请先输入视频链接</span>'; return; }
    out.innerHTML = '<span class="hint">正在提交并等待提取…</span>';
    const r = await api('/api/tool', {
      tool: 'text_extract', links,
      save_dir: $('#toolDir') ? $('#toolDir').value.trim() : ''
    });
    if (!r.ok) { out.innerHTML = `<span class="hint red">${esc(r.error)}</span>`; return; }
    const rows = (r.items || []).map(it => it.ok
      ? `<div class="hint">${esc(it.link)}：${esc(it.status)} <span class="link" onclick="openPath('${esc(it.saved)}')">打开</span></div>
         <textarea class="input" style="width:100%;height:90px;margin:4px 0 8px">${esc(it.content || '')}</textarea>`
      : `<div class="hint red">${esc(it.link)}：${esc(it.status)}</div>`).join('');
    out.innerHTML = `<div class="hint green">提取完成！成功 ${r.success} 个，失败 ${r.failed} 个，共 ${r.total} 个</div>${rows}`;
    return;
  }

  // 批量提取音频文案（原版 ToolsAudioToTxt：本机/火山识别 → 源文件旁 txt/srt）
  if (kind === 'sub') {
    if (!toolFiles.length) { out.innerHTML = '<span class="hint red">请先导入音频文件</span>'; return; }
    out.innerHTML = '<span class="hint">正在批量识别（每个文件几十秒到几分钟）…</span>';
    const r = await api('/api/tool', {
      tool: 'audio_to_txt', files: toolFiles,
      format: $('#subFmt') ? $('#subFmt').value : 'txt',
      line_break: !!($('#subLine') && $('#subLine').checked)
    });
    if (!r.ok) { out.innerHTML = `<span class="hint red">${esc(r.error)}</span>`; return; }
    const rows = (r.items || []).map(it => it.ok
      ? `<div class="hint">${esc(it.name)}：${it.segments} 段 · ${esc(it.engine)} · <span class="link" onclick="openPath('${esc(it.saved)}')">打开</span></div>`
      : `<div class="hint red">${esc(it.name)}：${esc(it.status)}</div>`).join('');
    out.innerHTML = `<div class="hint green">批量识别完成！成功 ${r.success} 个，失败 ${r.failed} 个</div>${rows}`;
    return;
  }
  const r = await api('/api/tool', body);
  if (!r.ok) { out.innerHTML = `<span class="hint red">${esc(r.error)}</span>`; return; }
  if (r.text) {
    out.innerHTML = `<textarea class="input" style="width:100%;height:180px">${esc(r.text)}</textarea>`;
    return;
  }
  if (r.title) { out.innerHTML = `<div style="font-size:15px;color:#fff">${esc(r.title)}</div>`; return; }
  if (r.lines) {
    out.innerHTML = `<div class="hint">共 ${r.count} 行</div>
      <textarea class="input" style="width:100%;height:180px">${esc(r.lines.join('\n'))}</textarea>`;
    return;
  }
  if (r.urls) {
    out.innerHTML = `<div class="hint green">已生成 ${r.urls.length} 张</div>
      <div style="display:flex;gap:8px;margin-top:8px;flex-wrap:wrap">
      ${r.urls.map(u => `<img src="${u}" style="width:120px;border-radius:6px;border:1px solid #333">`).join('')}</div>`;
    return;
  }
  if (r.url) {
    out.innerHTML = `<div class="hint green">完成</div>
      <div class="row"><span class="link" onclick="openPath('${esc(r.file)}')">打开目录</span>
      <span class="link" onclick="window.open('${r.url}')">打开文件</span></div>`;
    if (/\.(jpg|png)$/i.test(r.file || '')) out.innerHTML += `<img src="${r.url}" style="max-width:100%;border-radius:6px;margin-top:8px">`;
    if (/\.mp4$/i.test(r.file || '')) out.innerHTML += `<video src="${r.url}" controls style="max-width:100%;border-radius:6px;margin-top:8px"></video>`;
    return;
  }
  out.innerHTML = '<span class="hint">完成</span>';
}

// ------------------------------------------------------------------ 弹层 / 通用
function showModal(title, body, buttons = []) {
  $('#modalRoot').innerHTML = `<div class="modal-mask" onclick="if(event.target===this)closeModal()">
    <div class="modal">
      <div class="modal-head"><h3>${esc(title)}</h3><span class="x" onclick="closeModal()">✕</span></div>
      <div class="modal-body">${body}</div>
      <div class="modal-foot">${buttons.map((b, i) => `<button class="btn ${b.cls || ''}" data-i="${i}">${b.t}</button>`).join('')}</div>
    </div></div>`;
  $$('.modal-foot .btn').forEach((el, i) => el.onclick = buttons[i].fn);
}
function closeModal() { $('#modalRoot').innerHTML = ''; }

function openPath(p) { api('/api/open', { path: p }); }
function playFile(p) { window.open('/api/file?path=' + encodeURIComponent(p)); }

function showGuide() {
  showModal('软件配置教程', `<div class="hint" style="line-height:2">
    1. 首页「算力AIKey」填自己的 API Key（OpenAI 兼容，如 deepseek / 通义 / 本地 vLLM）。<br>
    2. 「系统设置 → AI模型配置」给每个环节指定模型名。<br>
    3. 「系统设置 → 配音管理 → 参数配置」填火山 AppID/Token（或用本机 CosyVoice 参考音）。<br>
    4. 「系统设置 → 导出剪映配置」填剪映草稿目录（要剪映草稿就填，要直出可不填）。<br>
    5. 「系统设置 → 字幕提取配置」选本机识别或火山识别。<br>
    6. 回到首页或创作页导入视频 → 调参数 → 开始处理。<br><br>
    全程无授权、无机器码、无联网校验；换电脑直接拷程序即可用。
  </div>`, [{ t: '知道了', cls: 'primary', fn: closeModal }]);
}
function showApiHelp() {
  showModal('算力平台 / 自有 API', `<div class="hint" style="line-height:2">
    这里填的是「文案模型」的 OpenAI 兼容接口：<br>
    · base：形如 <code style="color:#9fd0ff">https://api.deepseek.com/v1</code><br>
    · key：对应平台的 API Key<br>
    只要兼容 <code>/chat/completions</code> 即可，本地 Ollama / vLLM 也支持（base 填 http://127.0.0.1:11434/v1 之类）。<br><br>
    配音与字幕识别是独立通道：火山（云端）或本机服务，见「系统设置」。
  </div>`, [{ t: '知道了', cls: 'primary', fn: closeModal }]);
}

// ------------------------------------------------------------------ 短剧解说（原版 DuanJuJieshuo）
const DJ = {
  file: '', brief: '', ana: null, items: [], busy: '', msg: '', res: null,
  kaitou: '', need_jieshuo: true, ratio: 30, yasuo: 'none', yasuo_think: false, lang: '中文',
  jieshuo_req: '', jiewei: '', burn: true, draft: true, out_name: '', draft_name: ''
};
const DJ_KAITOU = [['', '不加开头'], ['gouxue', '狗血开头（素材库）'], ['yuanpian', '原片素材开头']];
const DJ_YASUO = [['none', '不压缩'], ['auto', '自动压缩'], ['to30', '压缩到30%'], ['to50', '压缩到50%'],
  ['to80', '压缩到80%'], ['retell', '自动重述剧情']];
const DJ_LANGS = ['中文', '英语', '日语', '韩语', '西班牙语', '葡萄牙语'];
const DJ_TYPE = { narration: '解说', hua: '画面', srt: '字幕' };

function djSet(k, v) { DJ[k] = v; }
function djSec(x) { return (x || 0).toFixed(2) + 's'; }

function djPick() {
  pickerMode = { multi: false, kind: 'video', cb: (p) => djSetFile(p) };
  showBrowser(prevDir || '', false);
}

async function djSetFile(p) {
  DJ.file = p; DJ.brief = ''; DJ.ana = null; DJ.items = []; DJ.res = null;
  DJ.msg = ''; DJ.out_name = ''; DJ.draft_name = '';
  renderDuanju();
  const r = await api('/api/probe', { path: p });
  if (r.ok) { DJ.brief = r.brief || ''; }
  else toast(r.error, 'err');
  renderDuanju();
}

async function djParse() {
  if (!DJ.file) return toast('请先导入视频', 'err');
  DJ.busy = '解析中…'; DJ.msg = '正在识别字幕 + 多模态识别场景 + 剧情分析，请稍候'; renderDuanju();
  const r = await api('/api/duanju/analyze', { path: DJ.file });
  DJ.busy = '';
  if (!r.ok) { DJ.msg = ''; renderDuanju(); return toast(r.error, 'err'); }
  DJ.ana = r;
  DJ.msg = `解析完成：${r.group_count} 个场景 / ${r.scene_count} 个子片段`;
  renderDuanju();
}

async function djGenerate() {
  if (!DJ.file) return toast('请先导入视频', 'err');
  DJ.busy = '生成中…'; DJ.msg = '正在生成开头 + 正片解说文案（较慢，请耐心等待）'; renderDuanju();
  const r = await api('/api/duanju/generate', { path: DJ.file, kaitou_mode: DJ.kaitou, need_jieshuo: DJ.need_jieshuo,
    ratio_percent: DJ.ratio, yasuo_mode: DJ.yasuo, yasuo_think: DJ.yasuo_think, lang_name: DJ.lang, jieshuo_req: DJ.jieshuo_req,
    jiewei_path: DJ.jiewei });
  DJ.busy = '';
  if (!r.ok) { DJ.msg = '生成失败'; renderDuanju(); return toast(r.error, 'err'); }
  DJ.items = r.items || [];
  DJ.msg = `生成完成：${r.count} 段（可修改文案后导出）`;
  if (!DJ.draft_name) DJ.draft_name = '短剧_' + (DJ.file.split('\\').pop() || '').replace(/\.[^.]+$/, '');
  renderDuanju();
}

function djEditText(i, v) { if (DJ.items[i]) DJ.items[i].text = v; }

function djPayload() {
  return DJ.items.map(it => ({
    id: it.id, type: it.type || it.kind || 'hua', text: it.text || '', org: it.org || '',
    video_path: it.video_path || '', cover_path: it.cover_path || '',
    sta: +it.sta || 0, end: +it.end || 0, duration: +it.duration || 0
  }));
}

async function djExport(draftOnly) {
  if (!DJ.file) return toast('请先导入视频', 'err');
  if (!DJ.items.length) return toast('请先「开始生成」得到文案（或解析后重试）', 'err');
  DJ.busy = draftOnly ? '导出剪映草稿…' : '导出成片中…';
  DJ.msg = draftOnly ? '正在配音 + 生成剪映草稿' : '正在配音 → 基础画面 → 合流 → 烧字幕 → 草稿';
  renderDuanju();
  const r = await api('/api/duanju/export', {
    path: DJ.file, pipei: djPayload(), burn_sub: DJ.burn, draft: true,
    draft_name: DJ.draft_name, out_name: DJ.out_name
  });
  DJ.busy = '';
  if (!r.ok) { DJ.msg = '导出失败'; renderDuanju(); return toast(r.error, 'err'); }
  DJ.res = r;
  DJ.msg = draftOnly ? '剪映草稿已导出' : '成片已导出';
  renderDuanju();
  if (draftOnly) toast('草稿：' + (r.draft || r.draft_error || '未生成'), r.draft ? 'ok' : 'err');
  else toast('成片：' + r.out, 'ok');
}

function djAnaHtml() {
  const a = DJ.ana;
  if (!a) return '<div class="hint">未解析。点「解析视频」可先看场景与剧情分析（可选，直接生成也会自动解析）。</div>';
  const jq = a.juqing || {};
  const kd = (jq.kandian_list || []).map(x => `<span class="tag">${esc(x)}</span>`).join(' ');
  return `<div class="hint">场景 ${a.group_count} 个 / 子片段 ${a.scene_count} 个</div>
    ${jq.fenxi_juqing ? `<div class="row"><label class="k">剧情分析</label><div class="grow" style="line-height:1.8">${esc(jq.fenxi_juqing)}</div></div>` : ''}
    ${kd ? `<div class="row"><label class="k">看点</label><div class="grow">${kd}</div></div>` : ''}`;
}

function djItemsHtml() {
  if (!DJ.items.length) return '<div class="hint">还没有文案。点「3 · 开始生成」。</div>';
  const rows = DJ.items.map((it, i) => {
    const t = it.type || it.kind || 'hua';
    return `<tr>
      <td>${i + 1}</td>
      <td>${esc(DJ_TYPE[t] || t)}</td>
      <td>${t === 'narration'
        ? `<textarea class="input" style="height:52px" onchange="djEditText(${i}, this.value)">${esc(it.text || '')}</textarea>`
        : `<span class="hint">${esc((it.text || '').slice(0, 60))}</span>`}</td>
      <td>${djSec(it.sta)} - ${djSec(it.end)}</td>
      <td>${djSec(it.duration)}</td>
    </tr>`;
  }).join('');
  const total = DJ.items.reduce((s, it) => s + (+it.duration || 0), 0);
  return `<div class="hint" style="margin:6px 0">共 ${DJ.items.length} 段 · 预计成片时长 ${djSec(total)}</div>
    <table class="tbl"><thead><tr><th style="width:44px">#</th><th style="width:70px">类型</th>
    <th>文案（解说段可改）</th><th style="width:130px">原片区间</th><th style="width:80px">原片时长</th></tr></thead>
    <tbody>${rows}</tbody></table>`;
}

function renderDuanju() {
  $('#view').innerHTML = `
  <!-- 1 导入视频 -->
  <section class="card">
    <div class="card-head" onclick="toggleCard(this)"><span class="caret">▾</span><h3>1 · 导入视频</h3>
      <span class="hint" style="margin-left:auto">多模态识别场景 → 生成狗血开头 + 正片解说 → 匹配画面</span></div>
    <div class="card-body">
      <div class="row">
        <button class="btn blue" onclick="djPick()">导入视频</button>
        <button class="btn ghost" onclick="djParse()" ${DJ.busy ? 'disabled' : ''}>解析视频</button>
        <span class="hint" style="margin-left:8px">${DJ.file ? esc(DJ.file.split('\\').pop()) : '未选择'}</span>
      </div>
      ${DJ.brief ? `<div class="hint">${esc(DJ.brief)}</div>` : ''}
      ${DJ.msg ? `<div class="hint" style="color:#9fd0ff">${esc(DJ.busy || DJ.msg)}</div>` : ''}
      ${djAnaHtml()}
    </div>
  </section>

  <!-- 2 生成设置 -->
  <section class="card">
    <div class="card-head" onclick="toggleCard(this)"><span class="caret">▾</span><h3>2 · 生成设置</h3></div>
    <div class="card-body">
      <div class="row">
        <label class="k">开头方式：</label>
        <div class="grow" style="display:flex;gap:22px;flex-wrap:wrap">
          ${DJ_KAITOU.map(([v, n]) => rad('djk', v, n, DJ.kaitou, `onDjKaitou('${v}')`)).join('')}
        </div>
      </div>
      <div class="row" style="margin-left:88px">
        ${chk('djJieshuo', '生成解说（不勾选＝只按剧情精简/重排画面，纯片）', DJ.need_jieshuo, "djSet('need_jieshuo', this.checked); renderDuanju()")}
      </div>
      <div class="row">
        <label class="k">解说比例：</label>
        <div class="grow">${slider('djRatio', 10, 100, 5, DJ.ratio, "djSet('ratio', this.valueAsNumber)", 'v => Math.round(v) + "%"')}</div>
        <span class="hint">解说词占视频的比例，数值越高解说旁白越多、原片越少</span>
      </div>
      <div class="row" style="align-items:flex-start">
        <label class="k" style="padding-top:5px">压缩剧情：</label>
        <div class="grow">
          <div class="row" style="margin:0;gap:10px;flex-wrap:wrap">
            ${DJ_YASUO.map(([v, n]) => pill('djy', v, n, DJ.yasuo, `djSet('yasuo','${v}'); renderDuanju()`)).join('')}
          </div>
          <div class="hint" style="margin-top:8px;line-height:1.7">不压缩：保留全部片段，不做删减。<br>自动压缩：由 AI 自动判断压缩程度并挑选保留片段。<br>压缩到30%/50%/80%：由 AI 结合实际情况压缩，最终保留片段累计时长约为原片段的对应比例。<br>自动重述剧情：可删除冗余片段、打乱画面顺序重排，重排后直接连播仍完整连贯，且画面不重复、对话不断句。</div>
        </div>
      </div>
      <div class="row" style="align-items:flex-start">
        <label class="k" style="padding-top:5px">压缩剧情是否开启思考模式：</label>
        <div class="grow">
          <div class="row" style="margin:0;gap:10px">
            ${pill('djthink', '0', '不开启', DJ.yasuo_think ? '1' : '0', `djSet('yasuo_think', false); renderDuanju()`)}
            ${pill('djthink', '1', '开启', DJ.yasuo_think ? '1' : '0', `djSet('yasuo_think', true); renderDuanju()`)}
          </div>
          <div class="hint" style="margin-top:8px;line-height:1.7">开启后 AI 在挑选剧情片段时会进入深度思考模式，挑片更连贯、更少切断台词，但等待时间更长。</div>
        </div>
      </div>
      <div class="row">
        <label class="k">输出语言：</label>
        <select class="input" style="width:150px" onchange="djSet('lang', this.value)">
          ${DJ_LANGS.map(n => `<option ${DJ.lang === n ? 'selected' : ''}>${n}</option>`).join('')}
        </select>
      </div>
      <div class="row">
        <label class="k">解说要求：</label>
        <textarea class="input grow" style="height:64px" placeholder="可留空。例如：多讲人物心理，少念台词" onchange="djSet('jieshuo_req', this.value)">${esc(DJ.jieshuo_req)}</textarea>
      </div>
      <div class="row">
        <label class="k">结尾成片：</label>
        <input class="input grow" id="djJiewei" value="${esc(DJ.jiewei)}" placeholder="可选：片尾成片视频（会自动接在最后一段）" onchange="djSet('jiewei', this.value)">
        <button class="btn ghost sm" onclick="djPickJiewei()">选择</button>
      </div>
    </div>
  </section>

  <!-- 3 选择配音员 -->
  <section class="card">
    <div class="card-head" onclick="toggleCard(this)"><span class="caret">▾</span><h3>3 · 选择配音员</h3>
      <span class="hint" style="margin-left:auto">成片解说按这里选的配音方式与配音员合成</span></div>
    <div class="card-body">
      <div class="row">${voiceBtnHtml()}</div>
    </div>
  </section>

  <!-- 3.5 配置剪映导出设置模板（原版短剧页底部入口卡） -->
  <section class="card">
    <div class="card-head" onclick="toggleCard(this)"><span class="caret">▾</span><h3>配置剪映导出设置模板</h3></div>
    <div class="card-body">
      <div class="row">
        <button class="btn primary" onclick="djSaveJyTpl()">保存配置</button>
        <button class="btn ghost" onclick="showGuide()">20G 模型包教程</button>
        <button class="btn ghost" onclick="jyHelp()">如何设置剪映目录</button>
        <button class="btn ghost" onclick="go('jianyingcfg')">打开导出剪映配置</button>
      </div>
      <div class="hint">导出的剪映草稿按「导出剪映配置」里的模板生成：字体 ${esc((S.settings.jianying || {}).sub_font || '默认随机')}
        · 字号 ${esc(String((S.settings.jianying || {}).sub_font_size || ''))}
        · 每行 ${esc(String((S.settings.jianying || {}).sub_max_chars || ''))} 字。</div>
    </div>
  </section>

  <!-- 4 生成与导出 -->
  <section class="card">
    <div class="card-head" onclick="toggleCard(this)"><span class="caret">▾</span><h3>4 · 生成与导出</h3></div>
    <div class="card-body">
      <div class="row">
        <button class="btn blue" onclick="djGenerate()" ${DJ.busy ? 'disabled' : ''}>开始生成</button>
        <button class="btn primary" onclick="djExport(false)" ${DJ.busy || !DJ.items.length ? 'disabled' : ''}>导出成片</button>
        <button class="btn ghost" onclick="djExport(true)" ${DJ.busy || !DJ.items.length ? 'disabled' : ''}>只导剪映草稿</button>
        ${DJ.msg ? `<span class="hint" style="margin-left:10px;color:#9fd0ff">${esc(DJ.busy || DJ.msg)}</span>` : ''}
      </div>
      ${djItemsHtml()}
      <div class="hr"></div>
      <div class="row">
        ${chk('djBurn', '成片烧入解说字幕（预览用；草稿里字幕是文本轨，可在剪映改）', DJ.burn, "djSet('burn', this.checked)")}
      </div>
      <div class="row">
        <label class="k">成片名：</label>
        <input class="input" style="width:260px" value="${esc(DJ.out_name)}" placeholder="留空＝片名_短剧解说" onchange="djSet('out_name', this.value)">
        <label class="k" style="margin-left:18px">草稿名：</label>
        <input class="input" style="width:260px" value="${esc(DJ.draft_name)}" onchange="djSet('draft_name', this.value)">
      </div>
      ${DJ.res ? djResHtml() : ''}
    </div>
  </section>`;
}

function djResHtml() {
  const r = DJ.res;
  const dr = r.draft
    ? `<div class="row"><label class="k">剪映草稿</label><div class="grow">${esc(r.draft)}</div>
        <button class="btn ghost sm" onclick="openPath('${esc(r.draft).replace(/\\/g, '\\\\')}')">打开</button></div>`
    : (r.draft_error ? `<div class="row"><label class="k">剪映草稿</label><div class="grow" style="color:#ff9b9b">${esc(r.draft_error)}</div></div>` : '');
  return `<div class="hr"></div>
    <div class="row"><label class="k">成片</label><div class="grow">${esc(r.out)}</div>
      <button class="btn ghost sm" onclick="playFile('${esc(r.out).replace(/\\/g, '\\\\')}')">播放</button>
      <button class="btn ghost sm" onclick="openPath('${esc(r.out).replace(/\\/g, '\\\\')}')">打开目录</button></div>
    ${dr}
    <div class="hint">共 ${r.count} 段 · ${r.burned ? `已烧字幕 ${r.sub_lines} 行` : '未烧字幕'} · 工作目录 ${esc(r.work || '')}</div>`;
}

function onDjKaitou(v) { DJ.kaitou = v; renderDuanju(); }

// 短剧页「配置剪映导出设置模板 → 保存配置」：把当前剪映模板重新落盘（值本来就是即时保存的）
async function djSaveJyTpl() {
  const jy = S.settings.jianying || {};
  const r = await api('/api/settings', {
    jianying: {
      jianying_dir: jy.jianying_dir || '', sub_font: jy.sub_font || null,
      sub_font_size: jy.sub_font_size || 0, sub_max_chars: jy.sub_max_chars || 16,
      end_padding_ms: jy.end_padding_ms || 500, use_bgm: !!jy.use_bgm
    }
  });
  if (!r.ok) return toast(r.error, 'err');
  S.settings = r.settings;
  toast('剪映导出设置模板已保存', 'ok');
}
function djPickJiewei() {
  pickerMode = { multi: false, kind: 'video', cb: (p) => { DJ.jiewei = p; renderDuanju(); } };
  showBrowser(prevDir || '', false);
}

// ------------------------------------------------ 批量生成短剧解说（原版是独立窗口）
// 原版：导入素材 / 清空当前任务 / 表格（文件名·视频解析数据·状态）/
// 是否添加开头 · 是否进行解说 · 燃剪压缩比例（默认 100%）· 是否添加结尾引导视频 · 是否深度思考 /
// 选择配音员 / 立即批量处理。我们逐条串行调用生成 + 导出，行内实时更新状态。
const BD = {
  files: [], status: {}, running: false,
  cfg: { kaitou: false, jieshuo: true, yasuo_pct: 100, jiewei: false, jiewei_path: '', deep: false }
};

function bdSet(k, v) { BD.cfg[k] = v; renderBatchDuanju(); }
function bdName(p) { return (p || '').split('\\').pop(); }

// 燃剪压缩比例（百分比）→ 管线里的压缩档位
function bdYasuo() {
  const v = +BD.cfg.yasuo_pct || 100;
  if (v >= 100) return 'none';
  if (v >= 75) return 'to80';
  if (v >= 45) return 'to50';
  if (v >= 25) return 'to30';
  return 'auto';
}

function bdPipei(items) {
  return (items || []).map(it => ({
    id: it.id, type: it.type || it.kind || 'hua', text: it.text || '', org: it.org || '',
    video_path: it.video_path || '', cover_path: it.cover_path || '',
    sta: +it.sta || 0, end: +it.end || 0, duration: +it.duration || 0
  }));
}

function bdImport() {
  folderMode = false;
  pickerMode = { multi: true, kind: 'video', cb: null, target: null, key: null, multiCb: BD.files, onAdd: () => renderBatchDuanju() };
  showBrowser(prevDir || '', true);
}

function bdClear() {
  if (BD.running) return toast('正在批量处理，等跑完再清空', 'err');
  BD.files = []; BD.status = {}; renderBatchDuanju();
}

function bdPickJiewei() {
  pickerMode = { multi: false, kind: 'video', cb: (p) => { BD.cfg.jiewei_path = p; renderBatchDuanju(); } };
  showBrowser(prevDir || '', false);
}

function bdStatus(p, state, info, out) {
  BD.status[p] = { state, info: info || '', out: out || '' };
  renderBatchDuanju();
}

async function bdStart() {
  if (BD.running) return;
  if (!BD.files.length) return toast('请先导入素材', 'err');
  if (BD.cfg.jiewei && !BD.cfg.jiewei_path) return toast('已选「添加结尾」但没选引导视频', 'err');
  BD.running = true; renderBatchDuanju();
  let okN = 0, errN = 0;
  for (const p of BD.files.slice()) {
    bdStatus(p, '生成中…');
    const g = await api('/api/duanju/generate', {
      path: p,
      kaitou_mode: BD.cfg.kaitou ? 'gouxue' : '',
      need_jieshuo: BD.cfg.jieshuo,
      ratio_percent: 100,
      yasuo_mode: bdYasuo(),
      yasuo_think: BD.cfg.deep,
      lang_name: '中文',
      jieshuo_req: '',
      jiewei_path: BD.cfg.jiewei ? BD.cfg.jiewei_path : ''
    });
    if (!g.ok) { errN++; bdStatus(p, '失败', g.error || '生成失败'); continue; }
    bdStatus(p, '导出中…', `${g.count} 段`);
    const e = await api('/api/duanju/export', {
      path: p, pipei: bdPipei(g.items || []), burn_sub: true, draft: true, draft_name: '', out_name: ''
    });
    if (!e.ok) { errN++; bdStatus(p, '失败', e.error || '导出失败'); continue; }
    okN++;
    bdStatus(p, '完成', `${e.count} 段${e.draft ? ' · 已出草稿' : ''}`, e.out || '');
  }
  BD.running = false; renderBatchDuanju();
  toast(`批量处理结束：成功 ${okN} 个，失败 ${errN} 个`, errN ? 'err' : 'ok');
}

function renderBatchDuanju() {
  const c = BD.cfg;
  const rows = BD.files.map((p, i) => {
    const st = BD.status[p] || {};
    return `<tr>
      <td>${i + 1}</td>
      <td>${esc(bdName(p))}</td>
      <td><span class="hint">${esc(st.info || '')}</span></td>
      <td>${st.state ? `<span style="color:${st.state === '失败' ? '#ff9b9b' : st.state === '完成' ? '#7ee08a' : '#9fd0ff'}">${esc(st.state)}</span>` : '<span class="hint">待处理</span>'}
        ${st.out ? `<button class="btn ghost sm" style="margin-left:8px" onclick="playFile('${esc(st.out).replace(/\\/g, '\\\\')}')">播放</button>` : ''}</td>
    </tr>`;
  }).join('');
  $('#view').innerHTML = `
  <!-- 1 导入素材 -->
  <section class="card">
    <div class="card-head" onclick="toggleCard(this)"><span class="caret">▾</span><h3>1 · 导入素材</h3>
      <span class="hint" style="margin-left:auto">每条素材自动解析剧情 → 生成文案 → 配音 → 出成片 + 剪映草稿</span></div>
    <div class="card-body">
      <div class="row">
        <button class="btn blue" onclick="bdImport()" ${BD.running ? 'disabled' : ''}>导入素材</button>
        <button class="btn ghost" onclick="bdClear()" ${BD.running ? 'disabled' : ''}>清空当前任务</button>
        <span class="hint" style="margin-left:8px">${BD.files.length ? `共 ${BD.files.length} 条素材` : '未导入素材'}</span>
        ${BD.running ? '<span class="hint" style="margin-left:8px;color:#9fd0ff">正在批量处理，请勿关闭页面…</span>' : ''}
      </div>
      <table class="tbl" style="margin-top:10px"><thead><tr><th style="width:44px">#</th>
        <th style="width:300px">文件名</th><th>视频解析数据</th><th style="width:220px">状态</th></tr></thead>
        <tbody>${rows || '<tr><td colspan="4" class="hint">还没有素材，点「导入素材」多选视频</td></tr>'}</tbody></table>
    </div>
  </section>

  <!-- 2 任务设置 -->
  <section class="card">
    <div class="card-head" onclick="toggleCard(this)"><span class="caret">▾</span><h3>2 · 任务设置</h3></div>
    <div class="card-body">
      <div class="row">
        <label class="k">是否添加开头：</label>
        <div class="grow" style="display:flex;gap:22px">
          ${rad('bdkt', '1', '是', c.kaitou ? '1' : '0', "bdSet('kaitou', true)")}
          ${rad('bdkt', '0', '否', c.kaitou ? '1' : '0', "bdSet('kaitou', false)")}
        </div>
      </div>
      <div class="row">
        <label class="k">是否进行解说：</label>
        <div class="grow" style="display:flex;gap:22px">
          ${rad('bdjs', '1', '是', c.jieshuo ? '1' : '0', "bdSet('jieshuo', true)")}
          ${rad('bdjs', '0', '否', c.jieshuo ? '1' : '0', "bdSet('jieshuo', false)")}
        </div>
      </div>
      <div class="row">
        <label class="k">燃剪压缩比例：</label>
        <button class="btn ghost sm" onclick="bdSet('yasuo_pct', Math.max(10, (+BD.cfg.yasuo_pct || 100) - 10))">−</button>
        <input class="input" style="width:80px;text-align:center" value="${c.yasuo_pct}"
          onchange="bdSet('yasuo_pct', Math.min(100, Math.max(10, +this.value || 100)))">
        <button class="btn ghost sm" onclick="bdSet('yasuo_pct', Math.min(100, (+BD.cfg.yasuo_pct || 100) + 10))">＋</button>
        <span class="hint" style="margin-left:6px">%</span>
        <span class="hint" style="margin-left:10px">100% ＝ 不压缩；越低保留片段越少</span>
      </div>
      <div class="row">
        <label class="k">是否添加结尾：</label>
        <div class="grow" style="display:flex;gap:22px;align-items:center;flex-wrap:wrap">
          ${rad('bdjw', '1', '添加结尾引导视频', c.jiewei ? '1' : '0', "bdSet('jiewei', true)")}
          ${rad('bdjw', '0', '不添加', c.jiewei ? '1' : '0', "bdSet('jiewei', false)")}
          <button class="btn ghost sm" onclick="bdPickJiewei()">选择引导视频</button>
          <span class="hint">${c.jiewei_path ? esc(bdName(c.jiewei_path)) : '未选择'}</span>
        </div>
      </div>
      <div class="row">
        <label class="k">是否深度思考：</label>
        <div class="grow" style="display:flex;gap:22px">
          ${rad('bddeep', '1', '开启', c.deep ? '1' : '0', "bdSet('deep', true)")}
          ${rad('bddeep', '0', '不开启', c.deep ? '1' : '0', "bdSet('deep', false)")}
        </div>
      </div>
    </div>
  </section>

  <!-- 3 选择配音员 -->
  <section class="card">
    <div class="card-head" onclick="toggleCard(this)"><span class="caret">▾</span><h3>3 · 选择配音员</h3></div>
    <div class="card-body"><div class="row">${voiceBtnHtml()}</div></div>
  </section>

  <!-- 4 立即批量处理 -->
  <section class="card">
    <div class="card-head" onclick="toggleCard(this)"><span class="caret">▾</span><h3>4 · 立即批量处理</h3></div>
    <div class="card-body">
      <button class="btn primary" onclick="bdStart()" ${BD.running || !BD.files.length ? 'disabled' : ''}>立即批量处理</button>
      <span class="hint" style="margin-left:10px">逐条串行：解析 → 生成 → 导出成片与剪映草稿</span>
    </div>
  </section>`;
}

// ------------------------------------------------------------------ 影视解说（原版 YingShiJieShuo）
const YS = {
  file: '', brief: '', ana: null, busy: '', msg: '', msgs: [], script: null,
  mode: 'ai', yuanpian: '自动穿插', shijiao: '第三人称', shichang: 0,
  mytext: '', burn: true, draft: true, res: null
};
const YS_MODE = [['ai', 'AI生成'], ['myscript', '我来指定']];
// 提示词模板（原版「选择提示词模板」）：选中后把要求填进对话输入框，可再改
const YS_TPL = [
  { name: '悬念开场·剧情解说', text: '用悬念开场，前 3 句抛出最大的反转钩子，中间按剧情顺序讲清人物关系，结尾留一句钩子，全程不剧透结局。' },
  { name: '情感共情·人物故事', text: '以人物情感为主线，多讲人物心理与动机，少念台词，语气克制、有温度，结尾给一句治愈的总结。' },
  { name: '快节奏·爽点复盘', text: '节奏快、句子短，按「冲突 → 反杀 → 结果」拆解爽点，每 2~3 句一个信息点，不要铺垫。' },
  { name: '科普讲解·细节拆解', text: '按科普口吻讲，重点解释剧情里的设定、道具和伏笔，语言平实，避免夸张形容词。' }
];

function ysUseTpl(v) {
  const t = YS_TPL[+v];
  const el = $('#ysInput');
  if (t && el) el.value = t.text;
}

function ysSec(x) { return (x || 0).toFixed(1) + 's'; }
function ysRatio() { return YS.yuanpian === '不穿插' ? 1.0 : 0.7; }
function ysChars() { return Math.round((YS.shichang || 0) * ysRatio() * 4.0); }

function ysPick() {
  pickerMode = { multi: false, kind: 'video', cb: (p) => ysSetFile(p) };
  showBrowser(prevDir || '', false);
}

async function ysSetFile(p) {
  YS.file = p; YS.brief = ''; YS.ana = null; YS.msgs = []; YS.script = null; YS.res = null;
  YS.msg = ''; YS.shichang = 0; YS.mytext = '';
  renderYingshi();
  const r = await api('/api/probe', { path: p });
  if (r.ok) { YS.brief = r.brief || ''; }
  else toast(r.error, 'err');
  renderYingshi();
}

async function ysParse() {
  if (!YS.file) return toast('请先导入视频', 'err');
  YS.busy = '解析中…'; YS.msg = '识别字幕 → 抽帧识别镜头 → 剧情摘要（长片较慢）'; renderYingshi();
  const r = await api('/api/yingshi/parse', { path: YS.file });
  YS.busy = '';
  if (!r.ok) { YS.msg = ''; renderYingshi(); return toast(r.error, 'err'); }
  YS.ana = r;
  YS.shichang = Math.round(r.shichang_sec || 0);
  YS.msg = `解析完成：字幕 ${r.srt_count} 行 / 镜头 ${r.scene_count} 个`;
  renderYingshi();
}

async function ysSend() {
  const el = $('#ysInput');
  const text = (el && el.value || '').trim();
  if (!text) return toast('请输入要发送的内容', 'err');
  if (!YS.ana) return toast('请先「解析视频」', 'err');
  YS.busy = '写稿中…';
  YS.msgs.push({ role: 'user', content: text });
  renderYingshi();
  const r = await api('/api/yingshi/chat', { analysis: YS.ana.analysis_path, mode: YS.mode,
    messages: YS.msgs.slice(0, -1), user: text, yuanpian_mode: YS.yuanpian, shijiao: YS.shijiao,
    shichang_sec: YS.shichang, film: YS.ana.film, juqing: YS.ana.juqing, duration: YS.ana.duration });
  YS.busy = '';
  if (!r.ok) { YS.msgs.pop(); renderYingshi(); return toast(r.error, 'err'); }
  YS.msgs.push({ role: 'assistant', content: r.reply });
  if (r.has_script) { YS.script = r.script; YS.msg = '已取到解说文案：' + (r.script_count || ''); }
  renderYingshi();
}

function ysSet(k, v) { YS[k] = v; }
function ysChatClear() { YS.msgs = []; YS.msg = ''; renderYingshi(); }
function ysEditScript(i, v) { if (YS.script && YS.script[i]) YS.script[i].text = v; }

async function ysExport(draftOnly) {
  if (!YS.ana) return toast('请先「解析视频」', 'err');
  const hasItems = YS.script && YS.script.length;
  const hasText = (YS.mytext || '').trim().length > 0 || YS.msgs.some(m => m.role === 'assistant');
  if (!hasItems && !hasText) return toast('还没有解说文案：先对话写稿，或切到「我来指定」粘贴文案', 'err');
  const script = hasItems ? { items: YS.script } : { text: (YS.mytext || '').trim() || YS.msgs.filter(m => m.role === 'assistant').pop().content };
  YS.busy = draftOnly ? '导出剪映草稿…' : '匹配画面并导出…';
  YS.msg = '逐句匹配画面 → 配音 → 成片/草稿';
  renderYingshi();
  const r = await api('/api/yingshi/export', { analysis: YS.ana.analysis_path, script: script,
    mode: YS.mode, yuanpian_mode: YS.yuanpian, shijiao: YS.shijiao, shichang_sec: YS.shichang,
    film: YS.ana.film, juqing: YS.ana.juqing, burn_sub: YS.burn, draft: true });
  YS.busy = '';
  if (!r.ok) { YS.msg = '导出失败'; renderYingshi(); return toast(r.error, 'err'); }
  YS.res = r;
  YS.msg = draftOnly ? '剪映草稿已导出' : '成片已导出';
  if (r.script) YS.script = r.script;
  renderYingshi();
  toast(draftOnly ? ('草稿：' + (r.draft || r.draft_error || '未生成')) : ('成片：' + r.out), draftOnly && !r.draft ? 'err' : 'ok');
}

function ysScriptHtml() {
  const s = YS.script;
  if (!s || !s.length) {
    return `<div class="hint">暂无文案。${YS.mode === 'ai'
      ? '用下方对话框写稿，AI 给出【解说文案】后会自动带到这里，可逐句修改。'
      : '切到「我来指定」后粘贴自己的文案，或直接在对话框里发给我改。'}</div>`;
  }
  const T = { narration: '解说', srt: '原声', hua: '画面' };
  const rows = s.map((it, i) => `<tr><td>${i + 1}</td>
    <td>${esc(T[it.type] || it.type || '')}</td>
    <td><textarea class="input" style="height:44px" onchange="ysEditScript(${i}, this.value)">${esc(it.text || '')}</textarea></td>
    <td>${it.duration ? (+it.duration).toFixed(2) + 's' : ''}</td>
    <td>${it.locked ? '已定位原声' : ''}</td></tr>`).join('');
  return `<table class="tbl"><thead><tr><th style="width:44px">#</th><th style="width:70px">类型</th>
    <th>文案（逐句，可改）</th><th style="width:90px">时长</th><th style="width:110px">原声</th></tr></thead>
    <tbody>${rows}</tbody></table>`;
}

function ysChatHtml() {
  if (!YS.msgs.length) return '<div class="hint">还没有对话。先「解析视频」，再点「开始对话」或直接发消息。</div>';
  return YS.msgs.map(m => `<div class="row" style="align-items:flex-start">
    <label class="k" style="width:52px">${m.role === 'user' ? '我' : 'AI'}</label>
    <div class="grow" style="white-space:pre-wrap;line-height:1.75;${m.role === 'user' ? 'color:#9fd0ff' : ''}">${esc(m.content)}</div>
  </div>`).join('');
}

function renderYingshi() {
  const a = YS.ana;
  $('#view').innerHTML = `
  <!-- 1 导入视频 -->
  <section class="card">
    <div class="card-head" onclick="toggleCard(this)"><span class="caret">▾</span><h3>1 · 导入视频</h3>
      <span class="hint" style="margin-left:auto">字幕 + 镜头识别 → 对话写稿 → 逐句匹配画面</span></div>
    <div class="card-body">
      <div class="row">
        <button class="btn blue" onclick="ysPick()">导入视频</button>
        <button class="btn ghost" onclick="ysParse()" ${YS.busy ? 'disabled' : ''}>解析视频</button>
        <span class="hint" style="margin-left:8px">${YS.file ? esc(YS.file.split('\\').pop()) : '未选择'}</span>
      </div>
      ${YS.brief ? `<div class="hint">${esc(YS.brief)}</div>` : ''}
      ${YS.msg ? `<div class="hint" style="color:#9fd0ff">${esc(YS.busy || YS.msg)}</div>` : ''}
      ${a ? `<div class="hint">片名 ${esc(a.film || '')} · 字幕 ${a.srt_count} 行 · 镜头 ${a.scene_count} 个</div>
        ${a.juqing ? `<div class="row"><label class="k">剧情摘要</label><div class="grow" style="line-height:1.8">${esc(a.juqing)}</div></div>` : ''}` : ''}
    </div>
  </section>

  <!-- 2 任务设置 -->
  <section class="card">
    <div class="card-head" onclick="toggleCard(this)"><span class="caret">▾</span><h3>2 · 任务设置</h3></div>
    <div class="card-body">
      <div class="row">
        <label class="k">成片时长：</label>
        <input class="input" type="number" style="width:110px" value="${YS.shichang || 0}"
          onchange="ysSet('shichang', +this.value||0); renderYingshi()"> 秒
        <span class="hint" style="margin-left:14px">预计约 ${ysChars()} 个文字</span>
      </div>
      <div class="row">
        <label class="k">原片穿插：</label>
        <div class="grow" style="display:flex;gap:22px;flex-wrap:wrap">
          ${['不穿插', '自动穿插'].map(v => rad('ysyp', v, v, YS.yuanpian, `ysSet('yuanpian','${v}'); renderYingshi()`)).join('')}
        </div>
      </div>
      <div class="row">
        <label class="k">解说视角：</label>
        <div class="grow" style="display:flex;gap:22px;flex-wrap:wrap">
          ${['第一人称', '第三人称'].map(v => rad('yssj', v, v, YS.shijiao, `ysSet('shijiao','${v}')`)).join('')}
        </div>
      </div>
      <div class="row">
        <label class="k">文案来源：</label>
        <div class="grow" style="display:flex;gap:22px;flex-wrap:wrap">
          ${YS_MODE.map(([v, n]) => rad('ysmode', v, n, YS.mode, `ysSet('mode','${v}'); renderYingshi()`)).join('')}
        </div>
      </div>
      ${YS.mode === 'myscript' ? `<div class="row">
        <label class="k">我的文案：</label>
        <textarea class="input grow" style="height:120px" placeholder="粘贴自己的解说文案；也可以发到下面的对话框让 AI 按句拆开/润色"
          onchange="ysSet('mytext', this.value)">${esc(YS.mytext)}</textarea>
      </div>` : ''}
      <div class="row">
        <label class="k">提示词模板：</label>
        <select class="input" style="width:230px" onchange="ysUseTpl(this.value)">
          <option value="">不使用模板（自己写要求）</option>
          ${YS_TPL.map((t, i) => `<option value="${i}">${esc(t.name)}</option>`).join('')}
        </select>
        <span class="hint">选中后把模板要求填进下方「对话写稿」的输入框，可再改</span>
      </div>
    </div>
  </section>

  <!-- 3 选择配音员 -->
  <section class="card">
    <div class="card-head" onclick="toggleCard(this)"><span class="caret">▾</span><h3>3 · 选择配音员</h3>
      <span class="hint" style="margin-left:auto">成片解说按这里选的配音方式与配音员合成</span></div>
    <div class="card-body">
      <div class="row">${voiceBtnHtml()}</div>
    </div>
  </section>

  <!-- 4 对话写稿 -->
  <section class="card">
    <div class="card-head" onclick="toggleCard(this)"><span class="caret">▾</span><h3>4 · 对话写稿</h3>
      <span class="hint" style="margin-left:auto">${YS.mode === 'ai' ? 'AI 按剧情写解说' : '按你的文案改写/拆句'}</span></div>
    <div class="card-body">
      ${ysChatHtml()}
      <div class="row" style="margin-top:8px">
        <textarea class="input grow" id="ysInput" style="height:64px"
          placeholder="例如：写一版 3 分钟的解说，开头用悬念，中间讲清人物关系"></textarea>
      </div>
      <div class="row">
        <button class="btn primary" onclick="ysSend()" ${YS.busy ? 'disabled' : ''}>发送</button>
        <button class="btn ghost" onclick="ysChatClear()">清空对话</button>
        <button class="btn ghost" onclick="ysQuick('开始')">开始写稿</button>
      </div>
    </div>
  </section>

  <!-- 5 确认并匹配导出 -->
  <section class="card">
    <div class="card-head" onclick="toggleCard(this)"><span class="caret">▾</span><h3>5 · 确认文案并匹配导出</h3></div>
    <div class="card-body">
      ${ysScriptHtml()}
      <div class="row" style="margin-top:8px">
        <button class="btn primary" onclick="ysExport(false)" ${YS.busy || !a ? 'disabled' : ''}>匹配画面并导出成片</button>
        <button class="btn ghost" onclick="ysExport(true)" ${YS.busy || !a ? 'disabled' : ''}>只导剪映草稿</button>
        ${chk('ysBurn', '成片烧入解说字幕（预览用）', YS.burn, "ysSet('burn', this.checked)")}
      </div>
      ${YS.res ? ysResHtml() : ''}
    </div>
  </section>`;
}

function ysQuick(t) {
  const el = $('#ysInput');
  if (el) el.value = t;
  ysSend();
}

function ysResHtml() {
  const r = YS.res;
  const dr = r.draft
    ? `<div class="row"><label class="k">剪映草稿</label><div class="grow">${esc(r.draft)}</div>
        <button class="btn ghost sm" onclick="openPath('${esc(r.draft).replace(/\\/g, '\\\\')}')">打开</button></div>`
    : (r.draft_error ? `<div class="row"><label class="k">剪映草稿</label><div class="grow" style="color:#ff9b9b">${esc(r.draft_error)}</div></div>` : '');
  return `<div class="hr"></div>
    <div class="row"><label class="k">成片</label><div class="grow">${esc(r.out)}</div>
      <button class="btn ghost sm" onclick="playFile('${esc(r.out).replace(/\\/g, '\\\\')}')">播放</button>
      <button class="btn ghost sm" onclick="openPath('${esc(r.out).replace(/\\/g, '\\\\')}')">打开目录</button></div>
    ${dr}
    <div class="hint">共 ${r.count} 段 · 成片时长 ${ysSec(r.targets ? r.targets.reduce((x, y) => x + y, 0) : 0)}
      · 原声未定位 ${(r.not_located || []).length} 句${r.burned ? ` · 已烧字幕 ${r.sub_lines} 行` : ''}</div>`;
}

// ------------------------------------------------------------------ 启动
async function boot() {
  const r = await api('/api/state');
  if (!r.ok) { toast('后端未就绪', 'err'); return; }
  S.settings = r.settings;
  S.voices = r.voices || [];
  S.edgeVoices = r.edge_voices || [];
  S.aliyunVoices = r.aliyun_voices || [];
  S.tencentVoices = r.tencent_voices || [];
  S.cloneVoices = r.clone_voices || [];
  S.cloudCloneVoices = r.cloud_clone_voices || [];
  S.jobs = r.jobs || [];
  S.machine = r.machine || '';
  S.baseData = r.base_data || '';
  $('#verText').textContent = r.version;
  $('#verText2').textContent = r.version;
  $('#gpuSwitch').style.background = '#2ecc71';
  renderNav();
  go(location.hash.slice(1) || 'home');
  window.addEventListener('hashchange', () => go(location.hash.slice(1) || 'home'));
  $('#collapseBtn').onclick = () => $('#sidebar').classList.toggle('collapsed');
  $('#checkUpdate').onclick = () => toast('当前已是最新版本（本地版无联网更新）');
  pollJobs();
}

boot();
