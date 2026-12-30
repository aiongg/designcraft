// DesignCraft feature tracker. Plain JS, no libraries; reads parity.json and plan.json next to it.
'use strict';

const REPO = 'https://github.com/storytold/designcraft';
const LIBS = 'https://github.com/storytold/craft-libs';
const STATUSES = ['present', 'partial', 'missing', 'unclear'];
const STATUS = {
  present: { label: 'Present', long: 'Present: works in DesignCraft' },
  partial: { label: 'Partial', long: 'Partial: exists, lacks options or UI' },
  missing: { label: 'Missing', long: 'Missing: not in DesignCraft yet' },
  unclear: { label: 'Unclear', long: 'Unclear: the code did not settle it' },
};
const TIERS = ['core', 'common', 'specialist'];
const TIER = {
  core: { label: 'Core', long: 'Core: used in most jobs' },
  common: { label: 'Common', long: 'Common: used in many jobs' },
  specialist: { label: 'Specialist', long: 'Specialist: used in particular kinds of work' },
};
const TYPES = ['gap', 'fidelity', 'bug', 'other', 'non-feature'];
const TYPE = {
  gap: 'Missing feature', fidelity: 'Behaviour fix', bug: 'Bug', other: 'Other', 'non-feature': 'Build, CI and docs',
};
const GRADED = {
  agree: 'Two independent graders agreed.',
  'agree-missing': 'Both graders found nothing for it in the code.',
  adjudicated: 'The two graders disagreed; a stronger model decided.',
};
const PAGE = 100;

const S = { data: null, plan: {}, etag: null };
const $ = (sel, el = document) => el.querySelector(sel);
const main = $('#main');

// ---------- helpers ----------
const esc = (s) => String(s ?? '').replace(/[&<>"']/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' }[c]));
const fmt = (n) => Number(n).toLocaleString('en-US');
const pct = (n, d) => (d ? Math.round((n * 100) / d) : 0);
const slug = (s) => String(s).toLowerCase().replace(/&/g, 'and').replace(/[^a-z0-9]+/g, '-').replace(/^-|-$/g, '');
const plural = (n, one, many) => `${fmt(n)} ${n === 1 ? one : many || one + 's'}`;

function counts(fs) {
  const c = { present: 0, partial: 0, missing: 0, unclear: 0, n: fs.length, ip: { n: 0 } };
  for (const f of fs) {
    c[f.status] = (c[f.status] || 0) + 1;
    if (isInProgress(f)) { c.ip.n++; c.ip[f.status] = (c.ip[f.status] || 0) + 1; }
  }
  return c;
}
function summary(c) {
  return STATUSES.filter((s) => c[s]).map((s) => `${fmt(c[s])} ${s} (${pct(c[s], c.n)}%)`).join(', ');
}
function sw(cls) { return `<span class="sw ${cls}" aria-hidden="true"></span>`; }
function stat(s) { return `<span class="stat">${sw('s-' + s)}${STATUS[s].label}</span>`; }

// A 100% stacked bar. Partial is hatched, missing is the empty track: status never rests on colour alone.
function bar(c, { size = '', name = '', labels = false } = {}) {
  const segs = STATUSES.filter((s) => c[s]).map((s) => {
    const p = pct(c[s], c.n);
    const tip = `${name ? name + '\n' : ''}${STATUS[s].label}: ${fmt(c[s])} of ${fmt(c.n)} (${p}%)`;
    const lab = labels && c[s] / c.n >= 0.09 ? `<b>${p}%</b>` : '';
    const w = (c.ip && c.ip[s]) || 0;
    // The orange band: the share of this grade's features that is being worked on.
    const band = w ? `<i class="wip" style="width:${(w * 100) / c[s]}%"></i>` : '';
    return `<span class="seg s-${s}" style="flex-grow:${c[s]}" data-tip="${esc(tip + (w ? `\nIn progress: ${fmt(w)}` : ''))}">${lab}${band}</span>`;
  }).join('');
  const label = `${name ? name + ': ' : ''}${fmt(c.n)} features, ${summary(c)}${c.ip && c.ip.n ? `; ${fmt(c.ip.n)} in progress` : ''}`;
  return `<span class="bar ${size}" role="img" aria-label="${esc(label)}">${segs}</span>`;
}
function legend(c) {
  return `<ul class="legend">${STATUSES.filter((s) => !c || c[s] || s !== 'unclear').map((s) =>
    `<li>${sw('s-' + s)}<span><b>${STATUS[s].label}</b>${c ? ` ${fmt(c[s])}` : ''}</span></li>`).join('')}${!c || (c.ip && c.ip.n) ? `<li>${sw('s-wip')}<span><b>In progress</b>${c ? ` ${fmt(c.ip.n)}` : ''}</span></li>` : ''}</ul>`;
}
// ---------- freshness ----------
const STALE_MS = 60 * 60 * 1000;
function fmtTime(s) {
  const t = new Date(s);
  if (isNaN(t)) return '';
  return t.toLocaleString('en-GB', { day: 'numeric', month: 'short', hour: '2-digit', minute: '2-digit' });
}
function ago(s) {
  const m = Math.round((Date.now() - new Date(s)) / 60000);
  if (!(m >= 0)) return '';
  if (m < 1) return 'just now';
  if (m < 90) return `${m} min ago`;
  const h = Math.round(m / 60);
  return h < 36 ? `${h} h ago` : `${Math.round(h / 24)} days ago`;
}
function regradedCount() { return S.data.features.filter((f) => f.regrade && !f.regrade.needed).length; }
// One line each: when the work states were refreshed, and which commit the grades come from.
function freshness() {
  const st = (S.plan && S.plan._status) || {};
  const d = S.data;
  const live = st.copy !== 'public';
  const stale = live && (!st.as_of || Date.now() - new Date(st.as_of) > STALE_MS);
  let work;
  if (!st.as_of) work = 'Work in progress: no refresh recorded';
  else work = `Work in progress as of ${esc(fmtTime(st.as_of))} (${esc(ago(st.as_of))})${live ? '' : ', public copy'}`;
  const rg = regradedCount();
  const grades = `Grades from main at <a href="${REPO}/tree/${esc(d.dc_rev)}" rel="noreferrer"><code>${esc(d.dc_rev)}</code></a>, ${esc(fmtDate(d.graded || d.generated))}${rg ? `; ${plural(rg, 'feature')} regraded after merges` : ''}`;
  return { work, grades, stale, as_of: st.as_of };
}
function freshBlock() {
  const fr = freshness();
  const ro = (S.plan && S.plan._rollups) || [];
  const warn = fr.stale ? `<p class="fresh-warn" role="status"><b>Stale</b> since ${fr.as_of ? esc(fmtTime(fr.as_of)) : 'an unknown time'}: the work states have not been refreshed for over an hour.</p>` : '';
  const rolls = ro.length ? `<ul class="rollups">${ro.map((r) => `<li><a href="${REPO}/pull/${Number(r.pr)}" rel="noreferrer">${esc(r.label)}</a>: <b>${esc(r.stage)}</b> · PR #${Number(r.pr)} · ${plural(r.packages, 'package')}</li>`).join('')}</ul>` : '';
  return `<div class="fresh" id="fresh">${warn}<p>${fr.work}<span class="sep" aria-hidden="true"> · </span><br class="br">${fr.grades}</p>${rolls}</div>`;
}

// Package PR states, then the stages of a rollup (several packages merged together).
const WORK_STATES = ['building', 'in review', 'ready for hand test', 'review fixes', 'owner hand test', 'thread audit', 'merging', 'merged'];
function workOf(id) {
  const p = (S.plan && S.plan.features && S.plan.features[id]) || (S.plan && S.plan[id]);
  return p && typeof p === 'object' && (p.work === 'in progress' || (p.pr && WORK_STATES.includes(p.work))) ? p : null;
}
// Features being worked on: with a PR that is not merged yet, or marked in progress before their PR opens.
function isInProgress(f) { const w = workOf(f.id); return !!w && w.work !== 'merged'; }
function inProgress(fs) { return fs.filter(isInProgress).length; }
// asLink is false inside a row that is already a link (links may not nest).
function planBadges(id, asLink = false) {
  const p = (S.plan && S.plan.features && S.plan.features[id]) || (S.plan && S.plan[id]);
  if (!p || typeof p !== 'object') return '';
  let h = '';
  if (p.priority != null && p.priority !== '') h += `<span class="chip plan">Priority ${esc(p.priority)}</span>`;
  if (p.milestone) h += `<span class="chip plan">${esc(p.milestone)}</span>`;
  const w = workOf(id);
  if (w && !w.pr) h += '<span class="chip plan work">in progress</span>';
  else if (w) {
    const n = Number(w.pr), t = `${w.rollup ? esc(w.rollup) + ': ' : ''}${esc(w.work)} · PR #${n}`;
    h += asLink ? `<a class="chip plan work" href="https://github.com/storytold/designcraft/pull/${n}" target="_blank" rel="noopener">${t}</a>`
      : `<span class="chip plan work">${t}</span>`;
  }
  return h;
}
function itemLink(it) {
  const ok = /^https:\/\/github\.com\/storytold\/[\w.-]+\/(issues|pull)\/\d+$/.test(it.url || '');
  const label = `${it.kind === 'pr' ? 'PR' : 'Issue'} #${it.number}`;
  return ok ? `<a href="${esc(it.url)}" rel="noreferrer">${label}</a>` : label;
}
function typeChip(t) {
  const mark = t === 'gap' ? sw('s-gap') : t === 'fidelity' ? sw('s-fid') : '';
  return `<span class="chip">${mark}${esc(TYPE[t] || t)}</span>`;
}

// Evidence: repository paths link to GitHub at the graded commit; everything else stays text.
function evidence(e) {
  const rev = S.data.dc_rev;
  const lib = e.match(/^craft-libs@([0-9a-f]{6,40})[:\s]+(\S+?)(?::(\d+)(?:[-–](\d+))?)?(\s[\s\S]*)?$/);
  if (lib) {
    const [, r, p, a, b, rest] = lib;
    const href = `${LIBS}/blob/${r}/${p}${a ? '#L' + a + (b ? '-L' + b : '') : ''}`;
    return `<a class="path" href="${esc(href)}" rel="noreferrer">craft-libs: ${esc(p)}${a ? ':' + a + (b ? '-' + b : '') : ''}</a>${esc(rest || '')}`;
  }
  return esc(e).replace(/\b((?:crates|apps|docs|xtask|assets|tests)\/[\w./-]*[\w-]\.[a-z]{1,5})(?::(\d+)(?:[-–](\d+))?)?/g,
    (all, p, a, b) => `<a class="path" href="${REPO}/blob/${rev}/${p}${a ? '#L' + a + (b ? '-L' + b : '') : ''}" rel="noreferrer">${all}</a>`);
}

// ---------- data ----------
function prepare(d) {
  d.byId = new Map();
  d.areaMap = new Map();
  for (const a of d.areas) {
    const i = a.name.indexOf(':');
    a.short = i > 0 ? a.name.slice(0, i) : a.name;
    a.desc = i > 0 ? a.name.slice(i + 1).trim() : '';
    a.desc = a.desc.charAt(0).toUpperCase() + a.desc.slice(1);
    a.features = [];
    a.groups = [];
    a.gmap = new Map();
    d.areaMap.set(a.key, a);
  }
  for (const f of d.features) {
    d.byId.set(f.id, f);
    const a = d.areaMap.get(f.area);
    if (!a) continue;
    a.features.push(f);
    let g = a.gmap.get(f.group);
    if (!g) { g = { name: f.group, slug: slug(f.group), features: [], area: a }; a.gmap.set(f.group, g); a.groups.push(g); }
    g.features.push(f);
    f.items = [];
    f.gaps = [];
    f._h = [f.id, f.name, f.ui_path, f.description, f.group, a.short, ...(f.options || [])].join(' ').toLowerCase();
  }
  d.areas = d.areas.filter((a) => a.features.length);
  d.gaps = d.gaps || [];
  for (const g of d.gaps) for (const id of g.features) d.byId.get(id)?.gaps.push(g);
  d.itemsByArea = new Map(d.areas.map((a) => [a.key, []]));
  for (const it of d.items) {
    it._h = [it.title, it.number, it.summary, ...(it.labels || [])].join(' ').toLowerCase();
    for (const id of it.feature_ids || []) { const f = d.byId.get(id); if (f) f.items.push(it); }
    // Routed areas are coarse; the areas of the linked features say where the work lands.
    const fa = [...new Set((it.feature_ids || []).map((id) => d.byId.get(id)).filter(Boolean).map((f) => f.area))];
    it._areas = fa.length ? fa : (it.areas || []);
    for (const k of it._areas) { const l = d.itemsByArea.get(k); if (l) l.push(it); }
  }
  return d;
}

async function load() {
  const r = await fetch('parity.json', { cache: 'no-cache' });
  if (!r.ok) throw new Error(`parity.json: HTTP ${r.status}`);
  const tag = r.headers.get('ETag') || r.headers.get('Last-Modified');
  S.data = prepare(await r.json());
  let ptag = '';
  try {
    const p = await fetch('plan.json', { cache: 'no-cache' });
    ptag = p.headers.get('ETag') || p.headers.get('Last-Modified') || '';
    S.plan = p.ok ? await p.json() : {};
  } catch { S.plan = {}; }
  S.etag = `${tag}|${ptag}`;
}

// Re-read the data when it changes (it is rebuilt in place while areas are re-graded).
async function poll() {
  if (document.hidden || !S.data) return;
  try {
    const tags = await Promise.all(['parity.json', 'plan.json'].map(async (u) => {
      const r = await fetch(u, { method: 'HEAD', cache: 'no-cache' });
      return r.headers.get('ETag') || r.headers.get('Last-Modified');
    }));
    if (tags.every(Boolean) && tags.join('|') !== S.etag) { const y = scrollY; await load(); render(false); scrollTo(0, y); return; }
  } catch { /* offline: keep what we have */ }
  // Same data: only the "min ago" and the stale warning move on.
  const fb = $('#fresh');
  if (fb) fb.outerHTML = freshBlock();
  footer();
}

// ---------- routing ----------
function parseHash() {
  const h = location.hash.replace(/^#\/?/, '');
  const [path, qs] = h.split('?');
  return { parts: path.split('/').filter(Boolean).map(decodeURIComponent), q: new URLSearchParams(qs || '') };
}
let lastPath = null;
function render(moveFocus = true) {
  if (!S.data) return;
  const { parts, q } = parseHash();
  const [view, a1, a2] = parts;
  if (view === 'features' && q.get('open')) { location.replace('#/feature/' + encodeURIComponent(q.get('open'))); return; }
  const nav = { features: 'features', feature: 'features', issues: 'issues', method: 'method' }[view] || 'overview';
  document.querySelectorAll('[data-nav]').forEach((el) => { if (el.dataset.nav !== nav) el.removeAttribute('aria-current'); else el.setAttribute('aria-current', 'page'); });
  let title = 'Overview';
  if (view === 'area' && S.data.areaMap.has(a1)) {
    const a = S.data.areaMap.get(a1);
    const g = a2 && a.groups.find((x) => x.slug === a2);
    if (g) { title = g.name; viewGroup(a, g); } else { title = a.short; viewArea(a); }
  } else if (view === 'feature' && S.data.byId.has(a1)) {
    const f = S.data.byId.get(a1); title = `${f.id} ${f.name}`; viewFeature(f);
  } else if (view === 'features') { title = 'Features'; viewFeatures(q); }
  else if (view === 'issues') { title = 'Issues'; viewIssues(q); }
  else if (view === 'method') { title = 'Method'; viewMethod(); }
  else if (view === 'gaps') { title = 'Known gaps'; viewGaps(q); }
  else viewOverview(q);
  document.title = `${title} · DesignCraft feature tracker`;
  const path = parts.join('/');
  if (moveFocus && path !== lastPath) {
    scrollTo(0, 0);
    if (lastPath !== null) main.focus({ preventScroll: true });
  }
  lastPath = path;
  const sq = $('#q');
  if (view === 'features') { if (document.activeElement !== sq) sq.value = q.get('q') || ''; } else if (document.activeElement !== sq) sq.value = '';
  footer();
}
function setQuery(path, params) {
  const qs = new URLSearchParams();
  for (const [k, v] of Object.entries(params)) if (v) qs.set(k, v);
  const s = qs.toString();
  history.replaceState(null, '', `#/${path}${s ? '?' + s : ''}`);
}

function crumbs(list) {
  return `<nav class="crumbs" aria-label="Breadcrumb">${list.map(([t, h], i) =>
    (i ? '<span aria-hidden="true">›</span>' : '') + (h ? `<a href="${h}">${esc(t)}</a>` : `<span aria-current="page">${esc(t)}</span>`)).join('')}</nav>`;
}

// ---------- overview ----------
function tierBlock(label, sub, c, cls = '') {
  return `<div class="tier ${cls}"><div class="tier-h"><strong>${label}</strong><small>${sub}</small></div>${bar(c, { size: cls === 'lead' ? 'tall' : 'mid', name: label, labels: cls === 'lead' })}</div>`;
}

function viewOverview(q) {
  const d = S.data;
  const all = counts(d.features);
  const byTier = Object.fromEntries(TIERS.map((t) => [t, counts(d.features.filter((f) => f.tier === t))]));
  const core = byTier.core;
  const parity = d.items.filter((i) => i.type === 'gap' || i.type === 'fidelity');
  const gapN = parity.filter((i) => i.type === 'gap').length;
  const noIssue = d.features.filter((f) => f.status === 'missing' && !f.items.length).length;
  const aud = auditTotals();
  const sentence = core.n
    ? `Of the ${fmt(core.n)} core features, the ones used in most jobs, ${pct(core.present, core.n)}% are present and ${pct(core.partial, core.n)}% partial; ${fmt(core.missing)} ${core.missing === 1 ? 'is' : 'are'} missing.`
    : '';
  main.innerHTML = `
  <div class="ov">
    <section class="panel ov-sum" aria-labelledby="ov-h">
      <h1 id="ov-h">Where DesignCraft stands</h1>
      ${freshBlock()}
      <p class="sentence">${fmt(d.features.length)} features we want in DesignCraft, in ${d.areas.length} areas, each graded from the source code. ${esc(sentence)}</p>
      <div class="tiers">
        ${tierBlock('Core features', `${fmt(core.n)} · used in most jobs`, core, 'lead')}
        ${tierBlock('Common features', `${fmt(byTier.common.n)}`, byTier.common)}
        ${tierBlock('Specialist features', `${fmt(byTier.specialist.n)}`, byTier.specialist)}
        ${tierBlock('All features', `${fmt(all.n)}`, all, 'all')}
      </div>
      <div class="lg">${legend()}</div>
    </section>
    <section class="panel ov-facts" aria-label="Key figures">
      <ul class="facts">
        <li><span class="fig">${fmt(core.missing)}</span><a href="#/features?tier=core&status=missing">core ${core.missing === 1 ? 'feature is' : 'features are'} missing</a></li>
        <li><span class="fig">${fmt(parity.length)}</span><a href="#/issues">open issues and PRs add missing features (${fmt(gapN)}) or fix behaviour (${fmt(parity.length - gapN)})</a></li>
        <li><span class="fig">${fmt(noIssue)}</span><a href="#/features?status=missing&issue=none">missing features have no issue yet</a></li>
        ${d.gaps.length ? `<li><span class="fig">${fmt(d.gaps.length)}</span><a href="#/gaps">known ${d.gaps.length === 1 ? 'gap' : 'gaps'} in finished work, with when each gets fixed</a></li>` : ''}
        ${aud.audited ? `<li><span class="fig">${pct(aud.audited - aud.differ, aud.audited)}%</span><a href="#/method">of grades held when re-checked blind (${fmt(aud.audited)} sampled)</a></li>` : ''}
      </ul>
      <p class="note">Partial means the feature exists but lacks options or UI, from one setting to most of them, so the bars show present, partial and missing side by side instead of one score. <a href="#/method">How this was measured</a></p>
    </section>
    <section class="panel ov-areas" aria-labelledby="ar-h">
      <div class="ctl">
        <h2 id="ar-h">All ${d.areas.length} areas</h2>
        <div class="seg-ctl" role="group" aria-label="Tier">${['all', ...TIERS].map((t) =>
          `<button type="button" data-tier="${t}" aria-pressed="false">${t === 'all' ? 'All' : TIER[t].label}</button>`).join('')}</div>
        <label><span class="sr">Sort areas</span><select class="sel" id="sort">
          <option value="present">Most present</option><option value="missing">Most missing</option>
          <option value="size">Largest</option><option value="catalogue">Catalogue order</option></select></label>
      </div>
      <div id="area-chart"></div>
    </section>
  </div>
  ${notPlanned(d)}`;
  const state = { tier: q.get('tier') || 'all', sort: q.get('sort') || 'present' };
  const draw = () => {
    main.querySelectorAll('[data-tier]').forEach((b) => b.setAttribute('aria-pressed', b.dataset.tier === state.tier));
    $('#sort').value = state.sort;
    $('#area-chart').innerHTML = areaChart(state.tier, state.sort);
    setQuery('', { tier: state.tier === 'all' ? '' : state.tier, sort: state.sort === 'present' ? '' : state.sort });
  };
  main.querySelectorAll('[data-tier]').forEach((b) => b.addEventListener('click', () => { state.tier = b.dataset.tier; draw(); }));
  $('#sort').addEventListener('change', (e) => { state.sort = e.target.value; draw(); });
  draw();
}

function notPlanned(d) {
  const np = d.not_planned || [];
  if (!np.length) return '';
  return `<details class="tbl np"><summary>Not planned (${fmt(np.length)})</summary>
    <p class="note">Decided against; not counted in the totals above.</p>
    <div class="scroll-x"><table><thead><tr><th>Feature</th><th>Name</th><th>Reason</th></tr></thead><tbody>${np.map((f) =>
      `<tr><td>${esc(f.id)}</td><td>${esc(f.name)}</td><td>${esc(f.reason)}</td></tr>`).join('')}</tbody></table></div></details>`;
}

function areaChart(tier, sort) {
  const rows = S.data.areas.map((a, i) => {
    const fs = tier === 'all' ? a.features : a.features.filter((f) => f.tier === tier);
    return { a, i, c: counts(fs) };
  });
  const share = (r, s) => (r.c.n ? r.c[s] / r.c.n : -1);
  const by = {
    present: (x, y) => share(y, 'present') - share(x, 'present') || share(y, 'partial') - share(x, 'partial'),
    missing: (x, y) => share(y, 'missing') - share(x, 'missing') || share(x, 'present') - share(y, 'present'),
    size: (x, y) => y.c.n - x.c.n,
    catalogue: (x, y) => x.i - y.i,
  }[sort] || ((x, y) => x.i - y.i);
  rows.sort(by);
  const tl = tier === 'all' ? '' : ` ${TIER[tier].label.toLowerCase()}`;
  const list = rows.map(({ a, c }) => {
    const href = `#/area/${a.key}`;
    if (!c.n) return `<li><a class="arow empty" href="${href}"><span class="nm">${esc(a.short)}</span><span class="bar"></span><span class="fg">—</span></a></li>`;
    return `<li><a class="arow" href="${href}"><span class="nm">${esc(a.short)}</span>${bar(c, { name: a.short })}<span class="fg"><b>${pct(c.present, c.n)}%</b> of ${fmt(c.n)}${inProgress(a.features) ? `<span class="ip"><span class="sr">, </span>${inProgress(a.features)} in progress</span>` : ''}</span></a></li>`;
  }).join('');
  const table = `<details class="tbl"><summary>Show the numbers as a table</summary><div class="scroll-x"><table>
    <thead><tr><th>Area</th><th class="n">Features</th>${STATUSES.map((s) => `<th class="n">${STATUS[s].label}</th>`).join('')}</tr></thead>
    <tbody>${rows.map(({ a, c }) => `<tr><td><a href="#/area/${a.key}">${esc(a.short)}</a></td><td class="n">${fmt(c.n)}</td>${STATUSES.map((s) =>
      `<td class="n">${fmt(c[s])}${c.n ? ` <small>${pct(c[s], c.n)}%</small>` : ''}</td>`).join('')}</tr>`).join('')}</tbody></table></div></details>`;
  return `<p class="sr">Share of${tl} features per area that are present, partial and missing.</p>
    <div class="axis" aria-hidden="true"><span>Area</span><span>Share of${esc(tl)} features</span><span style="text-align:right">Present</span></div>
    <ul class="rows">${list}</ul>
    <div class="axis" aria-hidden="true"><span></span><span class="ticks"><span>0%</span><span>25%</span><span>50%</span><span>75%</span><span>100%</span></span><span></span></div>
    ${table}`;
}

// ---------- area and group ----------
function areaFacts(a) {
  const its = S.data.itemsByArea.get(a.key) || [];
  const gap = its.filter((i) => i.type === 'gap').length;
  const fid = its.filter((i) => i.type === 'fidelity').length;
  const noIssue = a.features.filter((f) => f.status === 'missing' && !f.items.length).length;
  const rt = a.features.filter((f) => f.needs_runtime_check).length;
  const au = (S.data.meta && S.data.meta.audit && S.data.meta.audit[a.key]) || null;
  const gn = S.data.gaps.filter((g) => g.area === a.key).length;
  return `<dl class="kv">
    ${gn ? `<dt>Known gaps</dt><dd><a href="#/gaps?area=${a.key}">${plural(gn, 'known gap')}</a></dd>` : ''}
    <dt>Open issues and PRs</dt><dd><a href="#/issues?area=${a.key}">${fmt(gap)} add features, ${fmt(fid)} fix behaviour</a></dd>
    ${inProgress(a.features) ? `<dt>Work in progress</dt><dd>${inProgress(a.features)} in progress</dd>` : ''}
    <dt>Missing, no issue</dt><dd><a href="#/features?area=${a.key}&status=missing&issue=none">${plural(noIssue, 'feature')}</a></dd>
    <dt>To check in the app</dt><dd><a href="#/features?area=${a.key}&rt=1">${plural(rt, 'feature')}</a></dd>
    ${au && au.audited ? `<dt>Blind re-check</dt><dd>${fmt(au.audited - au.differ)} of ${plural(au.audited, 'grade')} held</dd>` : ''}
  </dl>`;
}

function units(fs, small = false) {
  const order = { present: 0, partial: 1, unclear: 2, missing: 3 };
  const sorted = [...fs].sort((x, y) => order[x.status] - order[y.status]);
  return `<div class="units${small ? ' small' : ''}" aria-hidden="true">${sorted.map((f) =>
    `<a class="unit s-${f.status}${isInProgress(f) ? ' wip' : ''}" href="#/feature/${f.id}" tabindex="-1" data-tip="${esc(`${f.id} ${f.name}\n${STATUS[f.status].label} · ${TIER[f.tier] ? TIER[f.tier].label : ''}${isInProgress(f) ? '\nIn progress' : ''}`)}"></a>`).join('')}</div>`;
}

function viewArea(a) {
  const c = counts(a.features);
  main.innerHTML = `${crumbs([['Overview', '#/'], [a.short]])}
  <div class="headrow"><h1>${esc(a.short)}</h1><small>${fmt(c.n)} features in ${a.groups.length} groups</small></div>
  ${a.desc ? `<p class="lede">${esc(a.desc)}</p>` : ''}
  <div class="cols" style="margin-top:14px">
    <section class="panel stack" aria-label="Summary">
      <div>${bar(c, { size: 'tall', name: a.short, labels: true })}</div>
      ${legend(c)}
      <div class="tiers">${TIERS.map((t) => { const tc = counts(a.features.filter((f) => f.tier === t));
        return tc.n ? tierBlock(TIER[t].label, `<a href="#/features?area=${a.key}&tier=${t}">${plural(tc.n, 'feature')}</a>`, tc) : ''; }).join('')}</div>
      ${areaFacts(a)}
    </section>
    <section class="panel" aria-labelledby="g-h">
      <div class="headrow"><h2 id="g-h">Groups</h2><small>Each square is one feature, sorted present to missing. An orange band means in progress.</small></div>
      <ul class="groups">${a.groups.map((g) => { const gc = counts(g.features);
        return `<li><div class="grp-h"><a href="#/area/${a.key}/${g.slug}">${esc(g.name)}</a><small>${fmt(gc.present)} present · ${fmt(gc.partial)} partial · ${fmt(gc.missing)} missing</small></div>${units(g.features)}</li>`; }).join('')}</ul>
    </section>
  </div>`;
}

function frow(f, showArea = false) {
  const a = S.data.areaMap.get(f.area);
  const nIt = f.items.length;
  const lack = (f.missing_options || []).length;
  const bits = [];
  if (f.ui_path) bits.push(esc(f.ui_path));
  if (showArea && a) bits.push(esc(`${a.short} › ${f.group}`));
  if (f.status === 'partial' && lack) bits.push(`lacks ${plural(lack, 'option')}`);
  return `<li><a class="frow" href="#/feature/${f.id}">
    <span class="st">${stat(f.status)}</span>
    <span><span class="id">${esc(f.id)}</span> <span class="fn">${esc(f.name)}</span></span>
    <span class="fx">${TIER[f.tier] ? `<span class="chip">${TIER[f.tier].label}</span>` : ''}${planBadges(f.id)}${nIt ? `<span class="chip">${plural(nIt, 'issue')}</span>` : ''}${f.needs_runtime_check ? '<span class="chip">check in app</span>' : ''}</span>
    <span class="fp">${bits.join(' · ')}</span></a></li>`;
}

function pagedList(el, fs, showArea) {
  let shown = 0;
  const ul = document.createElement('ul');
  ul.className = 'flist';
  el.replaceChildren(ul);
  const more = () => {
    ul.insertAdjacentHTML('beforeend', fs.slice(shown, shown + PAGE).map((f) => frow(f, showArea)).join(''));
    shown = Math.min(fs.length, shown + PAGE);
    if (shown < fs.length) {
      const b = document.createElement('button');
      b.className = 'more'; b.type = 'button';
      b.textContent = `Show ${Math.min(PAGE, fs.length - shown)} more of ${fmt(fs.length - shown)}`;
      b.addEventListener('click', () => { const first = shown; b.remove(); more(); ul.children[first]?.querySelector('a')?.focus(); });
      el.append(b);
    }
  };
  if (!fs.length) { el.innerHTML = '<p class="muted">No features match. Clear a filter to see more.</p>'; return; }
  more();
}

function viewGroup(a, g) {
  const c = counts(g.features);
  main.innerHTML = `${crumbs([['Overview', '#/'], [a.short, `#/area/${a.key}`], [g.name]])}
  <div class="headrow"><h1>${esc(g.name)}</h1><small>${plural(c.n, 'feature')} in ${esc(a.short)}</small></div>
  <section class="panel stack" style="margin-top:14px">
    ${bar(c, { size: 'tall', name: g.name, labels: true })}
    ${legend(c)}
    <div id="gl"></div>
  </section>`;
  pagedList($('#gl'), g.features, false);
}

// ---------- feature ----------
function viewFeature(f) {
  const a = S.data.areaMap.get(f.area);
  const g = a.gmap.get(f.group);
  const idx = g.features.indexOf(f);
  const prev = g.features[idx - 1], next = g.features[idx + 1];
  const lacks = new Set((f.missing_options || []).map((s) => s.toLowerCase()));
  const opts = (f.options || []).map((o) => `<li${lacks.has(o.toLowerCase()) ? ' class="lack"' : ''}>${esc(o)}</li>`).join('');
  const marked = (f.options || []).some((o) => lacks.has(o.toLowerCase()));
  const items = [...f.items].sort((x, y) => TYPES.indexOf(x.type) - TYPES.indexOf(y.type));
  main.innerHTML = `${crumbs([['Overview', '#/'], [a.short, `#/area/${a.key}`], [g.name, `#/area/${a.key}/${g.slug}`], [f.id]])}
  <h1>${esc(f.name)} <span class="id">${esc(f.id)}</span></h1>
  <div class="fd-head">
    ${stat(f.status).replace('class="stat"', 'class="stat" title="' + esc(STATUS[f.status].long) + '"')}
    ${TIER[f.tier] ? `<span class="chip">${TIER[f.tier].long}</span>` : ''}
    ${f.needs_runtime_check ? '<span class="chip">Needs a check in the running app</span>' : ''}
    ${f.regrade && f.regrade.needed ? '<span class="chip warn">Needs regrade</span>' : ''}
    ${planBadges(f.id, true)}
  </div>
  <div class="fd-grid">
    <section class="panel">
      <div class="sec"><h2>What it is</h2>
        <dl class="kv">${f.ui_path ? `<dt>Menu location</dt><dd>${esc(f.ui_path)}</dd>` : ''}${f.shortcut ? `<dt>Shortcut</dt><dd>${esc(f.shortcut)}</dd>` : ''}<dt>Group</dt><dd><a href="#/area/${a.key}/${g.slug}">${esc(a.short)} › ${esc(g.name)}</a></dd></dl>
        ${f.description ? `<p style="margin-top:10px">${esc(f.description)}</p>` : ''}
      </div>
      ${opts ? `<div class="sec"><h2>Options</h2><ul class="opts">${opts}</ul>${marked ? '<p class="note">✕ marks an option DesignCraft lacks.</p>' : ''}</div>` : ''}
      ${(f.missing_options || []).length ? `<div class="sec"><h2>What DesignCraft lacks</h2><ul class="opts">${f.missing_options.map((o) => `<li>${esc(o)}</li>`).join('')}</ul></div>` : ''}
    </section>
    <section class="panel">
      <div class="sec"><h2>Grade</h2>
        <p>${STATUS[f.status].long}.${GRADED[f.graded_by] ? ' ' + GRADED[f.graded_by] : ''}</p>
        ${regradeNote(f)}
        ${f.note ? `<p style="margin-top:8px">${esc(f.note)}</p>` : ''}
      </div>
      <div class="sec"><h2>Evidence in the source</h2>
        ${(f.evidence || []).length ? `<ul class="ev">${f.evidence.map((e) => `<li>${evidence(e)}</li>`).join('')}</ul>
        <p class="note">Links open the DesignCraft source at the graded commit.</p>` : '<p class="muted">None recorded.</p>'}
      </div>
      ${f.gaps.length ? `<div class="sec"><h2>Known gaps</h2><ul class="ilist">${f.gaps.map((g) => gapRow(g)).join('')}</ul></div>` : ''}
      <div class="sec"><h2>Open issues and PRs</h2>
        ${items.length ? `<ul class="ilist">${items.map(irow).join('')}</ul>` : `<p class="muted">None linked${f.status === 'missing' ? ': this missing feature has no issue yet.' : '.'}</p>`}
      </div>
    </section>
  </div>
  <nav class="pager" aria-label="Features in this group">
    <span>${prev ? `<a href="#/feature/${prev.id}">‹ ${esc(prev.name)}</a>` : ''}</span>
    <span>${next ? `<a href="#/feature/${next.id}">${esc(next.name)} ›</a>` : ''}</span>
  </nav>`;
}

// A grade changed (or flagged) after the PR that delivered the feature merged; see tools/parity_regrade.py.
function regradeNote(f) {
  const r = f.regrade;
  if (!r) return '';
  const pr = r.pr ? `<a href="${REPO}/pull/${Number(r.pr)}" rel="noreferrer">PR #${Number(r.pr)}</a>` : 'its PR';
  const at = r.dc_rev ? ` (<a href="${REPO}/commit/${esc(r.dc_rev)}" rel="noreferrer"><code>${esc(String(r.dc_rev).slice(0, 9))}</code></a>, ${esc(fmtDate(r.t))})` : '';
  if (r.needed) return `<p class="regrade">Needs regrade: ${pr} merged${at}, and ${esc(r.why || 'the package spec does not settle the grade')}. The grade above is from before the merge.</p>`;
  const was = r.from && r.from !== f.status ? `, was ${esc(STATUS[r.from] ? STATUS[r.from].label.toLowerCase() : r.from)}` : '';
  return `<p class="regrade">Regraded ${esc(STATUS[f.status].label.toLowerCase())}${was}, from its package spec after ${pr} merged${at}. The evidence below is from the earlier grading.</p>`;
}

function irow(it) {
  const areas = (it._areas || []).map((k) => S.data.areaMap.get(k)).filter(Boolean);
  const feats = (it.feature_ids || []).filter((id) => S.data.byId.has(id));
  return `<li><div class="ititle">${it.url ? `<a href="${esc(it.url)}" rel="noreferrer">${esc(it.title)}</a>` : esc(it.title)}</div>
    <div class="imeta">${typeChip(it.type)}<span>${itemLink(it)}${it.draft ? ' · draft' : ''}</span>${areas.length ? `<span>${areas.map((a) => `<a href="#/area/${a.key}">${esc(a.short)}</a>`).join(', ')}</span>` : ''}${feats.length ? `<span>${feats.slice(0, 6).map((id) => `<a href="#/feature/${id}">${id}</a>`).join(' ')}${feats.length > 6 ? ` +${feats.length - 6}` : ''}</span>` : ''}</div>
    ${it.summary ? `<p class="isum">${esc(it.summary)}</p>` : ''}</li>`;
}

// ---------- known gaps ----------
// Fix steps in the order the filter lists them.
const FIXES = ['Print part 2', 'Print part 3', 'Clean-up after Print part 3', 'craft-libs updates', 'Transparency', 'Colour',
  'Prepress part 2', 'PDF export', 'Pages part 2', 'Pages part 3', 'Text', 'Graphics', 'No date yet'];
function gapRow(g, showFeatures = false) {
  const text = esc(g.text).replace(/\b(designcraft|craft-libs)#(\d+)/g,
    (all, repo, n) => `<a href="${repo === 'craft-libs' ? LIBS : REPO}/issues/${n}" rel="noreferrer">${all}</a>`);
  const feats = showFeatures ? g.features.filter((id) => S.data.byId.has(id)) : [];
  const pr = Number(g.pr);
  return `<li><div>${text}</div>
    <div class="imeta"><span class="chip">${g.fix === 'No date yet' ? 'No date yet' : 'Fix: ' + esc(g.fix)}</span>
    <span>${esc(g.work)}${g.on_main ? '' : ` · not on main yet (<a href="${REPO}/pull/${pr}" rel="noreferrer">PR #${pr}</a>)`}</span>
    ${feats.length ? `<span>${feats.map((id) => `<a href="#/feature/${id}">${id}</a>`).join(' ')}</span>` : ''}</div></li>`;
}

function viewGaps(q) {
  const d = S.data;
  const p = { fix: q.get('fix') || '', area: q.get('area') || '' };
  const opt = (v, l, cur) => `<option value="${esc(v)}"${v === cur ? ' selected' : ''}>${esc(l)}</option>`;
  const n = (k, v) => d.gaps.filter((g) => g[k] === v).length;
  main.innerHTML = `${crumbs([['Overview', '#/'], ['Known gaps']])}
  <h1>Known gaps</h1>
  <p class="lede">What is still wrong or left out in finished work, and the step that fixes it. “No date yet” means no step has been named.</p>
  <form class="filters" id="gf" onsubmit="return false">
    <label>Fix step<select name="fix">${opt('', 'Any', p.fix)}${FIXES.filter((x) => n('fix', x)).map((x) => opt(x, `${x} (${n('fix', x)})`, p.fix)).join('')}</select></label>
    <label>Area<select name="area">${opt('', 'Any', p.area)}${d.areas.filter((a) => n('area', a.key)).map((a) => opt(a.key, a.short, p.area)).join('')}</select></label>
  </form>
  <div id="gsum" class="muted"></div>
  <div id="gl"></div>`;
  const form = $('#gf');
  const apply = (announce) => {
    const np = { fix: form.elements.fix.value, area: form.elements.area.value };
    setQuery('gaps', np);
    const gs = d.gaps.filter((g) => (!np.fix || g.fix === np.fix) && (!np.area || g.area === np.area));
    $('#gsum').textContent = plural(gs.length, 'known gap');
    $('#gl').innerHTML = d.areas.map((a) => {
      const own = gs.filter((g) => g.area === a.key);
      return own.length ? `<section class="panel stack" style="margin-top:12px" aria-labelledby="gh-${a.key}">
        <div class="headrow"><h2 id="gh-${a.key}"><a href="#/area/${a.key}">${esc(a.short)}</a></h2><small>${plural(own.length, 'gap')}</small></div>
        <ul class="ilist">${own.map((g) => gapRow(g, true)).join('')}</ul></section>` : '';
    }).join('') || '<p class="muted">No gaps match. Clear a filter to see more.</p>';
    if (announce) $('#live').textContent = `${plural(gs.length, 'known gap')} shown`;
  };
  form.addEventListener('change', () => apply(true));
  apply(false);
}

// ---------- features (search and filters) ----------
function filterFeatures(p) {
  const toks = (p.q || '').toLowerCase().split(/\s+/).filter(Boolean);
  return S.data.features.filter((f) =>
    (!p.status || f.status === p.status) && (!p.tier || f.tier === p.tier) && (!p.area || f.area === p.area) &&
    (!p.rt || f.needs_runtime_check) && (!p.issue || (p.issue === 'none' ? !f.items.length : f.items.length > 0)) &&
    toks.every((t) => f._h.includes(t)));
}

function viewFeatures(q) {
  const p = Object.fromEntries(['q', 'status', 'tier', 'area', 'rt', 'issue'].map((k) => [k, q.get(k) || '']));
  const opt = (v, l, cur) => `<option value="${v}"${v === cur ? ' selected' : ''}>${esc(l)}</option>`;
  main.innerHTML = `${crumbs([['Overview', '#/'], ['Features']])}
  <h1>Features</h1>
  <form class="filters" id="ff" onsubmit="return false">
    <label class="grow">Search<input name="q" type="search" value="${esc(p.q)}" placeholder="Name, menu location, option, ID"></label>
    <label>Status<select name="status">${opt('', 'Any', p.status)}${STATUSES.map((s) => opt(s, STATUS[s].label, p.status)).join('')}</select></label>
    <label>Tier<select name="tier">${opt('', 'Any', p.tier)}${TIERS.map((t) => opt(t, TIER[t].label, p.tier)).join('')}</select></label>
    <label>Area<select name="area">${opt('', 'Any', p.area)}${S.data.areas.map((a) => opt(a.key, a.short, p.area)).join('')}</select></label>
    <label>Issues<select name="issue">${opt('', 'Any', p.issue)}${opt('some', 'Has an open issue or PR', p.issue)}${opt('none', 'No issue yet', p.issue)}</select></label>
    <label class="check"><input type="checkbox" name="rt" value="1"${p.rt ? ' checked' : ''}> Needs a check in the app</label>
    <button class="reset" type="button" id="fr">Clear filters</button>
  </form>
  <section class="panel stack" aria-live="off">
    <div id="fsum"></div>
    <div id="fl"></div>
  </section>`;
  const form = $('#ff');
  let t;
  const apply = (announce) => {
    const fd = new FormData(form);
    const np = Object.fromEntries(['q', 'status', 'tier', 'area', 'issue'].map((k) => [k, (fd.get(k) || '').trim()]));
    np.rt = fd.get('rt') ? '1' : '';
    setQuery('features', np);
    const fs = filterFeatures(np);
    const c = counts(fs);
    $('#fsum').innerHTML = `<div class="headrow"><h2>${plural(fs.length, 'feature')}</h2>${fs.length ? `<small>${pct(c.present, c.n)}% present · ${pct(c.partial, c.n)}% partial · ${pct(c.missing, c.n)}% missing</small>` : ''}</div>
      ${fs.length ? `<div style="margin-top:8px">${bar(c, { size: 'mid', name: 'Matching features' })}</div>` : ''}`;
    pagedList($('#fl'), fs, true);
    if (announce) $('#live').textContent = `${plural(fs.length, 'feature')} match`;
  };
  form.addEventListener('input', (e) => { clearTimeout(t); t = setTimeout(() => apply(true), e.target.name === 'q' ? 200 : 0); });
  $('#fr').addEventListener('click', () => { form.reset(); form.querySelectorAll('select').forEach((s) => (s.value = '')); form.q.value = ''; form.rt.checked = false; apply(true); });
  apply(false);
}

// ---------- issues ----------
function viewIssues(q) {
  const d = S.data;
  const tc = Object.fromEntries(TYPES.map((t) => [t, d.items.filter((i) => i.type === t).length]));
  const rows = d.areas.map((a) => {
    const its = d.itemsByArea.get(a.key) || [];
    return { a, gap: its.filter((i) => i.type === 'gap').length, fid: its.filter((i) => i.type === 'fidelity').length,
      none: a.features.filter((f) => f.status === 'missing' && !f.items.length).length,
      missing: a.features.filter((f) => f.status === 'missing').length };
  });
  const maxW = Math.max(1, ...rows.map((r) => r.gap + r.fid));
  const work = [...rows].sort((x, y) => y.gap + y.fid - (x.gap + x.fid));
  const maxN = Math.max(1, ...rows.map((r) => r.none));
  const none = [...rows].sort((x, y) => y.none - x.none);
  const p = { type: q.get('type') || 'parity', kind: q.get('kind') || '', area: q.get('area') || '', q: q.get('q') || '', linked: q.get('linked') || '' };
  const opt = (v, l, cur) => `<option value="${v}"${v === cur ? ' selected' : ''}>${esc(l)}</option>`;
  main.innerHTML = `${crumbs([['Overview', '#/'], ['Issues']])}
  <h1>Open issues and pull requests</h1>
  <p class="lede">Every open issue and PR on DesignCraft, sorted by what it does and linked to the features it concerns. Missing-feature and behaviour-fix work counts toward the feature list; bugs and other work stay listed below.</p>
  <div class="kpis">${TYPES.map((t) => `<div class="kpi"><div class="v">${fmt(tc[t])}</div><div class="l">${t === 'gap' ? sw('s-gap') : t === 'fidelity' ? sw('s-fid') : ''}${esc(TYPE[t])}</div></div>`).join('')}</div>
  <div class="cols two" style="margin-top:12px">
    <section class="panel" aria-labelledby="w-h">
      <h2 id="w-h">Open feature work per area</h2>
      <p class="note" style="margin-top:4px">Counted in each area whose features the issue or PR concerns.</p>
      <ul class="legend" style="margin:10px 0"><li>${sw('s-gap')}<span><b>Missing feature</b></span></li><li>${sw('s-fid')}<span><b>Behaviour fix</b></span></li></ul>
      <ul class="rows">${work.map((r) => `<li><a class="arow" href="#/issues?area=${r.a.key}"><span class="nm">${esc(r.a.short)}</span>
        <span style="display:block"><span class="bar" role="img" aria-label="${esc(`${r.a.short}: ${r.gap} missing feature, ${r.fid} behaviour fix`)}" style="width:${((r.gap + r.fid) * 100) / maxW}%">${r.gap ? `<span class="seg s-gap" style="flex-grow:${r.gap}" data-tip="${esc(`${r.a.short}\nMissing feature: ${r.gap}`)}"></span>` : ''}${r.fid ? `<span class="seg s-fid" style="flex-grow:${r.fid}" data-tip="${esc(`${r.a.short}\nBehaviour fix: ${r.fid}`)}"></span>` : ''}</span></span>
        <span class="fg"><b>${fmt(r.gap + r.fid)}</b> <small>${fmt(r.gap)} + ${fmt(r.fid)}</small></span></a></li>`).join('')}</ul>
    </section>
    <section class="panel" aria-labelledby="n-h">
      <h2 id="n-h">Missing features with no issue yet</h2>
      <p class="note" style="margin-top:4px">${fmt(rows.reduce((s, r) => s + r.none, 0))} of ${fmt(rows.reduce((s, r) => s + r.missing, 0))} missing features have no open issue or PR.</p>
      <ul class="rows" style="margin-top:10px">${none.map((r) => `<li><a class="arow" href="#/features?area=${r.a.key}&status=missing&issue=none"><span class="nm">${esc(r.a.short)}</span>
        <span style="display:block"><span class="bar" role="img" aria-label="${esc(`${r.a.short}: ${r.none} of ${r.missing} missing features have no issue`)}" style="width:${(r.none * 100) / maxN}%">${r.none ? `<span class="seg s-present" style="flex-grow:1" data-tip="${esc(`${r.a.short}\n${r.none} of ${r.missing} missing features have no issue`)}"></span>` : ''}</span></span>
        <span class="fg"><b>${fmt(r.none)}</b> <small>of ${fmt(r.missing)}</small></span></a></li>`).join('')}</ul>
    </section>
  </div>
  <section class="panel" style="margin-top:16px" aria-labelledby="l-h">
    <h2 id="l-h">List</h2>
    <form class="filters" id="if" onsubmit="return false">
      <label class="grow">Search<input name="q" type="search" value="${esc(p.q)}" placeholder="Title, number, label"></label>
      <label>Type<select name="type">${opt('parity', 'Missing feature + behaviour fix', p.type)}${TYPES.map((t) => opt(t, TYPE[t], p.type)).join('')}${opt('all', 'All types', p.type)}</select></label>
      <label>Kind<select name="kind">${opt('', 'Issues and PRs', p.kind)}${opt('issue', 'Issues', p.kind)}${opt('pr', 'Pull requests', p.kind)}</select></label>
      <label>Area<select name="area">${opt('', 'Any', p.area)}${d.areas.map((a) => opt(a.key, a.short, p.area)).join('')}</select></label>
      <label>Features<select name="linked">${opt('', 'Any', p.linked)}${opt('yes', 'Linked to a feature', p.linked)}${opt('no', 'Not linked', p.linked)}</select></label>
    </form>
    <div id="isum" class="muted"></div>
    <div id="il"></div>
  </section>`;
  const form = $('#if');
  let t;
  const apply = (announce) => {
    const fd = new FormData(form);
    const np = Object.fromEntries(['q', 'type', 'kind', 'area', 'linked'].map((k) => [k, (fd.get(k) || '').trim()]));
    setQuery('issues', { ...np, type: np.type === 'parity' ? '' : np.type });
    const toks = np.q.toLowerCase().split(/\s+/).filter(Boolean);
    const its = d.items.filter((i) =>
      (np.type === 'all' || (np.type === 'parity' ? i.type === 'gap' || i.type === 'fidelity' : i.type === np.type)) &&
      (!np.kind || i.kind === np.kind) && (!np.area || i._areas.includes(np.area)) &&
      (!np.linked || (np.linked === 'yes') === (i.feature_ids || []).length > 0) && toks.every((x) => i._h.includes(x)))
      .sort((x, y) => (y.updated || '').localeCompare(x.updated || ''));
    $('#isum').textContent = `${plural(its.length, 'item')}, most recently updated first`;
    const el = $('#il');
    let shown = 0;
    const ul = document.createElement('ul'); ul.className = 'ilist'; el.replaceChildren(ul);
    const more = () => {
      ul.insertAdjacentHTML('beforeend', its.slice(shown, shown + PAGE).map(irow).join(''));
      shown = Math.min(its.length, shown + PAGE);
      if (shown < its.length) {
        const b = document.createElement('button'); b.className = 'more'; b.type = 'button';
        b.textContent = `Show ${Math.min(PAGE, its.length - shown)} more of ${fmt(its.length - shown)}`;
        b.addEventListener('click', () => { const first = shown; b.remove(); more(); ul.children[first]?.querySelector('a')?.focus(); });
        el.append(b);
      }
    };
    more();
    if (announce) $('#live').textContent = `${plural(its.length, 'item')} match`;
  };
  form.addEventListener('input', (e) => { clearTimeout(t); t = setTimeout(() => apply(true), e.target.name === 'q' ? 200 : 0); });
  apply(false);
}

// ---------- method ----------
function auditTotals() {
  const au = (S.data.meta && S.data.meta.audit) || {};
  let audited = 0, differ = 0;
  for (const v of Object.values(au)) { audited += v.audited || 0; differ += v.differ || 0; }
  return { audited, differ };
}

function viewMethod() {
  const d = S.data, m = d.meta || {};
  const au = m.audit || {};
  const tot = auditTotals();
  const cov = m.coverage || [];
  const cc = { yes: 0, partly: 0, no: 0 };
  for (const c of cov) cc[c.covered] = (cc[c.covered] || 0) + 1;
  const cases = Object.entries(au).flatMap(([k, v]) => (v.cases || []).map((c) => [k, ...c]));
  const auditRows = d.areas.filter((a) => au[a.key] && au[a.key].audited).map((a) => {
    const v = au[a.key], held = v.audited - v.differ;
    return `<div class="meter"><span>${esc(a.short)}</span>${bar({ present: held, partial: 0, missing: v.differ, unclear: 0, n: v.audited }, { name: `${a.short} re-check` })}<span class="fg">${fmt(held)} of ${fmt(v.audited)}</span></div>`;
  }).join('');
  const covList = (k) => cov.filter((c) => c.covered === k).map((c) =>
    `<li>${esc(c.row)}${c.note ? ` <small>${esc(c.note)}</small>` : ''}${(c.feature_ids || []).length ? ` <small>(${c.feature_ids.map((id) => d.byId.has(id) ? `<a href="#/feature/${id}">${id}</a>` : esc(id)).join(', ')})</small>` : ''}</li>`).join('');
  main.innerHTML = `${crumbs([['Overview', '#/'], ['Method']])}
  <h1>How this was measured</h1>
  <p class="lede">What the numbers rest on, and how far to trust them.</p>
  <div class="cols two" style="margin-top:14px">
    <section class="panel prose">
      <div class="sec"><h2>Method</h2><ol>${(m.method || []).map((s) => `<li>${esc(s)}</li>`).join('')}</ol></div>
      <div class="sec"><h2>Limits</h2><ul>${(m.limits || []).map((s) => `<li>${esc(s)}</li>`).join('')}</ul></div>
      <div class="sec"><h2>Reading the bars</h2><ul>
        <li>${sw('s-present')} <b>Present</b>: the feature works in DesignCraft.</li>
        <li>${sw('s-partial')} <b>Partial</b>: it exists but lacks options or UI. That can be one missing setting or most of them, so we never count a partial as half done; each partial feature lists what it lacks.</li>
        <li>${sw('s-missing')} <b>Missing</b>: no trace in the code.</li>
        <li>${sw('s-unclear')} <b>Unclear</b>: the code did not settle it; someone has to run the app.</li>
        <li>${sw('s-wip')} <b>In progress</b>: someone is working on it. The orange band covers that share of each part of a bar; the grade underneath changes only when the work is merged.</li>
        <li><b>Tiers</b>: core features are used in most jobs, common ones in many, specialist ones in particular kinds of work.</li>
      </ul></div>
    </section>
    <section class="panel">
      <div class="sec"><h2>Blind re-check</h2>
        <p>A stronger model re-graded a random sample of grades without seeing the first grade. ${tot.audited ? `<b>${fmt(tot.audited - tot.differ)} of ${fmt(tot.audited)}</b> (${pct(tot.audited - tot.differ, tot.audited)}%) came out the same.` : ''} Samples per area are small, so read each area's figure as a rough guide.</p>
        <ul class="legend" style="margin:10px 0"><li>${sw('s-present')}<span><b>Same grade</b></span></li><li>${sw('s-missing')}<span><b>Different grade</b></span></li></ul>
        ${auditRows}
        ${cases.length ? `<details class="tbl"><summary>Show the ${cases.length} grades that differed</summary><div class="scroll-x"><table><thead><tr><th>Feature</th><th>Graded</th><th>Re-check</th></tr></thead><tbody>${cases.map(([, id, g, r]) =>
          `<tr><td>${d.byId.has(id) ? `<a href="#/feature/${id}">${esc(id)} ${esc(d.byId.get(id).name)}</a>` : esc(id)}</td><td>${esc(g)}</td><td>${esc(r)}</td></tr>`).join('')}</tbody></table></div></details>` : ''}
      </div>
      ${cov.length ? `<div class="sec"><h2>Checked against our own lists</h2>
        <p>The catalogue was checked against DesignCraft's older feature checklist and gap list (${fmt(cov.length)} entries): ${fmt(cc.yes)} covered, ${fmt(cc.partly)} partly, ${fmt(cc.no)} not covered.</p>
        ${cc.no ? `<details class="tbl"><summary>Not covered (${fmt(cc.no)})</summary><ul class="opts">${covList('no')}</ul></details>` : ''}
        ${cc.partly ? `<details class="tbl"><summary>Partly covered (${fmt(cc.partly)})</summary><ul class="opts">${covList('partly')}</ul></details>` : ''}
      </div>` : ''}
      <div class="sec"><h2>Data</h2>
        <p>Graded against DesignCraft at commit <a href="${REPO}/tree/${esc(d.dc_rev)}" rel="noreferrer"><code>${esc(d.dc_rev)}</code></a>, ${esc(fmtDate(d.graded || d.generated))}. Built ${esc(fmtDate(d.generated))}. The full data is <a href="parity.json">parity.json</a>.</p>
        <p>When a pull request that delivers a package merges, its features are regraded from the package's spec without a new code reading: a feature the spec lists as delivered becomes present, one the spec delivers only in part becomes partial, and one the spec does not settle is marked as needing a regrade. Grades never go down this way. Work states (the PR chips) are refreshed from GitHub every 15 minutes. A feature marked “in progress” without a PR number is being worked on and its pull request isn't open yet.</p>
      </div>
    </section>
  </div>`;
}

function fmtDate(s) {
  const t = new Date(s);
  return isNaN(t) ? String(s || '') : t.toLocaleDateString('en-GB', { day: 'numeric', month: 'short', year: 'numeric', timeZone: 'UTC' });
}
function footer() {
  const fr = freshness();
  $('#foot').innerHTML = `${fr.stale ? '<b>Stale.</b> ' : ''}${fr.work}. ${fr.grades}. Grades are made by AI agents reading the code; see <a href="#/method">how this was measured</a>.`;
}

// ---------- tooltip ----------
const tip = $('#tip');
function placeTip(x, y) {
  const r = tip.getBoundingClientRect();
  let left = x + 12, top = y + 14;
  if (left + r.width > innerWidth - 8) left = Math.max(8, x - r.width - 12);
  if (top + r.height > innerHeight - 8) top = Math.max(8, y - r.height - 12);
  tip.style.left = left + 'px'; tip.style.top = top + 'px';
}
document.addEventListener('pointerover', (e) => {
  const t = e.target.closest && e.target.closest('[data-tip]');
  if (!t) return;
  tip.textContent = t.dataset.tip; tip.hidden = false; placeTip(e.clientX, e.clientY);
});
document.addEventListener('pointermove', (e) => { if (!tip.hidden) placeTip(e.clientX, e.clientY); });
document.addEventListener('pointerout', (e) => { const t = e.target.closest && e.target.closest('[data-tip]'); if (t && !t.contains(e.relatedTarget)) tip.hidden = true; });
document.addEventListener('focusin', () => { tip.hidden = true; });
addEventListener('scroll', () => { tip.hidden = true; }, { passive: true });

// ---------- header controls ----------
const THEMES = ['auto', 'light', 'dark'];
function applyTheme(t) {
  if (t === 'auto') delete document.documentElement.dataset.theme; else document.documentElement.dataset.theme = t;
  $('#theme').setAttribute('aria-label', `Colour theme: ${t === 'auto' ? 'automatic' : t}. Change`);
  $('#theme').title = `Theme: ${t === 'auto' ? 'automatic' : t}`;
}
$('#theme').addEventListener('click', () => {
  let cur = 'auto';
  try { cur = localStorage.getItem('dc-theme') || 'auto'; } catch { /* storage off */ }
  const nx = THEMES[(THEMES.indexOf(cur) + 1) % THEMES.length];
  try { localStorage.setItem('dc-theme', nx); } catch { /* storage off */ }
  applyTheme(nx);
});
try { applyTheme(localStorage.getItem('dc-theme') || 'auto'); } catch { applyTheme('auto'); }

let st;
function headerSearch(go) {
  const v = $('#q').value.trim();
  const { parts } = parseHash();
  if (parts[0] === 'features') {
    const box = main.querySelector('#ff [name=q]');
    if (box) { box.value = v; box.dispatchEvent(new Event('input', { bubbles: true })); }
    return;
  }
  if (go || v.length >= 2) location.hash = '#/features' + (v ? '?q=' + encodeURIComponent(v) : '');
}
$('#q').addEventListener('input', () => { clearTimeout(st); st = setTimeout(() => headerSearch(false), 300); });
$('#search').addEventListener('submit', (e) => { e.preventDefault(); headerSearch(true); });

addEventListener('hashchange', () => render(true));
(async () => {
  try { await load(); render(false); setInterval(poll, 120000); }
  catch (e) { main.innerHTML = `<p class="err">The feature data did not load (${esc(e.message)}). Reload the page to try again.</p>`; }
})();
