// The edition somebody hosts at home: first run, summary and settings. Of these, Folio's own server uses the ones that
// are not in its plans, inside Server (`FOLIO`). Contract: docs/FOLIO_CLOUD_PROPIO.md.
// Look: crates/ui/mockup/autoalojar/. It builds on the globals of admin.js and keeps its rules (CSP, escaping).
"use strict";

Object.assign(ICONS, {
  'globe': '<circle cx="12" cy="12" r="10"/><path d="M12 2a14.5 14.5 0 0 0 0 20 14.5 14.5 0 0 0 0-20"/><path d="M2 12h20"/>',
  'route': '<circle cx="6" cy="19" r="3"/><path d="M9 19h8.5a3.5 3.5 0 0 0 0-7h-11a3.5 3.5 0 0 1 0-7H15"/><circle cx="18" cy="5" r="3"/>',
  'sliders': '<path d="M10 5H3"/><path d="M12 19H3"/><path d="M14 3v4"/><path d="M16 17v4"/><path d="M21 12h-9"/><path d="M21 19h-5"/><path d="M21 5h-7"/><path d="M8 10v4"/><path d="M8 12H3"/>',
  'bell': '<path d="M10.268 21a2 2 0 0 0 3.464 0"/><path d="M3.262 15.326A1 1 0 0 0 4 17h16a1 1 0 0 0 .74-1.673C19.41 13.956 18 12.499 18 8A6 6 0 0 0 6 8c0 4.499-1.411 5.956-2.738 7.326"/>',
});

const OWN = (() => {
  const STEPS = ['pass', 'who', 'address', 'space', 'backup', 'mail', 'done'];
  const PAGES = [[['lic', 'shield-check']], [['space', 'hard-drive'], ['keep', 'history'], ['backup', 'layers']], [['people', 'users'], ['net', 'globe'], ['mail', 'mail'], ['alerts', 'bell']], [['safe', 'key-round'], ['ver', 'refresh-cw'], ['gen', 'sliders']]];
  const FOLIO = [[['space', 'hard-drive'], ['backup', 'layers']], [['people', 'users'], ['mail', 'mail'], ['alerts', 'bell']], [['safe', 'shield-check'], ['ver', 'refresh-cw'], ['gen', 'sliders']]];
  const RECOMMENDED = {per_person: 50 * GB, history_days: 30, backup: {on: true, every: 'day', hour: 4, keep: 14}, mail: {on: false}};
  // What is being typed or looked at, and is gone with the screen.
  let o = {}, stepShown = 0, saves = Promise.resolve(), name = '', url = '', quick = false;
  const fresh = () => { o = {pw: '', lost: false, code: '', addr: null, check: null, mail: null, test: null, detail: '', restore: false, key: false, conn: null, to: null, slide: null, who: null, asked: false}; };
  fresh();

  // Without Docker, what is done outside the panel is another thing.
  const tn = k => t(S.me.service ? k + '.service' : k);
  const K = setKey, A = () => '/' + K();
  const here = () => own() || ['server', 'setup', 'login'].includes(S.route);
  const folioPages = () => pw() ? FOLIO.map((g, i) => i === 1 ? [['net', 'globe'], ...g] : g) : FOLIO;
  const settings = () => own() ? 'settings' : 'server';
  const d = () => data(K());
  const cfg = () => d().settings;
  const house = () => (location.hostname.includes(':') ? `[${location.hostname.replace(/[[\]]/g, '')}]` : location.hostname);
  const inWizard = () => !S.me.ready;

  Object.assign(SAID, {bad_list: 'own.bad_list', full: 'own.full_err', need_key: 'own.need_key', wrong_key: 'own.wrong_key', home_only: 'own.home_only', copying: 'own.copying', no_network: 'own.no_network', not_ready: 'own.lic.not_ready', too_many: 'own.lic.too_many', no_seats: 'own.lic.no_seats'}, Object.fromEntries(['token', 'zone', 'need_zone', 'need_dns', 'need_tunnel', 'offline', 'shared', 'deep', 'no_program', 'said', 'gone', 'other', 'down'].map(k => ['cf_' + k, 'own.cf_' + k])));

  // ---------- routes ----------
  const nav = [['home', 'house'], ['ink', 'feather'], ['settings', 'sliders']];
  const navOn = () => S.route === 'settings' || S.route === 'log' ? 'settings' : S.route === 'ink' ? 'ink' : 'home';
  function needs() {
    return ({ink: INK.needs(), home: ['overview', 'own', 'accounts', 'invites', 'codes', 'license'], account: ['account/' + S.arg, 'overview', 'accounts', 'own'], log: ['log/' + LOGS[S.logF], 'own'], pages: ['pages', 'overview', 'own'],
      settings: S.arg === 'backup' || S.arg === 'lic' ? ['overview', 'own', 'license'] : ['own', 'license'], setup: S.arg === 'pass' ? ['restorable'] : S.arg === 'who' ? ['own', 'license'] : ['own']})[S.route] || [];
  }
  function routeOwn(err = '') {
    closeMenu(); $$('.backdrop').forEach(b => b._close?.(null));
    if (own() && LOGS.includes('plan')) LOGS.splice(LOGS.indexOf('plan'), 1);
    const [r = '', a = ''] = location.hash.replace(/^#\//, '').split('/');
    let to = ['home', 'ink', 'settings', 'setup', 'account', 'log', 'pages', 'login'].includes(r) ? r : 'home', arg = a;
    if (!S.me.password) { to = 'setup'; arg = 'pass'; }
    else if (!S.me.signed_in) { if (to !== 'login') S.after = location.hash; to = 'login'; arg = ''; }
    else if (!S.me.ready) { to = 'setup'; arg = STEPS.indexOf(a) > 0 && r === 'setup' ? a : 'who'; }
    else if (to === 'login' || (to === 'setup' && a !== 'address' && a !== 'mail')) { to = 'home'; arg = ''; }
    if (to === 'settings' && arg && !PAGES.flat().some(p => p[0] === arg)) arg = '';
    if (to === 'account' || to === 'ink') { try { arg = decodeURIComponent(a); } catch { arg = ''; } }
    if (to === 'home' || to === 'login' || to === 'log' || to === 'pages') arg = '';
    const hash = '#/' + to + (arg ? '/' + encodeURIComponent(arg) : '');
    if (location.hash !== hash) history.replaceState(null, '', hash);
    if (to !== S.route || arg !== S.arg) { const key = o.key, pw = o.pw; fresh(); o.key = key; if (arg === 'pass') o.pw = pw; }
    S.route = to; S.arg = arg; S.gateErr = err;
    title(); render('enter'); $('#main').scrollTop = 0; S.refreshed = Date.now();
    ($('#view [data-af]') || $('#view h1'))?.focus({preventScroll: true});
    if (to !== 'login') reload();
  }
  function title() {
    const k = S.route === 'ink' ? 'ink.own' : S.route === 'setup' ? 'own.title.setup' : S.route === 'settings' ? S.arg ? 'own.set.' + S.arg : 'nav.settings' : 'title.' + S.route;
    document.title = `${t(S.route === 'home' || S.route === 'log' || S.route === 'pages' ? 'nav.' + S.route : k)} · Folio Cloud`;
  }
  async function state() { S.me = await send('GET', '/state'); }

  // The server starts again inside: the page waits for it and goes on where it was.
  async function restarted() {
    S.restarting = true; closeMenu(); render('enter');
    const from = Date.now();
    await wait(1500);
    for (;;) {
      try { await state(); if (S.me.restarting) throw 0; break; } catch { if (Date.now() - from > 60000) o.stuck = true, render(); await wait(1000); }
    }
    S.restarting = false; o.stuck = false; S.d = {};
  }

  // ---------- saving ----------
  // Only what changed goes. It shows at once and goes back if the server says no.
  const merge = (to, patch) => { const was = {}; for (const [k, v] of Object.entries(patch)) { if (v && typeof v === 'object') was[k] = merge(to[k], v); else { was[k] = to[k]; to[k] = v; } } return was; };
  const changed = (now, patch) => { const out = {}; for (const [k, v] of Object.entries(patch)) { if (v && typeof v === 'object') { const x = changed(now[k] || {}, v); if (Object.keys(x).length) out[k] = x; } else if (now[k] !== v) out[k] = v; } return out; };
  function saved() { $$('#toasts .saved').forEach(x => x.remove()); toast(t('own.saved')); $$('#toasts .toast').at(-1)?.classList.add('saved'); }
  async function put(patch) {
    let r;
    try { r = await api('PUT', A(), patch); } catch (x) { if (x.code === 'conflict') x.code = 'copying'; throw x; }
    const e = S.d[K()] ??= {seq: 0};
    e.seq++; const {restarting, ...v} = r; if (v.settings) { e.v = v; e.st = 'ok'; }
    return restarting;
  }
  function save(patch, quiet) {
    patch = changed(cfg(), patch);
    if (!Object.keys(patch).length) return Promise.resolve(true);
    const was = merge(cfg(), patch); render();
    return saves = saves.then(async () => {
      try {
        const again = await put(patch);
        if (again) { await restarted(); route(); } else render();
        if (!quiet) saved();
        return true;
      } catch (e) {
        if (d()) merge(cfg(), was);
        o.slide = null; render();
        if (e.code !== 'signed_out') toast(said(e), {bad: 1});
        return false;
      }
    });
  }

  // ---------- the password, again ----------
  const pwField = (id, label, auto, more = '') => `<label class="fl"><span class="lbl">${T(label)}</span><span class="field"><input id="${id}" type="password" autocomplete="${auto}" ${more}></span></label>`;
  async function confirm(signal) {
    if (!pw()) return confirmMe(signal);
    const ok = await layer(`${head('key-round', t('own.confirm.title'), t('own.confirm.text'))}${pwField('cpw', 'own.password', 'current-password', 'data-af')}<div class="dlg-actions"><button type="button" class="btn" data-x>${T('do.cancel')}</button><button type="button" class="btn pri" id="ok" disabled><span>${T('own.confirm.go')}</span></button></div>`, (box, close, stop) => {
      const i = $('#cpw', box), b = $('#ok', box);
      i.oninput = () => { b.disabled = !i.value; }; i.onkeydown = e => { if (e.key === 'Enter' && !b.disabled) b.click(); };
      b.onclick = working(box, close, stop, () => send('POST', '/own/confirm', {password: i.value}));
      signal?.addEventListener('abort', () => close(null));
    });
    if (!ok) throw new Fail('cancelled');
  }
  function changePassword() {
    layer(`${head('key-round', t('own.pw.title'), t('own.pw.text'))}${pwField('pwo', 'own.pw.old', 'current-password', 'data-af')}${pwField('pwn', 'own.pw.new', 'new-password')}<div class="note">${T('own.pw.min')}</div><div class="dlg-actions"><button type="button" class="btn" data-x>${T('do.cancel')}</button><button type="button" class="btn pri" id="ok" disabled><span>${T('own.change')}</span></button></div>`, (box, close, signal) => {
      const a = $('#pwo', box), n = $('#pwn', box), b = $('#ok', box);
      box.oninput = () => { b.disabled = !a.value || n.value.length < 10; };
      box.onkeydown = e => { if (e.key === 'Enter' && e.target.matches('input') && !b.disabled) b.click(); };
      b.onclick = working(box, close, signal, async () => { await api('POST', '/own/change-password', {old: a.value, password: n.value}, signal); toast(t('own.pw.done')); load('own'); });
    });
  }

  // ---------- restoring ----------
  async function wake() { await restarted(); history.replaceState(null, '', '#/home'); route(); if (S.me.password) toast(t('own.restored')); }
  const hex = b => [...new Uint8Array(b)].map(x => x.toString(16).padStart(2, '0')).join('');
  async function keyDialog(id) {
    const how = await layer(`${head('key-round', t('own.restore_key.title'), t('own.restore_key.text'))}<label class="fl"><span class="lbl">${T('own.key')}</span><input type="file" id="kf" class="file" data-af></label><div class="dlg-actions"><button type="button" class="btn" id="nokey">${T('own.restore_nokey')}</button><span class="gap"></span><button type="button" class="btn" data-x>${T('do.cancel')}</button><button type="button" class="btn pri" id="ok" disabled><span>${T('own.restore_go')}</span></button></div>`, (box, close, signal) => {
      const f = $('#kf', box), b = $('#ok', box);
      f.onchange = () => { $('#derr', box)?.remove(); b.disabled = !f.files.length; };
      b.onclick = working(box, close, signal, async () => {
        const chosen = f.files[0];
        // A server's key is a few hundred bytes.
        if (chosen.size > 100000) throw new Fail('wrong_key');
        await send('POST', '/own/restore', {id, key: hex(await chosen.arrayBuffer())});
      });
      $('#nokey', box).onclick = () => close('without');
    });
    if (how === true) return wake();
    if (how !== 'without') return;
    ask({icon: 'triangle-alert', dang: 1, title: t('own.nokey.title'), text: t('own.nokey.text'), ok: t('own.nokey.go'), run: async () => { await send('POST', '/own/restore', {id, without_key: true}); setTimeout(wake, 0); }});
  }

  // ---------- files and the clipboard ----------
  async function file(path, as, retry = true) {
    let r; try { r = await fetch('/api' + path, {signal: AbortSignal.timeout(60000)}); } catch { throw new Fail('offline'); }
    if (!r.ok) {
      let code; try { code = (await r.json()).code; } catch { /* no body */ }
      if (code === 'confirm' && retry) { await confirm(); return file(path, as, false); }
      if (r.status === 401) { signedOut(); throw new Fail('signed_out'); }
      throw new Fail(code || BY_STATUS[r.status] || 'internal', r.status);
    }
    const a = document.createElement('a'); a.href = URL.createObjectURL(await r.blob()); a.download = as;
    document.body.append(a); a.click(); a.remove(); setTimeout(() => URL.revokeObjectURL(a.href), 1000);
  }
  async function copy(text) {
    let ok = false;
    try { await navigator.clipboard.writeText(text); ok = true; } catch {
      // Over plain http there is no clipboard API.
      const a = document.createElement('textarea'), back = document.activeElement; a.value = text; a.className = 'sr'; document.body.append(a); a.select();
      try { ok = document.execCommand('copy'); } catch { /* said below */ } a.remove(); back?.focus();
    }
    toast(t(ok ? 'own.copied' : 'own.copy_failed'), {bad: !ok});
  }

  // ---------- pieces ----------
  const lbtn = (label, a, c = '', more = {}) => btn(label, a, {...more, v: 'lg ' + c});
  const sw = (key, label, on) => `<button type="button" class="sw ${on ? 'on' : ''}" role="switch" aria-checked="${!!on}" aria-label="${esc(label)}" data-act="oSw" data-arg="${key}" id="sw-${key.replace('.', '-')}"><i></i></button>`;
  const line = (c, icon, text, sub = '') => `<div class="chk ${c}">${ic(icon, 16, icon === 'loader-circle' ? 'spin' : '')}<span><b>${esc(text)}</b>${sub ? '<br>' + esc(sub) : ''}</span></div>`;
  const fold = (open, inner, id) => `<div class="fold ${open ? 'open' : ''}" data-row="${id}"${open ? '' : ' inert'}><div>${inner}</div></div>`;
  const srow = row;
  const verSaid = v => v.state ? t('own.ver_' + v.state, {version: v.latest}) : '';

  // Each choice of the settings: what there is now, what can be picked and how it is written.
  const days = n => t('own.n_days', {n}), hours = n => n === 168 ? days(7) : t('own.n_hours', {n});
  const limit = v => v == null ? t('own.no_limit') : size(v);
  const keepN = n => t('srv.keep_n', {n});
  const tzName = m => `UTC${m < 0 ? '−' : '+'}${Math.floor(Math.abs(m) / 60)}${m % 60 ? ':' + String(Math.abs(m % 60)).padStart(2, '0') : ''}`;
  const zoneOffset = zone => { const at = Math.floor(Date.now() / MIN) * MIN, p = Object.fromEntries(new Intl.DateTimeFormat('en-US', {timeZone: zone, hourCycle: 'h23', year: 'numeric', month: 'numeric', day: 'numeric', hour: 'numeric', minute: 'numeric'}).formatToParts(at).map(x => [x.type, +x.value])); return Math.round((Date.UTC(p.year, p.month - 1, p.day, p.hour, p.minute) - at) / MIN); };
  function zones() {
    const all = [['own.tz.madrid', 'Europe/Madrid'], ['own.tz.canary', 'Atlantic/Canary'], ['own.tz.mexico', 'America/Mexico_City']].map(([k, z]) => { const m = zoneOffset(z); return [m, `${t(k)} (${tzName(m)})`]; });
    all.push([0, 'UTC']);
    for (const m of [-new Date().getTimezoneOffset(), cfg().tz]) if (!all.some(x => x[0] === m)) all.push([m, tzName(m)]);
    return all;
  }
  const CHOICES = {
    per_person: [c => c.per_person, [null, 10 * GB, 50 * GB, 100 * GB, 500 * GB], limit, 'own.per_person'],
    file_max: [c => c.file_max, [100 * MB, 500 * MB, 2 * GB, 10 * GB, null], limit, 'own.file_max'],
    warn_at: [c => c.warn_at, [70, 80, 90], n => t('own.percent', {n}), 'own.warn_at'],
    history_days: [c => c.history_days, [7, 30, 180, 0], n => n ? days(n) : t('own.forever'), 'own.history'],
    log_days: [c => c.log_days, [30, 90, 365], n => n === 365 ? t('give.year') : days(n), 'own.server_log'],
    'backup.every': [c => c.backup.every, ['day', 'week'], v => t('own.every.' + v), 'own.when'],
    'backup.hour': [c => c.backup.hour, [0, 2, 4, 6, 13], h => h + ':00', 'own.hour'],
    'backup.keep': [c => c.backup.keep, [7, 14, 30], keepN, 'own.how_many'],
    'backup.check': [c => c.backup.check, ['week', 'month', 'never'], v => t('own.check.' + v), 'own.check_them'],
    invite_days: [c => c.invite_days, [1, 7, 14, 30], days, 'own.invites_expire'],
    'alerts.to': [c => o.to ?? c.alerts.to, ['none', 'mail', 'ntfy', 'webhook'], v => t('own.to.' + v), 'own.also'],
    session_hours: [c => c.session_hours, [1, 12, 168], hours, 'own.session'],
    lang: [c => c.lang, ['es', 'en'], v => (v === 'es' ? T_ES : T_EN)['lang.name'], 'own.mail_lang'],
    tz: [c => c.tz, null, m => zones().find(z => z[0] === m)?.[1] ?? tzName(m), 'own.tz'],
  };
  const options = k => { const [get, list] = CHOICES[k], v = get(cfg()); const all = list ? [...list] : zones().map(z => z[0]); if (!all.includes(v)) all.push(v); return all; };
  const sel = k => { const [get, , say, label] = CHOICES[k], text = say(get(cfg())); return select(text, 'oSel', 'sel-' + k.replace('.', '-'), `${t(label)}: ${text}`).replace('data-act="oSel"', `data-act="oSel" data-arg="${k}"`); };
  const patchOf = (k, v) => { const [a, b] = k.split('.'); return b ? {[a]: {[b]: v}} : {[a]: v}; };

  // ---------- space ----------
  function slider() {
    const x = d().disk, room = x.free + x.folio, step = room > 40 * GB ? 20 * GB : GB, max = Math.max(step, Math.floor(room / step) * step);
    const v = Math.min(o.slide ?? cfg().space_max, max), other = Math.max(0, x.total - room), pct = n => (100 * n / x.total).toFixed(2);
    return `<div class="row"><div class="row-h"><div class="row-t"><div class="row-title"><span>${T('own.space_max')}</span></div></div><span class="big" id="maxT">${esc(size(v))}</span></div>
      <input type="range" id="o-max" data-o="space" min="${step / GB}" max="${max / GB}" step="${step / GB}" data-v="${Math.round(v / GB)}" aria-label="${T('own.space_max')}" aria-valuetext="${esc(size(v))}">
      <div class="stack" aria-hidden="true"><i class="c2" data-w="${pct(other)}"></i><i class="c1 live" id="maxB" data-w="${pct(v)}"></i><i></i></div>
      <div class="legend l3"><div><span><i class="c2"></i>${T('own.other')}</span><b>${esc(size(other))}</b></div><div><span><i class="c1"></i>Folio</span><b id="maxL">${esc(size(v))}</b></div><div><span><i></i>${T('own.left')}</span><b id="maxF">${esc(size(Math.max(0, room - v)))}</b></div></div></div>`;
  }
  const perNote = () => { const c = cfg(); return c.per_person && c.per_person * d().seats > c.space_max ? t('own.per_over', {n: d().seats, size: size(c.space_max)}) : t('own.per_note'); };
  const rowPer = () => srow(t('own.per_person'), perNote(), sel('per_person'), {id: 'per'});
  const rowHistory = () => srow(t('own.history'), t('own.history_text'), sel('history_days'), {id: 'history'});

  // ---------- copies ----------
  const copiesWarn = () => !d().backup.folder ? callout('warn', 'triangle-alert', t('own.no_folder'), t(own() ? 'own.no_folder_text' : 'srv.unset'), '', 'w-folder')
    : d().backup.same_disk ? callout('warn', 'triangle-alert', t('own.same_disk'), t('own.same_disk_text'), '', 'w-same') : '';
  const lastCopy = () => d().backup.last ? t('own.last_copy', {when: stamp(d().backup.last)}) : t('home.backup_never');
  const rowOn = desc => srow(t('own.auto'), desc, sw('backup.on', t('own.auto'), cfg().backup.on), {id: 'bk-on'});
  const rowWhen = () => srow(t('own.when'), '', sel('backup.every') + sel('backup.hour'), {id: 'bk-when', cls: 'wide'});
  const rowKeep = () => srow(t('own.how_many'), d().backup.bytes ? t('own.copies_take', {size: size(d().backup.bytes)}) : '', sel('backup.keep'), {id: 'bk-keep'});

  // ---------- the first run ----------
  const steps = n => `<div class="steps" role="img" aria-label="${T('own.step', {n, of: STEPS.length})}">${STEPS.map((_, i) => `<i class="${i < n ? 'on' : ''}"></i>`).join('')}</div>`;
  const hd = (h, p, icon = '') => `<div class="hd">${icon}<h1 tabindex="-1">${esc(h)}</h1>${p ? `<p>${esc(p)}</p>` : ''}</div>`;
  const backBtn = () => lbtn(t('own.back'), 'oBack');
  const nextBtn = (dis, label = 'own.next', a = 'oNext') => lbtn(t(label), a, 'pri', {dis, busy: S.busy.has('next')});

  // A tunnel is one more way of «from anywhere»: `how` says which, and `cf` whether Folio does it in Cloudflare.
  const link_ = () => d().address.cloudflare || {};
  const addrDraft = () => o.addr ??= {way: cfg().way === 'tunnel' ? 'domain' : cfg().way, domain: cfg().domain || '', how: link_().by || (cfg().way === 'domain' ? 'self' : null), token: ''};
  const lookOf = () => o.look?.domain === addrDraft().domain.trim() ? o.look : null;
  const mine_ = () => !!link_().by && addrDraft().domain.trim() === cfg().domain;
  const cf = () => addrDraft().way === 'domain' && (!!lookOf()?.cloudflare || mine_());
  const canTunnel = () => { const l = lookOf(); return !l?.cloudflare || (l.program && l.shallow); };
  const how = () => !cf() ? 'self' : addrDraft().how === 'tunnel' && !canTunnel() ? 'direct' : addrDraft().how || (canTunnel() ? 'tunnel' : 'direct');
  const prepared = () => mine_() && how() === link_().by && !addrDraft().token;
  const wayOf = () => addrDraft().way === 'domain' && how() === 'tunnel' ? 'tunnel' : addrDraft().way;
  const addrOk = () => { const a = addrDraft(), c = o.check; if (a.way === 'home') return true; if (o.cfing) return false;
    if (cf() && how() !== 'self') { if (!prepared()) return false; if (!inWizard()) return true; if (c?.tunnel) return true; }
    else if (!inWizard() && a.way === cfg().way && a.domain === cfg().domain) return true; if (c?.wait) return true; /* the server asks again by itself */ return !!c && c !== 'run' && ![c.tunnel, c.name, c.reach, c.cert].includes(false); };
  function checks(c, way, how_ = '') {
    if (!c) return '';
    if (c === 'run') return line('go', 'loader-circle', t('own.checking'), way === 'proxy' ? '' : t('own.checking_long'));
    const one = (v, yes, no, sub) => v == null ? '' : v ? line('', 'circle-check', t(yes)) : line('bad', 'circle-alert', t(no), sub);
    return one(c.tunnel, 'own.cf.up', 'own.cf.not_up') + (c.tunnel && c.reach == null ? line('go', 'history', t('own.cf.soon')) : '') + one(c.name, 'own.name_ok', 'own.name_bad')
      + one(c.reach, 'own.reach_ok', 'own.reach_bad', t(way === 'proxy' ? 'own.reach_proxy' : 'own.reach_router', {ip: house()}))
      + (c.wait ? line('bad', 'circle-alert', t('own.cert_wait')) : one(c.cert, way === 'domain' ? 'own.cert_ready' : 'own.cert_ok', 'own.cert_bad'))
      + (c.reach === false && how_ === 'direct' ? line('go', 'route', t('own.cf.or_tunnel')) : '')
      + (!c.wait && c.tunnel == null && c.name == null && c.reach == null && c.cert == null ? line('go', 'circle-alert', t('own.not_checked')) : '');
  }
  // The name is on Cloudflare: Folio can do it all with a token.
  function cfPart() {
    const l = lookOf(), h = how(), run_ = o.cfing || o.check === 'run';
    const opt = (k, label, desc, no) => `<button type="button" class="opt ${h === k ? 'on' : ''}" data-act="oHow" data-arg="${k}" id="how-${k}" role="radio" aria-checked="${h === k}" tabindex="${h === k ? 0 : -1}"${no || o.cfing ? ' disabled' : ''}><span><b>${T(label)}</b><small>${T(no || desc)}</small></span><i class="rd"></i></button>`;
    const no = !l?.cloudflare ? '' : !l.program ? 'own.cf_no_program' : !l.shallow ? 'own.cf_deep' : '';
    return `<p class="note">${T('own.cf.found')}</p><div class="grp" role="radiogroup" aria-label="Cloudflare">${opt('tunnel', 'own.cf.tunnel', 'own.cf.tunnel_text', no)}${opt('direct', 'own.cf.direct', 'own.cf.direct_text')}${opt('self', 'own.cf.self', 'own.cf.self_text')}</div>`
      + (h === 'self' ? '' : `<div class="fl"><label class="lbl" for="o-cft">${T('own.cf.token')}</label><span class="field"><input id="o-cft" data-o="token" type="password" autocomplete="off" spellcheck="false"${link_().has_token ? ` placeholder="${T('own.cf.kept')}"` : ''}></span></div>
        ${l?.token_page ? `<a class="link" href="${esc(l.token_page)}" target="_blank" rel="noreferrer">${T('own.cf.get')}</a>` : ''}
        ${h === 'tunnel' ? `<p class="note">${T('own.cf.add')}</p>` : `<p class="note">${T('own.reach_router', {ip: house()})}</p>`}
        <div role="status">${o.cfing ? line('go', 'loader-circle', t('own.cf.going')) : o.cfErr ? line('bad', 'circle-alert', said(o.cfErr), o.cfErr.code === 'cf_said' ? o.cfErr.detail || '' : '') : prepared() ? checks(o.check, wayOf(), h) : ''}</div>
        <button type="button" class="btn" data-act="${prepared() ? 'oCheck' : 'oPrepare'}" id="cf-go"${run_ || (!prepared() && !addrDraft().token.trim() && !link_().has_token) ? ' disabled' : ''}>${T(!prepared() ? 'own.cf.go' : o.check && o.check !== 'run' ? 'own.check_again' : 'own.check_go')}</button>`);
  }
  // Asked when the name stops being typed.
  let looking = 0;
  async function look() {
    const name = addrDraft().domain.trim(), mine = o;
    if (!/^[^\s.]+(\.[^\s.]+)+$/.test(name) || lookOf()) return;
    let r = {}; try { r = await api('POST', '/own/cloudflare/look', {domain: name}); } catch { /* by hand, as always */ }
    if (mine === o && addrDraft().domain.trim() === name) { o.look = {...r, domain: name}; render(); }
  }
  function lookSoon(ms = 700) { clearTimeout(looking); looking = setTimeout(() => { if (S.route === 'setup' && S.arg === 'address' && d() && addrDraft().way === 'domain') look(); }, ms); }
  async function prepare(replace) {
    const a = addrDraft(), by = how(), mine = o, on = S.arg;
    o.cfing = true; o.cfErr = null; o.check = null; render();
    try {
      const r = await api('POST', '/own/cloudflare', {by, domain: a.domain.trim(), token: a.token.trim(), replace});
      if (mine !== o) return;
      if (r.there) { o.cfing = false; render(); return ask({icon: 'route', title: t('own.cf.there'), text: t('own.cf.there_text', {name: a.domain.trim(), to: r.there.content}), ok: t('own.cf.there_go'), run: async () => { setTimeout(() => prepare(true), 0); }}); }
      if (r.restarting) { await restarted(); if (!S.me.signed_in) return route(); S.route = 'setup'; S.arg = on; }
      await load(K()); a.token = ''; a.how = by; o.cfing = false; render(); ACT.oCheck();
    } catch (e) {
      if (mine !== o) return;
      o.cfing = false; if (e.code === 'conflict') e.code = 'copying'; if (e.code !== 'signed_out') o.cfErr = e; render();
    }
  }
  const cfWarn = () => { const k = link_().problem; return k ? callout('warn', 'triangle-alert', t('own.cf.title'), t(SAID[k] || 'err.internal'), link(t('own.change'), '#/setup/address'), 'b-cf') : ''; };
  function way(k, icon, label, desc, field) {
    const a = addrDraft(), on = a.way === k;
    const inner = field ? `<div class="sub2"><label class="fl"><span class="lbl">${T(field)}</span><span class="field"><input id="o-domain-${k}" data-o="domain" data-v="${esc(a.domain)}" spellcheck="false" autocapitalize="off" autocomplete="off"></span></label>${k === 'domain' && cf() ? cfPart() : ''}${k === 'domain' && how() !== 'self' ? '</div>' : `<div role="status">${on ? checks(o.check, k) : ''}</div><button type="button" class="btn" data-act="oCheck" id="chk-${k}"${!a.domain.trim() || o.check === 'run' ? ' disabled' : ''}>${T(o.check && o.check !== 'run' && on ? 'own.check_again' : 'own.check_go')}</button></div>`}` : '';
    return `<div><button type="button" class="opt ${on ? 'on' : ''}" data-act="oWay" data-arg="${k}" id="way-${k}" role="radio" aria-checked="${on}" tabindex="${on ? 0 : -1}">${ic(icon, 20)}<span><b>${T(label)}</b><small>${T(desc, {ip: house()})}</small></span><i class="rd"></i></button>${field ? fold(on, inner, 'f-' + k) : ''}</div>`;
  }
  // Resend is SMTP too, with everything but the key and the sender always the same (resend.com/docs/send-with-smtp).
  const RESEND = {host: 'smtp.resend.com', port: '587', user: 'resend'};
  const viaResend = () => mailDraft().host.trim().toLowerCase() === RESEND.host;
  const mailDraft = () => o.mail ??= {on: cfg().mail.on, host: cfg().mail.host, port: String(cfg().mail.port || 587), user: cfg().mail.user, from: cfg().mail.from, password: '', to: ''};
  const mailData = () => { const m = mailDraft(), out = {on: m.on, host: m.host.trim(), port: +m.port || 0, user: m.user.trim(), from: m.from.trim() || (mailOk(m.user.trim()) ? m.user.trim() : '')}; if (m.password) out.password = m.password; return out; };
  const mailDirty = () => !!mailDraft().password || Object.keys(changed(cfg().mail, mailData())).length > 0;
  const mailTo = () => mailDraft().to.trim() || [mailDraft().from, mailDraft().user].find(x => mailOk(x.trim()))?.trim() || '';
  function mailBy(i) {
    if (viaResend() === !!i) return;
    const c = cfg().mail, was = c.host === RESEND.host;
    Object.assign(mailDraft(), i ? RESEND : was ? {host: '', port: '587', user: ''} : {host: c.host, port: String(c.port || 587), user: c.user}, {password: ''});
    o.test = null; render();
  }
  // Another server's password is not Resend's key.
  const keyMissing = () => viaResend() && !mailDraft().password && !(cfg().mail.has_password && cfg().mail.host === RESEND.host);
  const mailFull = () => { const m = mailData(); return !keyMissing() && !!m.host && m.port > 0 && m.port < 65536 && mailOk(m.from); };
  function mailStep() {
    const m = mailDraft(), c = cfg().mail;
    const f = (k, label, more = '', type = '') => `<label class="fl"><span class="lbl">${T(label)}</span><span class="field"><input id="o-m-${k}" data-o="mail.${k}" data-v="${esc(m[k])}" ${type ? `type="${type}"` : ''} autocomplete="off" autocapitalize="off" spellcheck="false" ${more}></span></label>`;
    return `<div class="grp">${srow(t('own.send_mail'), '', `<button type="button" class="sw ${m.on ? 'on' : ''}" role="switch" aria-checked="${m.on}" aria-label="${T('own.send_mail')}" data-act="oMailOn" id="sw-mail"><i></i></button>`)}</div>`
      + fold(m.on, `<div class="sub2 flat">${seg('mailBy', [[t('own.mail.other')], ['Resend']], viaResend() ? 1 : 0)}
        ${viaResend() ? `<div class="two one">${f('password', 'own.resend_key', `placeholder="${c.has_password && c.host === RESEND.host ? T('own.kept') : 're_…'}"`, 'password')}</div>`
          : `<div class="two">${f('host', 'own.smtp_host', `placeholder="${T('own.smtp_sample')}"`)}${f('port', 'own.smtp_port', 'inputmode="numeric"')}</div>
        <div class="two">${f('user', 'own.smtp_user')}${f('password', 'own.password', c.has_password && c.host !== RESEND.host ? `placeholder="${T('own.kept')}"` : '', 'password')}</div>`}
        <div class="two">${f('from', 'own.smtp_from', `placeholder="${T('invite.sample')}"`)}${f('to', 'own.smtp_to', `placeholder="${esc(mailTo() || t('invite.sample'))}"`)}</div>
        ${viaResend() ? `<p class="note">${T('own.resend_from')}</p>` : ''}
        <div role="status">${o.test === 'run' ? line('go', 'loader-circle', t('srv.mail_going')) : o.test === 'ok' ? line('', 'circle-check', t('own.test_sent')) : o.test === 'bad' ? line('bad', 'circle-alert', t('srv.mail_failed'), o.detail) : ''}</div>
        <button type="button" class="btn" data-act="oTest" id="o-test"${!mailFull() || !mailOk(mailTo()) || o.test === 'run' ? ' disabled' : ''}>${T('own.test_go')}</button></div>`, 'f-mail');
  }

  const STEP = {
    pass() {
      const list = data('restorable')?.list || [];
      return hd(t('own.pass.title'), t('own.pass.text'), ic('leaf', 34))
        + `<label class="fl"><span class="lbl">${T('own.password')}</span><span class="field ${S.gateErr ? 'bad' : ''}"><input id="o-pw" data-o="pw" type="password" autocomplete="new-password" minlength="10" data-af></span></label>
          <p class="note">${T('own.pass.note')}</p>${gerr()}<div class="ft">${list.length ? lbtn(t('own.restore'), 'oRestore') + '<span class="gap"></span>' : '<span class="gap"></span>'}${own() ? lbtn(t('own.customize'), 'oPass', '', {dis: o.pw.length < 10}) + lbtn(t('own.recommended'), 'oPass', 'pri', {arg: 'rec', dis: o.pw.length < 10, busy: S.busy.has('gate')}) : lbtn(t('own.next'), 'oPass', 'pri', {dis: o.pw.length < 10, busy: S.busy.has('gate')})}</div>`
        + (list.length ? fold(o.restore, `<div class="grp">${list.map(c => `<button type="button" class="row" data-act="oUse" data-arg="${esc(c.id)}"><div class="row-h"><div class="row-t"><div class="row-title"><span>${esc(stamp(c.at))}</span></div><div class="row-d">${esc(size(c.bytes))} · ${T(c.checked ? 'own.checked' : 'own.unchecked')}</div></div>${ic('chevron-right', 16)}</div></button>`).join('')}</div><p class="note pad">${T('own.restore_note')}</p>`, 'f-restore') : '');
    },
    who() {
      const l = data('license'), pick = o.who ?? (l && l.state !== 'family' ? 'company' : l?.asking ? 'company' : null), good = l?.state === 'good';
      const opt = (k, icon, desc) => `<button type="button" class="opt ${pick === k ? 'on' : ''}" data-act="oWho" data-arg="${k}" id="who-${k}" role="radio" aria-checked="${pick === k}" tabindex="${pick === k || (!pick && k === 'family') ? 0 : -1}">${ic(icon, 20)}<span><b>${T('own.who.' + k)}</b><small>${esc(desc)}</small></span><i class="rd"></i></button>`;
      return hd(t('own.title.who'), t('own.who.text'), ic('leaf', 34))
        + `<div class="grp" role="radiogroup" aria-label="${T('own.title.who')}">${opt('family', 'house', t('own.who.family_text', {n: l?.family_seats ?? 6}))}<div>${opt('company', 'users', t('own.who.company_text'))}${fold(pick === 'company', `<div class="sub2">${l ? activation(l) : ''}</div>`, 'f-who')}</div></div>`
        + `<div class="ft"><span></span>${nextBtn(!pick || !l, pick === 'company' && !good ? 'own.later' : 'own.next')}</div>`;
    },
    address() {
      return hd(t('own.addr.title'), t('own.addr.text'))
        + `<div class="grp" role="radiogroup" aria-label="${T('own.addr.title')}">${way('home', 'house', 'own.way.home', 'own.way.home_text')}${way('domain', 'globe', 'own.way.domain', 'own.way.domain_text', 'own.domain')}${way('proxy', 'route', 'own.way.proxy', 'own.way.proxy_text', 'own.public')}</div>`
        + `<div class="ft">${backBtn()}${nextBtn(!addrOk())}</div>`;
    },
    space: () => hd(t('own.space.title'), t('own.space.text', {size: size(d().disk.free)})) + `<div class="grp">${slider()}${own() ? rowPer() + rowHistory() : ''}</div>` + foot(),
    backup: () => hd(t('own.copies.title'), t('own.copies.text')) + copiesWarn()
      + `<div class="grp">${rowOn('')}${cfg().backup.on ? rowWhen() + rowKeep() : ''}</div>` + foot(),
    mail() {
      const m = mailDraft();
      return hd(t('own.mail.title'), t('own.mail.text')) + mailStep() + `<div class="ft">${backBtn()}${nextBtn(m.on && (!mailFull() || (mailDirty() && o.test !== 'ok')))}</div>`;
    },
    done() {
      const x = d().address, home = cfg().way === 'home';
      return hd(t('do.done'), t('own.done.text'))
        + `<div class="codebox"><span id="o-connect">${esc(short(x.url))}</span><button type="button" class="btn" data-act="oCopy" data-arg="${esc(short(x.url))}">${T('own.copy')}</button></div>`
        + (home ? `<div class="codebox"><span id="o-print">${esc(x.fingerprint)}</span></div><p class="note">${T('own.done.hash')}</p>` : '')
        + callout('warn', 'triangle-alert', t('own.key.keep'), t('own.key.text'), btn(t(o.key ? 'own.downloaded' : 'own.download'), 'oKey', {id: 'o-key', busy: S.busy.has('key')}))
        + `<div class="ft">${backBtn()}${nextBtn(false, 'own.done.go', 'oFinish')}</div>`;
    },
  };
  const foot = () => `<div class="ft">${backBtn()}<span class="gap"></span><button type="button" class="btn lg rec" data-act="oRecommended">${T('own.recommended')}</button>${nextBtn(false)}</div>`;

  V.setup = () => {
    const k = S.arg, n = STEPS.indexOf(k) + 1;
    const body = k === 'pass' ? STEP.pass() : d() ? STEP[k]() : S.d.own?.st === 'error' ? failed() : skeleton(3);
    return `<div class="wz">${steps(n)}${body}</div>`;
  };
  V.restart = () => '';
  const restartView = () => `<div class="gate-in center" role="status">${ic('loader-circle', 24, 'spin')}<p>${T('own.restarting')}</p>${o.stuck ? `<p class="note">${T('own.stuck')}</p>` : ''}</div>`;

  // The code is in the server's log, which only its owner sees: no terminal.
  const lost = () => S.me.service ? gate(t('own.lost.title'), tn('own.lost.text'), `<div class="codebox"><span>${esc(S.me.service)}</span></div>${btn(t('own.back'), 'oFound', {v: "lg"})}`) : gate(t('own.lost.title'), t('own.lost.text'), `<label class="field code ${S.gateErr ? 'bad' : ''}"><span class="sr">${T('own.lost.code')}</span><input id="o-code" data-o="code" maxlength="9" placeholder="····-····" autocomplete="one-time-code" autocapitalize="characters" spellcheck="false" data-af></label><label class="fl"><span class="lbl">${T('own.pw.new')}</span><span class="field"><input id="o-pw" data-o="pw" type="password" autocomplete="new-password" minlength="10"></span></label><p class="note">${T('own.pw.min')}</p>${gerr()}${btn(t('own.change'), 'oLostGo', {v: 'pri lg', dis: o.code.length < 8 || o.pw.length < 10, busy: S.busy.has('gate')})}<button type="button" class="link" data-act="oLost">${T('first.again')}</button><button type="button" class="link" data-act="oFound">${T('own.back')}</button>`);
  const login = () => o.lost ? lost() : gate('Folio Cloud', t('login.sub'), `<label class="fl"><span class="lbl">${T('own.password')}</span><span class="field ${S.gateErr ? 'bad' : ''}"><input id="o-pw" data-o="pw" type="password" autocomplete="current-password" data-af></span></label>${gerr()}${btn(t(S.busy.has('gate') ? 'login.busy' : 'own.login'), 'oLogin', {v: 'pri lg', dis: !o.pw, busy: S.busy.has('gate')})}<button type="button" class="link" data-act="oLost">${T('own.lost')}</button>`);

  // ---------- summary ----------
  const keyWarn = () => !pw() || !d() || d().key_saved ? '' : callout('warn', 'key-round', t('own.key.keep'), t('own.key.text'), btn(t('own.download'), 'oKey', {id: 'o-key', busy: S.busy.has('key')}), 'b-key');
  // How Folio finds this server: what is always the same is not said.
  const short = u => u.replace(/:23650$/, '');
  function connectCard() {
    const x = d().address, v = d().version, news = v.latest && v.latest !== v.current;
    return sec(t('own.connect'), grp([
      srow(t('own.set.net'), short(x.url), btn(t('own.copy'), 'oCopy', {arg: short(x.url), al: t('own.copy_connect')}), {id: 'c-addr'}),
      ...(x.fingerprint ? [srow(t('own.code'), t('own.code_text'), `<code class="code-v">${esc(x.fingerprint)}</code>`, {id: 'c-code'})] : []),
      srow(t('home.version'), news ? t('own.ver_new', {version: v.latest}) : v.checked ? t('own.ver_ok') : '', val(v.current), {id: 'c-ver', href: '#/settings/ver'})])) + `<p class="note">${T('own.connect_how')}</p>`;
  }
  // Without mail, the codes that are waiting: whoever runs the server passes them on.
  function byHand() {
    const codes = data('codes')?.codes || [];
    return codes.length ? sec(t('own.codes'), grp(codes.map(k => srow(k.email, t('own.code_until', {time: time(k.until)}), `<code class="code-v">${esc(k.code)}</code>` + btn(t('own.copy'), 'oCopy', {v: 'sm', arg: k.code, al: t('own.copy_code', {email: k.email})}), {id: 'code-' + k.email})))) : '';
  }
  function home() {
    const x = d(), ov = data('overview'), A = data('accounts'), I = data('invites');
    if (!x || !ov) return top_(t('nav.home')) + (S.d.own?.st === 'error' || S.d.overview?.st === 'error' ? failed() : skeleton(4) + skeleton(2));
    const n = ov.problems.length + (link_().problem ? 1 : 0) + (data('license')?.state === 'stopped' || data('license')?.days_left != null ? 1 : 0), has = k => ov.problems.includes(k), c = x.settings, pending = (I?.invites || []).filter(i => i.state !== 'accepted');
    // A company may be as many as it wants.
    const left = x.seats == null ? 1 : Math.max(0, x.seats - x.people);
    const people = !A ? (S.d.accounts?.st === 'error' ? failed() : skeleton(3)) : grp([
      ...A.accounts.map(a => { const of = c.per_person != null || a.own_limit;
        return srow(a.email, t('n.devices', {n: a.devices}), val(of ? t('size.of', {a: size(a.used), b: size(a.limit)}) : size(a.used)), {href: '#/account/' + encodeURIComponent(a.id), id: a.id, badgeH: badge(a)}); }),
      srow(x.seats == null ? t('invite.do') : left ? t('own.seats', {n: left}) : t('own.full'), '', btn(t('invite.do'), 'invite', {dis: !left, icon: 'user-plus'}), {id: 'seats'})]);
    const invites = pending.length ? sec(t('own.pending'), grp(pending.map(i => {
      const [label, tone] = !c.mail.on && i.state !== 'expired' ? ['own.waiting', ''] : INV[i.state];
      return srow(i.email, ago(i.at), (c.mail.on ? btn(t('inv.resend'), 'resend', {v: 'sm', arg: i.id, icon: 'send', hidem: 1, al: t('inv.resend_to', {email: i.email}), busy: S.busy.has('resend' + i.id)}) : '')
        + `<button type="button" class="ib" data-act="uninvite" data-arg="${esc(i.id)}" aria-label="${T('inv.remove_of', {email: i.email})}" title="${T('inv.remove')}">${ic('x')}</button>`, {id: i.id, badgeH: chip(t(label), tone), cls: S.fresh.has(i.email) ? 'born' : ''}); }))) : '';
    const last = !c.backup.on ? t('own.off') : x.backup.last ? stamp(x.backup.last) : t('home.backup_none');
    return `<header class="top"><div class="tt"><div class="status ${n ? 'warn' : ''}">${ic(n ? 'triangle-alert' : 'circle-check', 30)}<h1 tabindex="-1">${n ? T('home.problems', {n}) : T('home.ok')}</h1></div></div></header>` + licWarn()
      + (has('disk') ? callout('warn', 'hard-drive', t('home.disk_title'), t('home.disk_text'), link(t('home.disk_see'), '#/settings/space'), 'b-disk') : '')
      + (has('backup') ? backupCallout(ov.backup) : '')
      + (has('mail') ? callout('warn', 'mail', t('home.mail_title'), t('inv.mail_text'), link(t('inv.mail_see'), '#/settings/mail'), 'b-mail') : '')
      + pagesWarn() + cfWarn() + keyWarn() + connectCard() + sec(t('home.people'), people) + invites + byHand()
      + sec(t('nav.server'), grp([
        row(t('own.space.title'), '', val(t('size.of', {a: size(x.disk.folio), b: size(c.space_max)})), {href: '#/settings/space', belowH: bar(x.disk.folio / c.space_max, x.disk.folio / c.space_max >= c.warn_at / 100 ? 'warn' : '')}),
        row(t('home.backup'), '', val(last), {href: '#/settings/backup'}),
        row(t('nav.pages'), '', '', {href: '#/pages'})]));
  }
  async function invited(done, r) {
    await Promise.all([load('accounts'), load('codes'), load('own')]);
    if (S.route !== 'home') go('home');
    if (r.bad.length) toast(t('invite.bad', {n: r.bad.length}), {bad: 1});
    const n = done.length;
    if (n) toast(cfg().mail.on ? (n === 1 ? t('invite.sent_one', {email: done[0]}) : t('invite.sent', {n})) : t('own.added', {n}));
    else if (!r.bad.length) toast(t('invite.none'));
  }

  // ---------- the licence of a company ----------
  const hold = (k, v) => { const e = S.d[k] ??= {seq: 0}; e.seq++; e.v = v; e.st = 'ok'; render(); };
  const site = (l, path) => l.asking?.site ? `${l.asking.site}/${S.lang}/folio/${path}` : '';
  // Asking for it: what to type on the website, and waiting for it.
  function activation(l) {
    if (l.state === 'good') return line('', 'circle-check', t('own.lic.done'));
    if (!l.ready) return line('go', 'circle-alert', t('own.lic.not_ready'));
    const go_ = btn(t(o.asked ? 'own.lic.again' : 'own.lic.activate'), 'oActivate', {v: 'pri', id: 'o-act', busy: S.busy.has('activate')});
    if (!l.asking) return `<p class="note">${T('own.lic.with')}</p>${o.asked && !S.busy.has('activate') ? line('bad', 'circle-alert', t('own.lic.expired')) : ''}<div class="acts">${go_}</div>`;
    const url = site(l, 'activar');
    return `<p class="note">${url ? T('own.lic.go_to', {url: url.replace(/^https?:\/\//, '')}) : T('own.lic.type')}</p><div class="codebox"><span class="bigcode" id="o-lic">${esc(l.asking.code)}</span>${btn(t('own.copy'), 'oCopy', {arg: l.asking.code})}</div>
      <div role="status">${line('go', 'loader-circle', t('own.lic.waiting'))}</div>${url ? `<a class="link" href="${esc(url)}" target="_blank" rel="noreferrer">${T('own.lic.open')}</a>` : ''}<p class="note">${T('own.lic.taken')}</p>`;
  }
  const licWarn = () => { const l = data('license'), see = link(t('own.lic.see'), '#/settings/lic');
    return l?.state === 'stopped' ? callout('dang', 'circle-alert', t('own.lic.stopped'), t('own.lic.why.' + l.why) + ' ' + t('own.lic.kept'), S.route === 'home' ? see : '', 'b-lic')
      : l?.days_left != null ? callout('warn', 'triangle-alert', t('own.lic.quiet', {n: l.days_left}), t('own.lic.quiet_text'), S.route === 'home' ? see : '', 'b-lic') : ''; };
  function licence(l) {
    const x = l.license, max = x?.max_editors, asking = askRow(l, 'own.lic.activate_it');
    if (l.state === 'family') return block('', [srow(t('own.who.family'), t('own.who.family_text', {n: l.family_seats}), chip(t('lic.active'), 'acc'), {icon: 'house'})]) + sec(t('own.who.company'), asking);
    if (l.state === 'stopped') return licWarn() + sec(t('own.set.lic'), asking) + block('', [...(l.why === 'alone' ? [srow(t('own.lic.look'), '', btn(t('own.check_go'), 'oLicCheck', {busy: S.busy.has('licCheck')}))] : []),
      srow(t('own.copy_now'), lastCopy(), link(t('own.set.backup'), '#/settings/backup')), ...(l.why === 'alone' ? [] : [srow(t('own.lic.back'), t('own.who.family_text', {n: l.family_seats}), btn(t('own.back'), 'oLicFamily', {busy: S.busy.has('licFamily')}))])]);
    const left = max ? Math.max(0, max - l.editors) : null, why = a => a.suspended ? t('own.lic.suspended') : a.leaving ? t('own.lic.leaving') : a.writes ? t('own.lic.writes', {n: a.writes}) : t('own.lic.only_reads');
    return licWarn() + (left === 0 ? callout('warn', 'users', t('own.lic.full'), t('own.lic.full_text'), '', 'b-full') : '')
      + sec(t('own.lic.editors'), grp([srow(max ? t('own.lic.of', {n: l.editors, max}) : t('own.lic.n', {n: l.editors}), t('own.lic.reads'), val(max ? t('own.lic.left', {n: left}) : t('own.no_limit')), {icon: 'users', id: 'lic-n', belowH: max ? bar(l.editors / max, left ? '' : 'warn') : ''}),
        ...l.who.map(a => srow(a.email, why(a), '', {id: 'w-' + a.id, href: '#/account/' + encodeURIComponent(a.id)}))]))
      + sec(t('own.set.lic'), grp([srow(max ? t('plan.up_to', {n: max}) : t('plan.any_editors'), t('own.lic.once'), '', {icon: 'shield-check'}), srow(t('own.lic.version'), '', val(`Folio Cloud ${x.major}.x`), {icon: 'server'}),
        srow(t('own.lic.check'), x.fixed ? t('own.lic.fixed') : t('own.lic.watched', {date: date(x.watched_until_ms)}), x.fixed ? chip(t('lic.fixed'), 'acc') : btn(t('own.lic.look'), 'oLicCheck', {busy: S.busy.has('licCheck')}), {icon: 'refresh-cw'}),
        srow(t('own.lic.move'), t('own.lic.move_text'), btn(t('own.lic.move_do'), 'oLicMove'), {icon: 'hard-drive'})]))
      + (max ? sec(t('own.lic.grow'), askRow({...l, state: 'family'}, 'own.lic.bigger')) : '');
  }
  // A bigger one is put in the same way, and the one there was is free for another server.
  const askRow = (l, title) => l.asking || !l.ready || (o.asked && !S.busy.has('activate')) ? `<div class="grp"><div class="row"><div class="sub2 flat">${activation(l)}</div></div></div>` : grp([srow(t(title), t('own.lic.with'), btn(t('own.lic.activate'), 'oActivate', {busy: S.busy.has('activate')}))]);
  // While a code waits to be typed.
  let waiting = 0;
  function waitLicence() {
    clearTimeout(waiting);
    if (!data('license')?.asking || !(S.arg === 'who' || S.arg === 'lic')) return;
    const was = JSON.stringify([data('license').state, data('license').license]);
    waiting = setTimeout(async () => { await load('license'); const l = data('license'); if (l?.state === 'good' && JSON.stringify([l.state, l.license]) !== was) { toast(t('own.lic.done')); load('own'); } else waitLicence(); }, 3000);
  }

  // ---------- settings ----------
  const SUMMARY = {
    lic: () => { const l = data('license'); return !l ? '' : t(l.state === 'good' ? 'lic.active' : l.state === 'stopped' ? 'own.lic.stopped' : 'own.who.family'); },
    space: c => !own() ? limit(c.space_max) : t('own.sum.space', {max: size(c.space_max), per: c.per_person == null ? t('own.no_limit') : t('own.sum.per', {size: size(c.per_person)})}),
    keep: c => c.history_days ? t('own.sum.history', {days: days(c.history_days)}) : t('own.sum.history_all'),
    backup: c => c.backup.on ? `${CHOICES['backup.every'][2](c.backup.every)}, ${c.backup.hour}:00` : t('own.off'),
    people: c => own() ? t('own.sum.invite') : days(c.invite_days),
    net: () => d().address.url,
    mail: c => c.mail.on ? (own() ? t('own.on') : c.mail.host) : d().mail_given || t(own() ? 'own.mail_off_v' : 'home.backup_unset_v'),
    alerts: c => t('own.sum.alerts', {n: ALERTS().filter(k => c.alerts[k]).length}),
    safe: c => t('own.sum.session', {time: hours(c.session_hours)}),
    ver: () => d().version.current,
    gen: c => own() ? c.name : '',
  };
  // Folio's panel is only opened with a passkey: there are no wrong passwords to tell of.
  const ALERTS = () => ['disk', 'backup', 'version', ...(pw() ? ['login'] : [])];
  const rowTz = () => srow(t('own.tz'), t('own.tz_text'), sel('tz'));
  const rowCap = () => srow(t('own.cap'), t('own.cap_text'), sw('cap', t('own.cap'), cfg().space_max != null), {id: 'cap'});
  const block = (title, rows) => title ? sec(title, grp(rows)) : grp(rows);
  const PAGE = {
    space: () => block('', own() ? [slider()] : [rowCap(), ...(cfg().space_max == null ? [] : [slider()])]) + block(t('own.limits'), [...(own() ? [rowPer()] : [srow(t('own.per_person'), t('own.per_plan'), link(t('nav.plans'), '#/plans'))]), srow(t('own.file_max'), '', sel('file_max')), srow(t('own.warn_at'), '', sel('warn_at'))]) + `<p class="note">${T('own.space_note')}</p>`,
    lic: () => data('license') ? licence(data('license')) : S.d.license?.st === 'error' ? failed() : skeleton(3),
    keep: () => block('', [rowHistory(), srow(t('own.books'), t('own.books_text'), sw('books', t('own.books'), cfg().books)), srow(t('own.server_log'), '', sel('log_days'))]),
    backup() {
      const x = d(), busy = running() || S.busy.has('backup');
      return copiesWarn() + block('', [rowOn(lastCopy()), rowWhen(), ...(own() ? [] : [rowTz()]), rowKeep(), srow(t('own.check_them'), t('own.check_text'), sel('backup.check'))])
        + block('', [srow(t('own.copy_now'), '', btn(t(busy ? 'srv.going' : 'own.make_copy'), 'backup', {busy, dis: !x.backup.folder}), {belowH: running() ? bar(data('server')?.backup.progress || 0) : ''}),
          srow(t('own.key'), t('own.key_text'), btn(t('own.download'), 'oKey', {busy: S.busy.has('key')}))]);
    },
    people: () => block('', [srow(t('own.invites_expire'), '', sel('invite_days'))]),
    net() {
      const x = d().address, c = cfg(), left = x.cert_until ? Math.max(0, Math.ceil((x.cert_until - Date.now()) / DAY)) : null;
      const rows = [srow(t('own.set.net'), x.url, btn(t('own.change'), 'oGo', {arg: 'setup/address', al: t('own.change_address')}))];
      if (c.way !== 'home') rows.push(srow(t('own.connection'), '', btn(t('own.check_go'), 'oConn', {busy: o.conn === 'run', id: 'o-conn'}), {belowH: o.conn ? `<div class="lines" role="status">${checks(o.conn, c.way)}</div>` : ''}));
      if (x.cloudflare?.by) rows.push(srow('Cloudflare', t('own.cf.' + x.cloudflare.by) + (x.cloudflare.ip ? ' · ' + x.cloudflare.ip : ''), ''));
      if (c.way === 'home') rows.push(srow(t('own.code'), x.fingerprint, btn(t('own.copy'), 'oCopy', {arg: x.fingerprint, al: t('own.copy_code_of')})));
      if (c.way === 'domain') rows.push(srow(t('own.cert'), left == null ? t('own.cert_auto') : t('own.cert_left', {n: left}), ''));
      rows.push(srow(t('own.connect_whole'), x.connect, btn(t('own.copy'), 'oCopy', {arg: x.connect, al: t('own.copy_connect')})));
      const rest = x.cloudflare?.left || [];
      return cfWarn() + (rest.length ? callout('warn', 'triangle-alert', t('own.cf.left', {names: rest.join(', ')}), t('own.cf.left_text'), btn(t('own.cf.left_go'), 'oCfLeft', {busy: S.busy.has('cfLeft')}), 'b-left') : '') + block('', rows) + `<p class="note">${esc(tn('own.ports'))}</p>`;
    },
    mail() {
      const m = cfg().mail;
      if (!own()) return mailStep() + (!mailDraft().on ? `<p class="note">${d().mail_given ? T('own.mail_given', {host: d().mail_given}) : T('own.mail_needed')}</p>` : '')
        + `<div class="acts">${btn(t('do.save'), 'oMailSave', {v: 'pri', id: 'o-ms', busy: S.busy.has('mailSave'), dis: !mailDirty() || (mailDraft().on && !mailFull())})}</div>`;
      return block('', [srow(t('own.send_mail'), m.on ? t('own.mail_via', {from: m.from || m.user, host: m.host}) : t('own.mail_off'), sw('mail.on', t('own.send_mail'), m.on))])
        + (m.on ? block('', [srow(t('own.mail_account'), `${m.host}:${m.port}`, btn(t('own.change'), 'oGo', {arg: 'setup/mail', al: t('own.change_mail')})), srow(t('own.test'), '', btn(t('own.test_go'), 'oTestSaved', {busy: S.busy.has('test')}))]) : '');
    },
    alerts() {
      const a = cfg().alerts, to = o.to ?? a.to, hook = to === 'ntfy' || to === 'webhook';
      const s = (k, label) => srow(t(label), '', sw('alerts.' + k, t(label), a[k]));
      return block(t('own.tell_me'), [s('disk', 'own.al.disk'), s('backup', 'own.al.backup'), s('version', 'own.al.version'), ...(pw() ? [s('login', 'own.al.login')] : [])])
        + block(t('own.where'), [srow(t('own.also'), to !== 'mail' ? '' : !pw() ? S.me.email || '' : cfg().mail.on ? t('own.mail_goes', {from: cfg().mail.from}) : t('own.mail_is_off'), sel('alerts.to')),
          ...(hook ? [`<div class="row" data-row="hook"><label class="fl"><span class="lbl">${T('own.url')}</span><span class="field"><input id="o-url" data-o="url" data-v="${esc(a.url || '')}" autocomplete="off" autocapitalize="off" spellcheck="false" placeholder="${T(to === 'ntfy' ? 'own.url_ntfy' : 'own.url_hook')}"></span></label></div>`] : [])]);
    },
    safe() {
      const more = Math.max(0, d().sessions - 1);
      return block('', [...(pw() ? [srow(t('own.admin_password'), '', btn(t('own.change'), 'oPassword', {id: 'o-pwc', al: t('own.pw.title')}))] : []), srow(t('own.session'), t('own.session_text'), sel('session_hours')),
        srow(t('own.sessions'), more ? t('own.sessions_more', {n: more}) : t('own.sessions_one'), btn(t('own.close_others'), 'oOthers', {dis: !more, busy: S.busy.has('others')}))]);
    },
    ver() {
      const v = d().version, get = v.state === 'new' ? `<a class="btn pri" href="https://github.com/Minealex2001/Folio-Phoenix/releases" target="_blank" rel="noopener noreferrer">${ic('external-link')}<span>${T('own.download')}</span></a>` : '';
      return block('', [srow(`Folio Cloud ${v.current}`, verSaid(v), get + btn(t('own.look'), 'oVersion', {busy: S.busy.has('version'), al: t('own.versions')})), srow(t('own.versions'), t('own.versions_text'), sw('versions', t('own.versions'), cfg().versions))]) + `<p class="note">${esc(tn('own.update_note'))}</p>`;
    },
    gen: () => block('', !own() ? [srow(t('own.panel_log'), '', sel('log_days'))] : [srow(t('own.name'), t('own.name_text'), `<span class="field name"><input id="o-name" data-o="name" data-v="${esc(cfg().name)}" maxlength="40" aria-label="${T('own.name')}" autocomplete="off"></span>`), srow(t('own.mail_lang'), '', sel('lang')), rowTz()])
      + block('', [srow(t('own.diag'), t('own.diag_text'), btn(t('own.download'), 'oDiag', {busy: S.busy.has('diag'), al: t('own.diag_get')})), ...(own() ? [row(t('nav.log'), '', '', {href: '#/log'})] : [])]),
  };
  const back = () => `<a class="back" href="#/${settings()}">${ic('chevron-left')}${T(own() ? 'nav.settings' : 'nav.server')}</a>`;
  const list = () => (own() ? PAGES : folioPages()).map(g => `<div class="grp seclist">${g.map(([p, icon]) => row(t('own.set.' + p), '', val(SUMMARY[p](cfg())), {href: `#/${settings()}/${p}`, icon, id: p})).join('')}</div>`).join('');
  V.settings = () => {
    const k = S.arg, head_ = k ? back() + top_(t('own.set.' + k)) : top_(t('nav.settings'));
    if (!d()) return head_ + (S.d.own?.st === 'error' ? failed() : skeleton(3) + skeleton(3));
    if (k) return head_ + PAGE[k]();
    return head_ + list();
  };

  // ---------- after painting ----------
  function after(how) {
    const v = $('#view');
    if (S.restarting) { v.innerHTML = restartView(); $('#app').classList.add('out'); $('#app').classList.remove('wiz'); return; }
    // Values are set here and not in the HTML: what was typed stays, what went back shows.
    $$('input[data-v]', v).forEach(i => { if (i !== document.activeElement && i.value !== i.dataset.v) i.value = i.dataset.v; });
    const pw = $('#o-pw', v); if (pw && pw.value !== o.pw) pw.value = o.pw;
    const secret = $('#o-m-password', v); if (secret && o.mail && secret.value !== o.mail.password) secret.value = o.mail.password;
    paintRange(); waitLicence();
    if (how === 'enter' && S.route === 'setup') {
      const on = $$('.steps i.on', v), last = on.at(-1);
      if (last && on.length > stepShown) { last.classList.remove('on'); void last.offsetWidth; last.classList.add('on'); }
      stepShown = on.length;
    }
    if (how === 'enter' && S.route === 'setup' && S.arg === 'address') lookSoon(0);
    const token = $('#o-cft', v); if (token && o.addr && token.value !== o.addr.token) token.value = o.addr.token;
    if (own() && d()) { name = cfg().name; url = d().address.url; }
    if (name && S.me.signed_in) { $('#brand b').textContent = name; $('#host').textContent = url; who($('#me')); }
  }
  function paintRange() { const r = $('#o-max'); if (r) r.style.setProperty('--p', `${100 * (r.value - r.min) / (r.max - r.min || 1)}%`); }
  function who(me) {
    const label = t('own.admin'); me.setAttribute('aria-label', label);
    morph(me, `<span class="avatar">${ic('user', 14)}</span><span>${esc(label)}</span>${ic('chevron-up', 14)}`);
  }

  // ---------- actions ----------
  const stepTo = k => { location.hash = '#/setup/' + k; };
  const after_ = () => inWizard() ? stepTo(STEPS[STEPS.indexOf(S.arg) + 1]) : go(settings() + '/' + (S.arg === 'address' ? 'net' : 'mail'));
  // Saves what the step leaves, waits if the server starts again, and goes on.
  async function leave(patch) {
    const on = S.arg;
    patch = changed(cfg(), patch);
    if (Object.keys(patch).length) {
      const again = await put(patch);
      if (again) { await restarted(); if (!S.me.signed_in) return route(); S.route = 'setup'; S.arg = on; }
      if (!inWizard()) saved();
    }
    after_();
  }
  // What suits almost everybody, in one go.
  async function recommend() {
    const x = d().disk, patch = structuredClone(RECOMMENDED);
    // On Folio's server, the plans say it.
    if (!own()) { delete patch.per_person; delete patch.history_days; }
    // As the server does at the first start: half of what is free, up to 500 GB.
    patch.space_max = Math.min(500 * GB, Math.max(GB, Math.floor(x.free / 2 / (x.free < 20 * GB ? GB : 10 * GB)) * (x.free < 20 * GB ? GB : 10 * GB)));
    if (!d().backup.folder) delete patch.backup;
    const c = changed(cfg(), patch);
    if (Object.keys(c).length) { const again = await put(c); if (again) await restarted(); }
  }
  const testMail = (mail, to) => api('POST', A() + '/mail-test', {mail, to});
  Object.assign(ACT, {
    oGo: a => { location.hash = '#/' + a; },
    oCopy: text => copy(text),
    oBack: () => inWizard() ? stepTo(STEPS[STEPS.indexOf(S.arg) - 1]) : go(settings() + '/' + (S.arg === 'address' ? 'net' : 'mail')),
    oRestore() { o.restore = !o.restore; render(); },
    oPass: how => pass(async () => {
      await send('POST', '/own/password', {password: o.pw}); o.pw = '';
      await state();
      // The browser says the language and the time zone.
      try { const x = await api('GET', '/own'); (S.d.own ??= {seq: 0}).v = x; await put(changed(x.settings, {lang: S.lang, tz: -new Date().getTimezoneOffset()})); } catch { /* they can be set in Settings */ }
      quick = how === 'rec';
      S.busy.delete('gate'); history.replaceState(null, '', S.me.ready ? '#/home' : '#/setup/who'); route();
    }, 'err.confirm'),
    oLogin: () => pass(async () => { await send('POST', '/own/login', {password: o.pw}); o.pw = ''; await state(); S.busy.delete('gate'); history.replaceState(null, '', S.after && !S.after.includes('login') ? S.after : '#/home'); S.after = ''; route(); }, 'err.confirm'),
    oLost: () => S.me.service ? (o.lost = true, S.gateErr = '', render('enter')) : pass(async () => {
      await send('POST', '/own/forgot'); const again = o.lost; S.busy.delete('gate'); o.lost = true; o.pw = o.code = ''; render(again ? '' : 'enter'); $('#o-code').focus(); if (again) toast(t('first.asked'));
    }, 'err.confirm'),
    oFound() { o.lost = false; o.pw = o.code = ''; S.gateErr = ''; render('enter'); $('#o-pw').focus(); },
    oLostGo: () => pass(async () => { await send('POST', '/own/forgot/finish', {code: o.code, password: o.pw}); o.pw = o.code = ''; await state(); S.busy.delete('gate'); history.replaceState(null, '', '#/home'); S.after = ''; route(); toast(t('own.pw.done')); }, 'err.confirm'),
    oUse(id) {
      const c = data('restorable').list.find(x => x.id === id);
      ask({icon: 'download', title: t('own.restore_title', {when: stamp(c.at)}), text: t('own.restore_text'), ok: t('own.restore_go'), run: async () => {
        try { await send('POST', '/own/restore', {id}); } catch (e) { if (e.code !== 'need_key') throw e; setTimeout(() => keyDialog(id), 0); return; }
        setTimeout(wake, 0);
      }});
    },
    oWay(k) { const a = addrDraft(); if (a.way === k) return; a.way = k; o.check = null; render(); $('#way-' + k)?.focus(); if (k === 'domain') lookSoon(0); },
    oHow(k) { const a = addrDraft(); if (how() === k) return; a.how = k; o.check = null; o.cfErr = null; render(); $('#how-' + k)?.focus(); },
    oPrepare: () => prepare(false),
    oCfLeft: () => run('cfLeft', async () => { await api('DELETE', '/own/cloudflare/left'); await load(K()); }),
    oCheck: async () => {
      const a = addrDraft(), mine = o;
      o.check = 'run'; render();
      if (a.way === 'domain' && !lookOf()) { await look(); if (mine !== o) return; if (how() !== 'self' && !prepared()) { o.check = null; return render(); } }
      const ask_ = {way: wayOf(), domain: a.domain.trim()};
      let r = null; try { r = await api('POST', '/own/check-address', ask_); } catch (e) { if (e.code !== 'signed_out') toast(said(e), {bad: 1}); }
      if (mine !== o || wayOf() !== ask_.way || a.domain.trim() !== ask_.domain) return;
      o.check = r; render();
    },
    oConn: async () => {
      if (o.conn === 'run') return; const mine = o; o.conn = 'run'; render();
      let r = null; try { r = await api('POST', '/own/check-address', {way: cfg().way, domain: cfg().domain}); } catch (e) { if (e.code !== 'signed_out') toast(said(e), {bad: 1}); }
      if (mine === o) { o.conn = r; render(); }
    },
    oNext: () => run('next', async () => {
      if (S.arg === 'who') {
        // One asked for and left for later goes on being asked for in its page.
        if (o.who === 'family' && data('license')?.asking) { await api('DELETE', '/own/license/ask'); await load('license'); }
        if (quick && d()) { await recommend(); await api('POST', '/own/finish'); await state(); return go('home'); }
        return after_();
      }
      if (S.arg === 'address') { const a = addrDraft(); if (cf() && how() !== 'self') return leave({});
        // Folio led the name here until now; from now on, by hand.
        if (a.way === 'domain' && mine_() && link_().by === 'direct') { await api('DELETE', '/own/cloudflare'); saved(); return after_(); }
        return leave(a.way === 'home' ? {way: a.way} : {way: a.way, domain: a.domain.trim()}); }
      if (S.arg === 'mail') {
        // A password is never read back, so a typed one always goes.
        return leave({mail: mailDraft().on ? mailData() : {on: false}});
      }
      await saves; after_();
    }),
    oRecommended: () => run('next', async () => {
      await saves;
      await recommend();
      S.route = 'setup'; stepTo('done'); toast(t('own.recommended_done'));
    }),
    oWho(k) { o.who = k; render(); $('#who-' + k)?.focus(); },
    oActivate: () => run('activate', async () => { o.asked = true; hold('license', await api('POST', '/own/license/ask')); }),
    oLicCheck: () => run('licCheck', async () => { hold('license', await api('POST', '/own/license/check')); if (data('license').state === 'good') toast(t('own.lic.looked')); }),
    oLicFamily: () => run('licFamily', async () => { hold('license', await api('POST', '/own/license/family')); await load('own'); saved(); }),
    oLicWho() { o.whoOpen = !o.whoOpen; render(); },
    oLicMove: () => ask({icon: 'triangle-alert', dang: 1, title: t('own.lic.move_ask'), text: t('own.lic.move_ask_text', {copy: lastCopy()}), ok: t('own.lic.move_go'), run: async s => { hold('license', await api('POST', '/own/license/release', {}, s)); }}),
    oMailOn() { const m = mailDraft(); m.on = !m.on; o.test = null; render(); },
    oTest: async () => {
      const mine = o; o.test = 'run'; o.detail = ''; render();
      const sent = JSON.stringify(mailData()) + mailTo();
      let r; try { r = await testMail(mailData(), mailTo()); } catch (e) { if (mine !== o) return; o.test = null; render(); if (e.code !== 'signed_out') toast(said(e), {bad: 1}); return; }
      if (mine !== o || sent !== JSON.stringify(mailData()) + mailTo()) return;
      o.test = r.ok ? 'ok' : 'bad'; o.detail = r.detail || ''; render();
    },
    oTestSaved() {
      const m = cfg().mail, guess = [m.from, m.user].find(x => mailOk(x || '')) || '';
      layer(`${head('send', t('own.test_go'), t('own.test_text'))}<label class="fl"><span class="lbl">${T('own.smtp_to')}</span><span class="field"><input id="tto" type="email" value="${esc(guess)}" autocomplete="off" data-af></span></label><div class="dlg-actions"><button type="button" class="btn" data-x>${T('do.cancel')}</button><button type="button" class="btn pri" id="ok"${guess ? '' : ' disabled'}><span>${T('own.send')}</span></button></div>`, (box, close, signal) => {
        const i = $('#tto', box), b = $('#ok', box);
        i.oninput = () => { b.disabled = !mailOk(i.value.trim()); }; i.onkeydown = e => { if (e.key === 'Enter' && !b.disabled) b.click(); };
        b.onclick = working(box, close, signal, async () => { const {has_password, ...mail} = m, r = await testMail(mail, i.value.trim()); toast(r.ok ? t('own.test_sent') : t('srv.mail_failed'), {bad: !r.ok}); });
      });
    },
    oVersion: () => run('version', async () => {
      let v; try { v = await api('POST', A() + '/version'); } catch (e) { if (e.code === 'offline') e.code = 'no_network'; throw e; }
      const x = S.d[K()] ??= {seq: 0}; x.seq++; x.v = v; x.st = 'ok';
      toast(verSaid(v.version));
    }),
    oKey: () => run('key', async () => { await file(A() + '/key', 'folio-server.key'); o.key = true; if (d()) d().key_saved = true; toast(t('own.downloaded')); }),
    oDiag: () => run('diag', () => file(A() + '/diagnostics', t('own.diag_file') + '.txt')),
    oFinish: () => run('next', async () => { await api('POST', '/own/finish'); await state(); go('home'); }),
    oMailSave: () => run('mailSave', async () => {
      await saves; if (await put({mail: mailDraft().on ? mailData() : {on: false}})) { await restarted(); route(); }
      o.mail = null; o.test = null; saved(); load('overview');
    }),
    oSw(k) {
      // Off is no limit; on starts with most of what there is.
      if (k === 'cap') { const x = d().disk, room = x.free + x.folio, step = room > 40 * GB ? 20 * GB : GB; return save({space_max: cfg().space_max == null ? Math.max(step, Math.floor(room * .8 / step) * step) : null}); }
      const [a, b] = k.split('.'), v = !(b ? cfg()[a][b] : cfg()[a]);
      // There is nothing to switch on yet: the form first.
      if (k === 'mail.on' && v && !cfg().mail.host) { location.hash = '#/setup/mail'; return; }
      save(patchOf(k, v));
    },
    oSel(k, at) {
      const [get, , say] = CHOICES[k];
      showMenu(at, options(k).map(v => ({v, t: say(v), on: get(cfg()) === v})), ({v}) => {
        const n = !own() && k === 'backup.keep' && v < cfg().backup.keep ? data('server').backup.list.length - v : 0;
        if (n > 0) return ask({icon: 'trash-2', dang: 1, title: t('keep.title', {n: v}), text: t('keep.text', {n}), ok: t('keep.go'), run: async () => { setTimeout(() => save(patchOf(k, v)).then(() => load('server')), 0); }});
        if (k !== 'alerts.to') return save(patchOf(k, v));
        // ntfy and webhook go with their address: they are saved together.
        o.to = null;
        if ((v === 'ntfy' || v === 'webhook') && !cfg().alerts.url) { o.to = v; render(); return $('#o-url')?.focus(); }
        save({alerts: {to: v}});
      });
    },
    oPassword: changePassword,
    oOthers: () => run('others', async () => { const {closed} = await api('DELETE', A() + '/sessions'); await load(K()); toast(t('own.closed', {n: closed})); }),
  });

  // ---------- events ----------
  document.addEventListener('input', e => {
    const k = e.target.dataset?.o; if (!k || !here()) return;
    const v = e.target.value;
    if (k === 'code') { o.code = v.trim(); S.gateErr = ''; render(); }
    else if (k === 'pw') { o.pw = v; S.gateErr = ''; render(); }
    else if (k === 'domain') { addrDraft().domain = v; o.check = null; o.cfErr = null; e.target.dataset.v = v; render(); if (addrDraft().way === 'domain') lookSoon(); }
    else if (k === 'token') { addrDraft().token = v; o.cfErr = null; render(); }
    else if (k.startsWith('mail.')) { mailDraft()[k.slice(5)] = v; if (e.target.dataset.v !== undefined) e.target.dataset.v = v; o.test = null; render(); }
    else if (k === 'space') {
      const x = d().disk, n = v * GB; o.slide = n;
      $('#maxT').textContent = $('#maxL').textContent = size(n); $('#maxF').textContent = size(Math.max(0, x.free + x.folio - n));
      $('#maxB').style.width = 100 * n / x.total + '%'; e.target.setAttribute('aria-valuetext', size(n)); e.target.dataset.v = v; paintRange();
    }
  });
  document.addEventListener('change', e => {
    const k = e.target.dataset?.o; if (!k || !here()) return;
    const v = e.target.value.trim();
    if (k === 'space') { save({space_max: e.target.value * GB}).then(() => { o.slide = null; render(); }); }
    else if (k === 'name') { if (!v) { e.target.value = cfg().name; return; } save({name: v}); }
    else if (k === 'url') {
      const to = o.to; if (to && !v) return;
      if (v && !/^https?:\/\//i.test(v)) return toast(t('own.url_whole'), {bad: 1});
      save({alerts: to ? {to, url: v} : {url: v}}).then(ok => { if (ok) o.to = null; });
    }
  });
  document.addEventListener('keydown', e => {
    if (!here()) return;
    if (e.key === 'Enter' && e.target.dataset?.o) {
      if (e.target.dataset.o === 'name' || e.target.dataset.o === 'url') return e.target.blur();
      const b = e.target.dataset.o === 'token' ? $('#cf-go') : e.target.dataset.o === 'domain' ? e.target.closest('.sub2').querySelector('#cf-go,[data-act="oCheck"]') : $('#view .btn.pri');
      if (b && !b.disabled) b.click();
    }
    const r = e.target.closest?.('[role="radio"]');
    const step = {ArrowDown: 1, ArrowRight: 1, ArrowUp: -1, ArrowLeft: -1}[e.key];
    if (r && step) { e.preventDefault(); const g = r.closest('[role="radiogroup"]'), all = $$('[role="radio"]:not(:disabled)', g).filter(x => x.closest('[role="radiogroup"]') === g); ACT[r.dataset.act](all[(all.indexOf(r) + step + all.length) % all.length].dataset.arg); }
  });

  // What Folio's own server shows of all this, inside Server.
  const has = k => folioPages().flat().some(p => p[0] === k);
  const page = k => back() + top_(t('own.set.' + k)) + (d() ? PAGE[k]() : S.d[K()]?.st === 'error' ? failed() : skeleton(3));
  const folio = () => d() ? sec(t('nav.settings'), list()) : '';
  const nightly = () => { const c = d()?.settings.backup; return !c ? '' : c.on ? SUMMARY.backup(cfg()) : t('own.off'); };

  return {has, page, folio, nightly, reset: fresh, nav, navOn, needs, route: routeOwn, confirm, keyWarn, byHand, mailBy, login, home, invited, back, after, who};
})();
