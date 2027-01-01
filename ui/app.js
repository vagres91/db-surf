'use strict';
// One script draws both views: the window (bar and Surf's own pages) and the floating panel.
// Page titles and addresses come from the web, so every string goes through esc().
const send = (c, v) => window.ipc.postMessage(JSON.stringify({ c, v }));
const esc = (s) => String(s ?? '').replace(/[&<>"']/g, (m) => '&#' + m.charCodeAt(0) + ';');
const $ = (q, r = document) => r.querySelector(q);
const P = {
  left: '<path d="m15 18-6-6 6-6"/>', right: '<path d="m9 18 6-6-6-6"/>',
  refresh: '<path d="M3 12a9 9 0 0 1 9-9 9.75 9.75 0 0 1 6.74 2.74L21 8"/><path d="M21 3v5h-5"/><path d="M21 12a9 9 0 0 1-9 9 9.75 9.75 0 0 1-6.74-2.74L3 16"/><path d="M8 16H3v5"/>',
  search: '<circle cx="11" cy="11" r="8"/><path d="m21 21-4.300-4.300"/>', plus: '<path d="M5 12h14"/><path d="M12 5v14"/>', x: '<path d="M18 6 6 18"/><path d="m6 6 12 12"/>',
  trash: '<path d="M3 6h18"/><path d="M19 6v14c0 1-1 2-2 2H7c-1 0-2-1-2-2V6"/><path d="M8 6V4c0-1 1-2 2-2h4c1 0 2 1 2 2v2"/>',
  card: '<rect x="2" y="5" width="20" height="14" rx="2"/><path d="M2 10h20"/>', key: '<circle cx="7.500" cy="15.500" r="5.500"/><path d="m21 2-9.600 9.600M15.500 7.500l3 3L22 7l-3-3"/>',
  vol: '<path d="M11 5 6 9H2v6h4l5 4z"/><path d="M15.500 8.500a5 5 0 0 1 0 7M19 5a10 10 0 0 1 0 14"/>', mute: '<path d="M11 5 6 9H2v6h4l5 4z"/><path d="m22 9-6 6M16 9l6 6"/>', pin: '<path d="M12 17v5M9 10.800V4h6v6.800l3 3.200v2H6v-2z"/>', copy: '<rect x="8" y="8" width="13" height="13" rx="2"/><path d="M16 8V5a2 2 0 0 0-2-2H5a2 2 0 0 0-2 2v9a2 2 0 0 0 2 2h3"/>',
  file: '<path d="M15 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V7Z"/><path d="M14 2v4a2 2 0 0 0 2 2h4"/>',
  sliders: '<path d="M4 21v-7M4 10V3M12 21v-9M12 8V3M20 21v-5M20 12V3M2 14h4M10 8h4M18 16h4"/>',
  shield: '<path d="M12 2 4 5v6c0 5 3.400 9.300 8 11 4.600-1.700 8-6 8-11V5Z"/><path d="m9 12 2 2 4-4"/>',
  incog: '<path d="M2 12h20M5 12l2-7h10l2 7M9.500 17h5"/><circle cx="7" cy="17" r="2.500"/><circle cx="17" cy="17" r="2.500"/>',
  book: '<path d="M12 7v14M3 5h6a3 3 0 0 1 3 3 3 3 0 0 1 3-3h6v13h-7a2 2 0 0 0-2 2 2 2 0 0 0-2-2H3Z"/>',
  star: '<path d="M12 1.800 13.760 7.750 19.210 4.790 16.250 10.240 22.200 12 16.250 13.760 19.210 19.210 13.760 16.250 12 22.200 10.240 16.250 4.790 19.210 7.750 13.760 1.800 12 7.750 10.240 4.790 4.790 10.240 7.750Z"/>',
  clock: '<path d="M12 3a9 9 0 1 0 0 18 9 9 0 0 0 0-18ZM12 7v5l3 2"/>', down: '<path d="M21 15v4a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-4M7 10l5 5 5-5M12 15V3"/>',
  side: '<rect x="3" y="4" width="18" height="16" rx="3"/><path d="M9 4v16"/>',
  surf: '<path d="M2 6c.6.5 1.200 1 2.500 1C7 7 7 5 9.500 5c2.600 0 2.400 2 5 2 2.500 0 2.500-2 5-2 1.300 0 1.900.5 2.500 1"/><path d="M2 12c.6.5 1.200 1 2.500 1 2.500 0 2.500-2 5-2 2.600 0 2.400 2 5 2 2.500 0 2.500-2 5-2 1.300 0 1.900.5 2.500 1"/><path d="M2 18c.6.5 1.200 1 2.500 1 2.500 0 2.500-2 5-2 2.600 0 2.400 2 5 2 2.500 0 2.500-2 5-2 1.300 0 1.900.5 2.500 1"/>'
};
const ic = (n, s = 18) => `<svg width="${s}" height="${s}" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">${P[n]}</svg>`;
const COLORS = ['#a8402c', '#3f7d3a', '#5a6072', '#b8174c', '#2f6fb0', '#7a4fc0', '#9a6a12', '#1c7f86'];
const host = (u) => { try { return new URL(u).hostname.replace(/^www\./, ''); } catch { return String(u); } };
const color = (h) => { let n = 0; for (const c of h) n = (n * 31 + c.charCodeAt(0)) >>> 0; return COLORS[n % COLORS.length]; };
const fav = (u, cls = '', icon) => { const h = host(u), web = /^https?:/.test(u || '') && h && !(S && S.priv); const src = icon || (web ? new URL(u).origin + '/favicon.ico' : ''); return `<span class="fav ${cls}" style="--c:${color(h)}" aria-hidden="true">${esc((h[0] || '?').toUpperCase())}${src ? `<img src="${esc(src)}" alt="" loading="lazy" referrerpolicy="no-referrer">` : ''}</span>`; };
addEventListener('error', (e) => { if (e.target.tagName === 'IMG' && e.target.parentNode && e.target.parentNode.classList.contains('fav')) e.target.remove(); }, true);
// a button that sends one command: data-c is the command, data-v its value as JSON
const act = (c, v) => `data-c="${c}"` + (v === undefined ? '' : ` data-v="${esc(JSON.stringify(v))}"`);
const size = (n) => n > 1e9 ? (n / 1e9).toFixed(1) + ' GB' : n > 1e6 ? (n / 1e6).toFixed(1) + ' MB' : Math.ceil(n / 1e3) + ' KB';
const NAMES = { new: 'New tab', bookmarks: 'Bookmarks', history: 'History', downloads: 'Downloads', settings: 'Settings' };
const ENGINES = ['DuckDuckGo', 'Brave Search', 'Google'];
let S = null, cat = 'look';

function winButtons(full) {
  const g = (d) => `<span><svg width="8" height="8" viewBox="0 0 8 8" fill="none" stroke="#1a1200" stroke-width="1.500" stroke-linecap="round" aria-hidden="true"><path d="${d}"/></svg></span>`;
  const f = full ? 'Leave full screen' : 'Full screen';
  return `<div class="wbs"><button class="wb" ${act('min')} aria-label="Minimise" title="Minimise" style="--w:#f5b32a">${g('M1.500 4h5')}</button><button class="wb" ${act('full')} aria-label="${f}" title="${f}" style="--w:#12a9bd">${g('M4.500 1.500h2v2M3.500 6.500h-2v-2')}</button><button class="wb" ${act('quit')} aria-label="Close window" title="Close window" style="--w:#ee5350">${g('m2 2 4 4M6 2 2 6')}</button></div>`;
}
const dlInfo = (d) => d.state === 'busy' ? (d.pct ? d.pct + '% of ' + size(d.size) : 'Downloading') : d.state === 'failed' ? 'Did not finish' : (d.size ? size(d.size) + ', finished' : 'Finished');

function bar() {
  const t = S.tab, web = !t.page, on = (p) => t.page === p ? ' on' : '';
  const nav = `<button class="ib" ${act('back')} ${t.back ? '' : 'disabled'} aria-label="Back" title="Back">${ic('left', 20)}</button><button class="ib" ${act('fwd')} ${t.fwd ? '' : 'disabled'} aria-label="Forward" title="Forward">${ic('right', 20)}</button><button class="ib" ${act('reload')} aria-label="${t.loading ? 'Stop' : 'Reload'}" title="${t.loading ? 'Stop' : 'Reload'}">${t.loading ? ic('x', 17) : ic('refresh', 17)}</button>`;
  const r = (p, i, dot) => `<button class="ib rl${on(p)}" ${act('page', p)} aria-label="${NAMES[p]}" title="${NAMES[p]}">${ic(i, 19)}${dot ? '<i></i>' : ''}</button>`;
  return `<div class="top"><button class="ib home" ${act('page', 'new')} aria-label="New tab page" title="Home">${ic('surf', 22)}</button><span class="lb" style="flex:1"></span><div class="lb" style="display:flex">${nav}</div></div>
<form class="adr lb" id="adr">${ic('search', 16)}<input id="address" aria-label="Address or search" placeholder="Search or address" autocomplete="off" spellcheck="false">${web && !S.priv ? `<button type="button" class="ib" style="width:34px;height:34px;${S.marked ? 'color:#ff5b37' : ''}" ${act('star')} aria-label="${S.marked ? 'Remove bookmark' : 'Add bookmark'}" title="${S.marked ? 'Remove bookmark' : 'Add bookmark'}">${ic('star')}</button>` : ''}</form>
<div class="so">${nav}<button class="ib${S.pop === 'find' ? ' rl on' : ''}" ${act('pop', 'find')} aria-label="Search or address" title="Search or address">${ic('search', 19)}</button><span class="ln"></span></div>
<div class="acts">${r('bookmarks', 'star')}${r('history', 'clock')}<button class="ib rl${on('downloads')}" ${act('pop', 'dl')} aria-label="Downloads" title="Downloads">${ic('down', 19)}${S.dlDot ? '<i></i>' : ''}</button></div>
<div class="tl">${S.tabs.map((q) => {
    const n = esc(q.title), a = q.id === t.id;
    const snd = q.audio || q.muted ? `<i class="snd${q.muted ? ' off' : ''}">${ic(q.muted ? 'mute' : 'vol', 10)}</i>` : '', pin = q.pinned ? `<i class="pn">${ic('pin', 10)}</i>` : '';
    return `<div class="tab${a ? ' on' : ''}${q.pinned ? ' pinned' : ''}${q.asleep ? ' zz' : ''}" title="${n}" data-mid="${q.id}"><button class="tb" ${act('pick', q.id)} ${a ? 'aria-current="page"' : ''} aria-label="${n}${q.pinned ? ', pinned' : ''}${q.muted ? ', muted' : q.audio ? ', playing sound' : ''}"><span class="fw">${q.page ? `<span style="color:var(--atext)">${ic('surf', 20)}</span>` : fav(q.url, q.loading ? 'load' : '', q.icon)}${snd}${pin}</span><span class="ell lb" style="flex:1">${n}</span></button>${q.audio || q.muted ? `<button class="ib lb x" ${act('mute', q.id)} aria-label="${q.muted ? 'Unmute' : 'Mute'} ${n}" title="${q.muted ? 'Unmute' : 'Mute'}">${ic(q.muted ? 'mute' : 'vol', 14)}</button>` : ''}${q.pinned ? '' : `<button class="ib lb x" ${act('close', q.id)} aria-label="Close ${n}">${ic('x', 14)}</button>`}${a ? '<b class="lb"></b>' : ''}</div>`;
  }).join('')}<button class="side nt" ${act('new')} aria-label="New tab" title="New tab">${ic('plus')}<span class="lb">New tab</span></button></div>
<button class="side more${S.pop === 'menu' || S.pop === 'shield' || t.page === 'settings' ? ' on' : ''}" ${act('pop', 'menu')} aria-label="Settings and more" title="Settings and more">${ic('sliders', 19)}<span class="lb">Settings and more</span></button>`;
}

function list(rows, empty) { return `<div class="lst">${rows.join('')}</div>${rows.length ? '' : `<p style="color:var(--haze);font-size:16px">${empty}</p>`}`; }
const item = (open, icon, n, s, tm, del, label) => `<div class="row li"><button ${open}>${icon}<span style="flex:1"><span class="n ell">${esc(n)}</span><span class="s ell">${esc(s)}</span></span>${tm ? `<time>${tm}</time>` : ''}</button><button class="ib" ${del} aria-label="${esc(label)}" title="${esc(label)}">${ic('x', 16)}</button></div>`;
const when = (ms) => { const d = new Date(ms), t = d.toLocaleTimeString([], { hour: '2-digit', minute: '2-digit', hour12: false }); return d.toDateString() === new Date().toDateString() ? t : d.toLocaleDateString([], { day: 'numeric', month: 'short' }) + ', ' + t; };

const note = () => S.note ? `<p class="note">${esc(S.note)}</p>` : '';
const sw = (k, n, s) => `<div class="opt"><div><div class="n">${n}</div><div class="s">${s}</div></div><button class="sw" role="switch" aria-checked="${!!S.set[k]}" aria-label="${n}" ${act('set', [k, !S.set[k]])}></button></div>`;
const seg = (k, n, s, o) => `<div class="opt"><div><div class="n">${n}</div><div class="s">${s}</div></div><div class="segs">${o.map(([v, l]) => `<button class="seg" aria-pressed="${S.set[k] === v}" ${act('set', [k, v])}>${l}</button>`).join('')}</div></div>`;
const does = (c, n, s, l) => `<div class="opt"><div><div class="n">${n}</div><div class="s">${s}</div></div><button class="btn" ${act(c)}>${l}</button></div>`;
const CATS = {
  look: ['Appearance', () => seg('theme', 'Theme', 'Dark and light both follow DotBase.', [['dark', 'Dark'], ['light', 'Light']]) + sw('webdark', 'Dark websites', 'With the dark theme, sites that have a dark look of their own use it. Surf never repaints a site itself.') + seg('frame', 'Title bar', 'The desktop\'s own bar, or Surf\'s thin bar with round buttons.', [['desktop', 'Desktop'], ['surf', 'Surf']]) + sw('waves', 'Waves on the new tab page', 'The picture behind the search box.') + sw('count', 'Show how much was blocked', 'The counter under your favourites.')],
  start: ['Startup', () => seg('start', 'When Surf opens', 'What you see first.', [['new', 'New tab page'], ['last', 'Last tabs']]) + sw('sleep', 'Sleeping tabs', 'Tabs you have not looked at for a while let go of their memory, and load again when you open them. Keeps Surf quick with many tabs.') + does('default', 'Default browser', 'Open links from other apps in Surf.', 'Make Surf the default')],
  shields: ['Shields', () => sw('block', 'Block ads and trackers', 'You can still turn it off for a single site.') + seg('level', 'Blocking strength', 'Aggressive also removes social media buttons and embeds, and can break some sites.', [['standard', 'Standard'], ['aggressive', 'Aggressive']]) + (WIN ? '' : sw('cookies', 'Block cross-site cookies', 'Stops companies from following you between sites.')) + does('lists', 'Filter lists', esc(S.lists), 'Update now')],
  privacy: ['Privacy', () => sw('https', 'Upgrade connections to HTTPS', 'Opens sites over a secure connection when they offer one, and falls back when they don\'t.') + sw('cleanurl', 'Remove trackers from links', 'Takes out parts of addresses like utm_source and fbclid that follow you from site to site.') + sw('clear', 'Clear browsing data on exit', 'History, cookies and cache go when Surf closes.') + does('wipe', 'Clear browsing data now', 'Removes history, cookies and cache. Signs you out of sites.', 'Clear')],
  passwords: ['Passwords', () => { const v = S.vault || {}; if (v.error) return `<p class="note">${esc(v.error)}</p>`;
    return sw('fill', 'Fill in saved passwords', 'On sites with a secure connection, as soon as the page opens.') + note() + `<div class="opt"><div><div class="n">Import passwords from a file</div><div class="s">Export them as CSV from Chrome, Brave, Edge or Firefox, then pick the file here.</div></div><button class="btn" ${act('csv')}>Choose file</button></div>`
      + `<div style="margin:22px -12px 0">${(v.logins || []).map((l) => `<div class="row li"><span class="fav" style="--c:${color(l.host)}">${esc((l.host[0] || '?').toUpperCase())}</span><span style="flex:1"><span class="n ell">${esc(l.host)}</span><span class="s ell">${esc(l.user || '(no user name)')}</span></span><code class="pw" id="pw${l.id}">••••••••</code><button class="btn" ${act('reveal', l.id)}>Show</button><button class="btn" ${act('copypw', l.id)}>Copy</button><button class="ib" ${act('delpw', l.id)} aria-label="Delete the password for ${esc(l.host)}" title="Delete">${ic('x', 16)}</button></div>`).join('') || '<p style="color:var(--haze);padding:0 12px">No saved passwords yet. Surf offers to save one when you sign in to a site.</p>'}</div>`
      + ((v.never || []).length ? `<h2 class="h2">Never saved on</h2>${v.never.map((h) => `<div class="opt"><div class="n">${esc(h)}</div><button class="btn" ${act('unnever', h)}>Remove</button></div>`).join('')}` : '')
      + `<p class="muted" style="margin-top:22px">Passwords are encrypted. The key is kept in ${esc(v.keeper || 'your system keyring')}.</p>`; }],
  cards: ['Payment cards', () => { const v = S.vault || {}; if (v.error) return `<p class="note">${esc(v.error)}</p>`;
    return `<div style="margin:0 -12px">${(v.cards || []).map((c) => `<div class="row li"><span class="fav" style="--c:#2f6fb0">${ic('card', 16)}</span><span style="flex:1"><span class="n ell">${esc(c.nick || c.brand)} •••• ${esc(c.last4)}</span><span class="s ell">${esc(c.name)}${c.name ? ', ' : ''}expires ${esc(c.exp)}</span></span><button class="ib" ${act('delpw', c.id)} aria-label="Delete this card" title="Delete">${ic('x', 16)}</button></div>`).join('') || '<p style="color:var(--haze);padding:0 12px">No cards yet.</p>'}</div>`
      + `<h2 class="h2">Add a card</h2><form id="cardf" class="cardf"><label>Card number<input name="number" inputmode="numeric" autocomplete="off" maxlength="23" required></label><label>Name on card<input name="name" autocomplete="off"></label><label>Month<input name="month" inputmode="numeric" maxlength="2" placeholder="MM" required></label><label>Year<input name="year" inputmode="numeric" maxlength="4" placeholder="YY" required></label><label>Nickname<input name="nick" autocomplete="off" placeholder="Optional"></label><button class="btn pr">Save card</button></form>`
      + note() + `<p class="muted" style="margin-top:18px">Cards are encrypted like your passwords. Surf never keeps the security code (CVC). To fill a card, open the settings menu on a payment page and choose Fill card.</p>`; }],
  import: ['Import', () => `<p style="color:var(--haze);margin-bottom:8px">Brings bookmarks, history and passwords from another browser on this computer. Nothing is removed there.</p>` + note()
    + (S.sources === null ? '<p class="muted">Looking for browsers…</p>' : (S.sources || []).map((b) => `<div class="opt"><div><div class="n">${esc(b.name)}</div><div class="s">${b.firefox ? 'Bookmarks and history. For passwords, export them in Firefox as a CSV file.' : 'Bookmarks, history and passwords'}</div></div><button class="btn" ${act('import', b.id)}>Import</button></div>`).join('') || '<p class="muted">Surf found no other browser on this computer.</p>')
    + `<div class="opt"><div><div class="n">Passwords from a CSV file</div><div class="s">Every browser can export one.</div></div><button class="btn" ${act('csv')}>Choose file</button></div>`],
  video: ['Video', () => WIN ? '<p class="muted">Windows decides how videos are decoded.</p>' : sw('hwvideo', 'Decode videos on the graphics card', 'Uses less power on some computers, but on many others videos stop loading after a few tabs. Off, the processor decodes them. Takes effect the next time Surf starts.')],
  search: ['Search engine', () => seg('engine', 'Search with', 'Used by the address bar and the new tab page.', ENGINES.map((e) => [e, e]))],
  about: ['About', () => `<div class="opt"><div><div class="n">Surf ${esc(S.ver)}</div><div class="s">A small private browser. Open source under the Mozilla Public License 2.0.</div></div></div>`]
};

function main() {
  const t = S.tab, p = t.page;
  if (t.reader) return `<div class="scroll"><article class="read"><h1>${esc(t.reader.title)}</h1><p style="color:var(--haze);font-size:16px">${esc(host(t.url))}, reader view</p>${t.reader.parts.length ? t.reader.parts.map(([k, x]) => { const g = { H: 'h2', B: 'blockquote', C: 'pre' }[k] || 'p'; return `<${g}>${k === 'L' ? '• ' : ''}${esc(x)}</${g}>`; }).join('') : '<p>Surf found no article on this page.</p>'}</article></div>`;
  if (t.error) return `<div class="oops"><div><h1>This page didn't open</h1><p>${esc(t.error)}</p><button class="btn pr" ${act('reload')}>Try again</button></div></div>`;
  if (!p) return '';
  if (p === 'new') {
    const h = new Date().getHours(), g = S.priv ? 'Private' : h < 5 ? 'Good night' : h < 12 ? 'Good morning' : h < 18 ? 'Good afternoon' : 'Good evening';
    return `<div class="new">${S.set.waves ? '<svg class="wv" viewBox="0 0 1440 320" preserveAspectRatio="none" aria-hidden="true"><path d="M0 120C200 40 380 40 620 120S1080 210 1440 70V320H0Z" fill="currentColor" opacity=".07"/><path d="M0 200C260 120 460 130 700 200S1200 270 1440 160V320H0Z" fill="currentColor" opacity=".1"/><path d="M0 270C240 210 500 210 760 262S1220 310 1440 240V320H0Z" fill="currentColor" opacity=".16"/></svg>' : ''}<div class="in"><div><h1 class="hi">${g}<span class="dot">.</span></h1><p class="sub">${S.priv ? 'Surf forgets history, cookies and searches when you close this window. Sites and your internet provider can still see your visit.' : 'Where to next?'}</p></div>
<form class="big" id="bigf">${ic('search', 20)}<input id="big" aria-label="Search the web" placeholder="Search with ${esc(S.set.engine)}" autocomplete="off" spellcheck="false"><button class="go" aria-label="Go">${ic('right', 20)}</button></form>
${S.priv || !S.marks.length ? '' : `<div class="doors">${S.marks.slice(0, 5).map((m) => `<button class="door" style="--c:${color(host(m.url))}" ${act('go', m.url)} title="${esc(m.url)}">${fav(m.url)}<span class="ell">${esc(m.title)}</span></button>`).join('')}</div>`}
${S.set.count && !S.priv ? `<p class="cnt">${ic('shield', 17)}${S.set.block ? S.today + ' ads and trackers blocked today' : 'Ad and tracker blocking is off'}</p>` : ''}</div></div>`;
  }
  let head = NAMES[p], extra = '', inner = '', side = '';
  if (p === 'bookmarks') inner = list(S.marks.map((m) => item(act('go', m.url), fav(m.url), m.title, m.url, '', act('unmark', m.url), 'Remove ' + m.title)), S.priv ? 'Bookmarks stay in your normal window.' : 'No bookmarks yet. Open the settings menu on a page to keep it here.');
  if (p === 'history') { inner = list(S.hist.map((m) => item(act('go', m.url), fav(m.url), m.title, m.url, when(m.t), act('unhist', m.t), 'Remove ' + m.title)), S.priv ? 'A private window keeps no history.' : 'Your history is empty.'); if (S.hist.length) extra = `<button class="btn" ${act('clearhist')}>${ic('trash', 16)}Clear history</button>`; }
  if (p === 'downloads') { inner = list(S.dls.map((d) => item(act('opendl', d.id), '<span class="fav" style="--c:#5a6072">↓</span>', d.name, dlInfo(d), when(d.id), act('undl', d.id), 'Remove ' + d.name + ' from this list')), 'No downloads yet.'); extra = `<button class="btn" ${act('folder')}>Open the folder</button>`; }
  if (p === 'settings') { head = CATS[cat][0]; side = `<nav class="menu" aria-label="Settings sections">${Object.keys(CATS).map((k) => `<button class="side${k === cat ? ' on' : ''}" data-cat="${k}">${CATS[k][0]}</button>`).join('')}</nav>`; inner = CATS[cat][1](); }
  return `<div class="lib">${side}<div class="body"><div><div class="hd"><h1>${head}<span>.</span></h1>${extra}</div>${inner}</div></div></div>`;
}

// Redraw a part only when its markup changed, so typing and scrolling are left alone.
const last = {};
function put(id, html) {
  if (last[id] === html) return false;
  last[id] = html;
  const el = document.getElementById(id), sc = $('.scroll,.body,.new,.tl', el), y = sc ? sc.scrollTop : 0;
  const f = document.activeElement, keep = el.contains(f) && f.tagName === 'INPUT' ? [f.id, f.value, f.selectionStart, f.selectionEnd] : null;
  el.innerHTML = html;
  const n = $('.scroll,.body,.new,.tl', el); if (n) n.scrollTop = y;
  const k = keep && document.getElementById(keep[0]); if (k) { k.value = keep[1]; k.focus(); k.setSelectionRange(keep[2], keep[3]); }
  return true;
}
const look = () => { document.body.className = (S.set.theme === 'light' ? 'lt' : 'dk') + (WIN ? ' win' : ''); document.body.style.setProperty('--ac', S.priv ? '#b08cff' : '#17b2d3'); document.body.style.setProperty('--pad', S.pad + 'px'); document.body.classList.toggle('flat', !S.pad); };

let seen = '';
window.draw = (s) => {
  S = s; look();
  if (POP) return drawPop();
  if (!$('.root')) document.body.innerHTML = '<div class="root"><header class="hm" id="hm"></header><div class="app"><nav id="bar" class="bar" aria-label="Surf"></nav><div id="main"></div></div></div>';
  $('#hm').style.display = S.full || S.set.frame !== 'surf' ? 'none' : ''; put('hm', `<span class="ell wt">${esc(S.tab.page === 'new' ? (S.priv ? 'Surf, private' : 'Surf') : S.tab.title)}</span>${winButtons(false)}`);
  $('#bar').className = S.wide ? 'bar' : 'bar slim'; $('#bar').style.display = S.video ? 'none' : ''; if (!drag || !drag.on) put('bar', bar());
  const a = $('#address'); if (a && document.activeElement !== a) a.value = S.tab.page ? '' : S.tab.url;
  const key = S.tab.id + (S.tab.page || '');
  if (put('main', main()) && key !== seen) { const n = $('.scroll,.body,.new'); if (n) n.scrollTop = 0; }
  if (key !== seen) { seen = key; hits = []; const b = $('#big'); if (b) { b.value = ''; b.focus(); } }
  if (hits.length && !$('.sugg')) drawHits();
};
window.section = (k) => { cat = k; if (S) window.draw(S); };
window.revealed = (id, p) => { const e = document.getElementById('pw' + id); if (e) { e.textContent = p; e.classList.add('on'); setTimeout(() => { e.textContent = '••••••••'; e.classList.remove('on'); }, 15000); } };
window.focusAddress = () => { const a = $('#address'); if (a) { a.focus(); a.select(); } };

// --- floating panel ---
let kind = '', hits = [], sel = -1;
window.show = (k) => { kind = k; hits = []; sel = -1; delete last.pop; drawPop(true); };
function drawPop(fresh) {
  if (!S || !kind) return;
  if (!$('#pop')) document.body.innerHTML = '<div id="pop"></div>';
  const t = S.tab, web = !t.page; let h = '';
  if (kind === 'win') h = `<div class="pop" style="padding:2px 4px;border-radius:17px">${winButtons(true)}</div>`;
  if (kind === 'find') h = `<form class="pop" id="pf" style="padding:9px;border-radius:28px"><div class="find">${ic('search')}<input id="q" aria-label="Search or type an address" placeholder="Search or type an address" autocomplete="off" spellcheck="false"><button class="go" aria-label="Go">${ic('right', 19)}</button></div><div id="hits"></div></form>`;
  if (kind === 'text') h = `<form class="pop" id="pt" style="padding:6px;border-radius:22px"><div class="find">${ic('search')}<input id="q" aria-label="Find on this page" placeholder="Find on this page" autocomplete="off" spellcheck="false"><button type="button" class="ib" ${act('findprev')} aria-label="Previous">${ic('left', 16)}</button><button class="ib" aria-label="Next">${ic('right', 16)}</button><button type="button" class="ib" ${act('unpop')} aria-label="Close">${ic('x', 16)}</button></div></form>`;
  if (kind === 'save' && S.offer) h = `<section class="pop" aria-label="Save password" style="padding:18px"><div style="display:flex;gap:12px;align-items:center"><span style="color:var(--atext)">${ic('key', 20)}</span><div style="flex:1"><div style="font-size:16px;font-weight:700">Save password?</div><div class="ell" style="color:var(--haze)">${esc(S.offer.user || 'No user name')} on ${esc(S.offer.host)}</div></div></div><div style="display:flex;gap:8px;margin-top:16px"><button class="btn pr" style="flex:1" ${act('savepw')}>Save</button><button class="btn" ${act('nopw')}>Not now</button><button class="btn" ${act('neverpw')}>Never here</button></div></section>`;
  if (kind === 'logins') h = `<section class="pop" aria-label="Choose a sign-in">${(S.logins || []).map((l) => `<button class="row" ${act('fillpw', l.id)}>${ic('key')}<span class="ell" style="flex:1">${esc(l.user || '(no user name)')}</span></button>`).join('')}</section>`;
  if (kind === 'cards') h = `<section class="pop" aria-label="Choose a card">${(S.cardList || []).map((c) => `<button class="row" ${act('fillcard', c.id)}>${ic('card')}<span class="ell" style="flex:1">${esc(c.nick || c.brand)} •••• ${esc(c.last4)}</span><span class="muted">${esc(c.exp)}</span></button>`).join('')}<p class="muted" style="padding:6px 10px 2px">Type the security code yourself.</p></section>`;
  if (kind === 'dl') h = `<section class="pop" aria-label="Recent downloads">${S.dls.slice(0, 3).map((d) => `<button class="row" ${act('opendl', d.id)}><span style="color:var(--atext)">${ic('file')}</span><span style="flex:1"><span class="ell" style="display:block;font-weight:600">${esc(d.name)}</span><span class="muted">${esc(dlInfo(d))}</span></span></button>`).join('') || '<p class="muted" style="padding:10px">No downloads yet.</p>'}<button class="row" ${act('page', 'downloads')} style="font-weight:600;color:var(--atext)">Show all downloads</button></section>`;
  if (kind === 'menu') h = `<section class="pop" aria-label="Settings and more"><button class="row" ${web ? act('pop', 'shield') : act('section', 'shields')}>${ic('shield')}<span style="flex:1">Shields</span><span style="color:var(--atext);font-weight:600;font-size:13px">${!S.set.block || (web && !S.siteOn) ? 'Off' : web ? t.blocked.length + ' blocked' : 'On'}</span></button><button class="row" ${act('priv')}>${ic('incog')}New private window</button><hr>${web && !S.priv ? `<button class="row" ${act('star')}>${ic('star')}${S.marked ? 'Remove bookmark' : 'Bookmark this page'}</button>` : ''}${web ? `<button class="row" ${act('pin')}>${ic('pin')}${t.pinned ? 'Unpin this tab' : 'Pin this tab'}</button>` : ''}${web && (t.audio || t.muted) ? `<button class="row" ${act('mute')}>${ic(t.muted ? 'vol' : 'mute')}${t.muted ? 'Unmute this tab' : 'Mute this tab'}</button>` : ''}${web ? `<button class="row" ${act('dup')}>${ic('copy')}Duplicate this tab</button>` : ''}${web && S.fillable ? `<button class="row" ${act('fillpw')}>${ic('key')}Fill password</button>` : ''}${web && S.cardCount ? `<button class="row" ${act('fillcard')}>${ic('card')}Fill card</button>` : ''}${web ? `<button class="row" ${act('reader')}>${ic('book')}${t.reader ? 'Leave reader view' : 'Reader view'}</button><button class="row" ${act('print')}>${ic('file')}Print</button>` : ''}<button class="row" ${act('wide')}>${ic('side')}${S.wide ? 'Shrink the bar' : 'Widen the bar'}</button><hr><button class="row" ${act('section', 'look')}>${ic('sliders')}Settings</button></section>`;
  if (kind === 'shield') { const g = {}; t.blocked.forEach((b) => { g[b] = (g[b] || 0) + 1; }); const on = S.siteOn && S.set.block, n = t.blocked.length;
    h = `<section class="pop" aria-label="Protection on this site" style="padding:18px"><div style="display:flex;align-items:center;gap:12px"><div style="flex:1"><div class="ell" style="font-size:16px;font-weight:700">${esc(host(t.url))}</div><div style="color:var(--haze)">${!on ? 'Protection is off' : n ? n + (n === 1 ? ' ad or tracker blocked' : ' ads and trackers blocked') : 'Nothing blocked here yet'}</div></div><button class="sw" role="switch" aria-checked="${on}" aria-label="Block ads and trackers on this site" ${act('site')}></button></div>${on && n ? `<div style="margin-top:14px;padding-top:12px;border-top:1px solid var(--seam2);display:flex;flex-direction:column;gap:8px">${Object.keys(g).slice(0, 6).map((b) => `<div style="display:flex;gap:10px;align-items:center"><span style="width:6px;height:6px;border-radius:50%;background:var(--ac);flex:none"></span><span class="ell" style="flex:1">${esc(b)}</span><span class="muted">${g[b]}</span></div>`).join('')}</div>` : ''}<p class="muted" style="margin:14px 0 0">Turn this off if something on the site doesn't work.</p><button class="btn" ${act('section', 'shields')} style="width:100%;margin-top:14px">Shield settings</button></section>`; }
  if (put('pop', h) || fresh) { const q = $('#q'); if (q && fresh) { if (kind === 'find') q.value = web ? t.url : ''; q.focus(); q.select(); } measure(); }
}
const measure = () => { const p = $('#pop'); if (p) requestAnimationFrame(() => send('size', Math.ceil(p.getBoundingClientRect().height))); };
window.found = (h) => { hits = h; sel = -1; drawHits(); };
function sugg() { if (POP) return $('#hits'); const i = document.activeElement; if (!i || (i.id !== 'big' && i.id !== 'address')) return null; const f = i.closest('form'); let el = f.querySelector('.sugg'); if (!el) { el = document.createElement('div'); el.className = 'sugg'; f.appendChild(el); } return el; }
function drawHits() { const el = sugg(); if (!el) return; if (!POP) el.hidden = !hits.length; el.innerHTML = hits.map((m, i) => `<button type="button" class="row${i === sel ? ' sel' : ''}" ${act('go', m.url)}>${fav(m.url)}<span style="flex:1"><span class="ell" style="display:block">${esc(m.title)}</span><span class="ell muted" style="display:block">${esc(m.url)}</span></span></button>`).join(''); el.style.paddingTop = hits.length ? '8px' : ''; measure(); }

// --- input ---
addEventListener('click', (e) => {
  const b = e.target.closest('[data-c],[data-cat]'); if (!b) return;
  if (b.dataset.cat) { if (b.dataset.cat === 'import') send('sources'); window.section(b.dataset.cat); const n = $(`[data-cat="${b.dataset.cat}"]`); if (n) n.focus({ focusVisible: false }); return; }
  send(b.dataset.c, b.dataset.v === undefined ? null : JSON.parse(b.dataset.v));
});
addEventListener('submit', (e) => { e.preventDefault(); if (e.target.id === 'cardf') { const d = Object.fromEntries(new FormData(e.target)); e.target.reset(); return send('addcard', d); } if (e.target.id === 'pt') return send('findnext'); const i = $('input', e.target), v = sel >= 0 && hits[sel] ? hits[sel].url : i.value.trim(); if (v) { i.blur(); send('go', v); } });
addEventListener('input', (e) => { if (e.target.id === 'q') send(kind === 'text' ? 'find' : 'q', e.target.value); if (e.target.id === 'big' || e.target.id === 'address') send('q', e.target.value); });
addEventListener('focusout', (e) => { if (!POP && (e.target.id === 'big' || e.target.id === 'address')) setTimeout(() => { if (document.activeElement !== e.target) { hits = []; sel = -1; document.querySelectorAll('.sugg').forEach((s) => s.remove()); } }, 200); });
addEventListener('focusin', (e) => { if (e.target.id === 'address') setTimeout(() => e.target.select(), 0); });
addEventListener('auxclick', (e) => { const t = e.target.closest('[data-mid]'); if (t && e.button === 1) send('close', +t.dataset.mid); });
addEventListener('contextmenu', (e) => { if (e.target.tagName !== 'INPUT' && !e.target.closest('.read')) e.preventDefault(); });
addEventListener('keydown', (e) => {
  if (e.key === 'Escape') { if (POP) send('unpop'); else if (e.target.id === 'address') { e.target.value = S.tab.page ? '' : S.tab.url; e.target.blur(); } }
  if ((kind === 'find' || (!POP && (e.target.id === 'big' || e.target.id === 'address'))) && hits.length && (e.key === 'ArrowDown' || e.key === 'ArrowUp')) { e.preventDefault(); sel = (sel + (e.key === 'ArrowDown' ? 1 : -1) + hits.length) % hits.length; drawHits(); }
});
if (POP) { addEventListener('blur', () => { if (kind !== 'win' && kind !== 'text') send('blur'); }); document.documentElement.addEventListener('mouseleave', () => { if (kind === 'win') send('cold'); }); }
else {
  const edge = (e) => { if (!WIN || !S || S.full || S.set.frame !== 'surf') return ''; const g = 5, w = innerWidth, h = innerHeight; return (e.clientY < g ? 'n' : e.clientY > h - g ? 's' : '') + (e.clientX < g ? 'w' : e.clientX > w - g ? 'e' : ''); };
  addEventListener('mousemove', (e) => { const d = edge(e); document.documentElement.style.cursor = d ? d + '-resize' : ''; });
  addEventListener('mousedown', (e) => { const d = edge(e); send('press'); if (e.button) return; if (d) { e.preventDefault(); return send('edge', d); } if (e.target.closest('.hm') && !e.target.closest('button')) { e.preventDefault(); send(e.detail === 2 ? 'max' : 'drag'); } });
}
// --- dragging tabs: up and down the list to reorder, out of the bar for a window of its own ---
let drag = null, dragged = false;
function dragTo(e) {
  const d = drag, list = $('.tl'); if (!list) return;
  const r = list.getBoundingClientRect();
  d.out = e.clientX < 0 || e.clientY < 0 || e.clientX > innerWidth || e.clientY > innerHeight || e.clientX > r.right + 56;
  d.el.classList.toggle('tear', d.out);
  d.el.style.transform = d.out ? '' : `translateY(${e.clientY - d.y0 + list.scrollTop - d.top}px)`;
  const tabs = [...list.querySelectorAll('.tab')].filter((t) => t !== d.el);
  let i = 0; for (const t of tabs) { const b = t.getBoundingClientRect(); if (e.clientY > b.top + b.height / 2) i++; }
  d.to = i;
  let ln = $('.dropline', list); if (!ln) { ln = document.createElement('i'); ln.className = 'dropline'; list.appendChild(ln); }
  ln.hidden = d.out;
  const ref = tabs[i] || tabs[tabs.length - 1];
  if (ref) ln.style.top = (tabs[i] ? ref.offsetTop - 2 : ref.offsetTop + ref.offsetHeight + 1) + 'px';
  // Near the ends of a long list, it scrolls along.
  if (!d.out) list.scrollTop += e.clientY < r.top + 24 ? -8 : e.clientY > r.bottom - 24 ? 8 : 0;
}
function dragEnd(e) {
  const d = drag; drag = null; document.body.classList.remove('dragging');
  if (!d || !d.on) return;
  dragged = true; setTimeout(() => { dragged = false; }, 0);
  if (d.out) send('tear', [d.id, e.screenX, e.screenY]); else send('move', [d.id, d.to]);
  delete last.bar; if (S) window.draw(S);
}
if (!POP) {
  addEventListener('mousedown', (e) => {
    const tab = e.button === 0 && e.target.closest('.tl .tab');
    if (!tab || e.target.closest('.x')) return;
    const list = $('.tl');
    drag = { id: +tab.dataset.mid, el: tab, x0: e.clientX, y0: e.clientY, top: list.scrollTop, on: false, out: false, to: 0 };
  });
  addEventListener('mousemove', (e) => {
    if (!drag) return;
    if (!(e.buttons & 1)) return dragEnd(e);
    if (!drag.on) {
      if (Math.hypot(e.clientX - drag.x0, e.clientY - drag.y0) < 6) return;
      drag.on = true; drag.el.classList.add('drag'); document.body.classList.add('dragging');
    }
    dragTo(e);
  });
  addEventListener('mouseup', dragEnd);
  // Alt and the wheel switch tabs. On Linux the window already does this everywhere.
  if (WIN) addEventListener('wheel', (e) => { if (e.altKey && e.deltaY) { e.preventDefault(); send('wheel', e.deltaY > 0 ? 1 : -1); } }, { passive: false });
  // A drag is not a click on the tab it started on.
  addEventListener('click', (e) => { if (dragged) { e.preventDefault(); e.stopImmediatePropagation(); } }, true);
  addEventListener('dragstart', (e) => { if (e.target.closest && e.target.closest('.tl')) e.preventDefault(); });
}
send('ready');
