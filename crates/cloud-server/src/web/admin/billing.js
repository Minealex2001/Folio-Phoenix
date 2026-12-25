// What is paid, on Folio's own server: who charges, discounts, who pays, licences sold and schools (docs/FOLIO_CLOUD_PANEL.md).
// Look: crates/ui/mockup/admin/. It builds on the globals of admin.js and keeps its rules (CSP, escaping). Prices are edited
// with their plan, in admin.js.
"use strict";

// Lucide (ISC, crates/ui/assets/LUCIDE_LICENSE).
Object.assign(ICONS, {
  'copy': '<rect width="14" height="14" x="8" y="8" rx="2" ry="2"/><path d="M4 16c-1.1 0-2-.9-2-2V4c0-1.1.9-2 2-2h10c1.1 0 2 .9 2 2"/>',
  'credit-card': '<rect width="20" height="14" x="2" y="5" rx="2"/><path d="M2 10h20"/>',
  'graduation-cap': '<path d="M21.42 10.922a1 1 0 0 0-.019-1.838L12.83 5.18a2 2 0 0 0-1.66 0L2.6 9.08a1 1 0 0 0 0 1.832l8.57 3.908a2 2 0 0 0 1.66 0z"/><path d="M22 10v6"/><path d="M6 12.5V16a6 3 0 0 0 12 0v-3.5"/>',
  'percent': '<line x1="19" x2="5" y1="5" y2="19"/><circle cx="6.5" cy="6.5" r="2.5"/><circle cx="17.5" cy="17.5" r="2.5"/>',
});

// ---------- money: always whole cents ----------
const money = c => new Intl.NumberFormat(S.lang, {style: 'currency', currency: 'EUR', minimumFractionDigits: c % 100 ? 2 : 0}).format(c / 100);
const euros = c => c == null ? '' : Math.trunc(c / 100) + (c % 100 ? (S.lang === 'es' ? ',' : '.') + String(c % 100).padStart(2, '0') : '');
// What is typed, in cents: `null` if nothing is, `undefined` if it is no price.
function cents(s, least = 50) {
  s = String(s).trim(); if (!s) return null;
  const m = /^(\d{1,6})(?:[.,](\d{1,2}))?$/.exec(s), c = m ? +m[1] * 100 + +(m[2] || '').padEnd(2, '0') : 0;
  return c >= least ? c : undefined;
}
const perText = (c, every) => every === 'once' ? money(c) : t('per.' + every, {price: money(c)});

const BILL = (() => {
  const TABS = ['plans', 'discounts', 'students'];
  const STATES = {on: 'acc', next: 'warn', out: '', stopped: '', over: ''}, live = d => d.state === 'on' || d.state === 'next';
  const SUBS = [null, 'active', 'past_due', 'cancelled', 'ended'];
  let form = null, // the discount being written: it stays until another one is
    stripeOpen = false, more = false, school = '';
  S.subF = S.licF = S.pvL = 0;

  Object.assign(SAID, Object.fromEntries(['key_refused', 'no_stripe', 'no_address', 'living', 'no_key', 'code_taken', 'free_mail', 'held', 'offered',
    ...['page', 'key', 'name', 'value', 'to', 'code', 'until', 'max', 'domain'].map(f => 'bad_' + f)].map(k => [k, 'pay.' + k])));
  // The panel's own words for a field the server refuses, and for a conflict only this action can have.
  async function call(method, path, body, signal, conflict) {
    try { return await api(method, path, body, signal); } catch (e) {
      if (e.code === 'bad' && SAID['bad_' + e.detail]) e.code = 'bad_' + e.detail;
      if (e.code === 'conflict' && conflict) e.code = conflict;
      throw e;
    }
  }

  const plans = () => data('plans')?.plans || [];
  const nameOf = id => { const p = plans().find(p => p.id === id); return p ? planName(planNow(p).name) : planName(data('accounts')?.plans[id]); };
  const waiting = () => (data('schools')?.schools || []).some(s => s.ok === null);
  const tabs = i => { const D = data('discounts')?.discounts.filter(live).length, W = data('schools')?.schools.filter(s => s.ok === null).length;
    return seg('plT', [[t('nav.plans')], [t('disc.title'), D || null], [t('school.title'), W || null]], i); };
  const testChip = () => ['test', 'dev'].includes(data('billing')?.stripe) ? chip(t('pay.test'), 'warn') : '';
  const top = (title, rightH = '', subH = '') => `<header class="top"><div class="tt"><h1 tabindex="-1">${esc(title)}</h1>${subH ? `<div class="sub">${subH}</div>` : ''}</div>${rightH}</header>`;
  const sw = (on, act, label, busy) => `<button type="button" class="sw ${on ? 'on' : ''}" role="switch" aria-checked="${!!on}" aria-label="${esc(label)}" data-act="${act}"${busy ? ' aria-disabled="true"' : ''}><i></i></button>`;
  const opens = (id, open, icon, titleH, desc, rightH, inner) => `<div data-row="${esc(id)}"><button type="button" class="row ${open ? 'open' : ''}" data-act="${id === 'stripe' ? 'payMore' : id === 'more' ? 'discMore' : 'err'}" data-arg="${esc(id)}" aria-expanded="${!!open}"><span class="row-h">${icon ? ic(icon, 18, 'lead') : ''}<span class="row-t"><span class="row-title">${titleH}</span><span class="row-d">${esc(desc)}</span></span>${rightH}${ic('chevron-down', 16, 'chev')}</span></button><div class="fold ${open ? 'open' : ''}"><div>${inner}</div></div></div>`;

  // ---------- who charges ----------
  const till = () => guard('billing', 1, b => { const open = stripeOpen;
    return sec(t('pay.title'), grp([
      row(t('pay.sell'), t(!b.stripe ? 'pay.unset' : b.on ? 'pay.on' : 'pay.off'), sw(b.on, 'payOn', t('pay.sell'), S.busy.has('pay')), {icon: 'credit-card', badgeH: testChip() || (b.stripe ? chip(t('pay.live'), 'acc') : '')}),
      opens('stripe', open, '', `<span>${T('pay.how')}</span>`, [t(b.managed ? 'pay.by_stripe' : 'pay.by_you'), b.page || t('pay.no_page')].join(' · '), '', [
        row(t('pay.key'), t('pay.key_' + (b.stripe || 'none')), btn(t(b.stripe && b.stripe !== 'dev' ? 'pay.change' : 'pay.set'), 'payKey') + (b.stripe && b.stripe !== 'dev' ? btn(t('pay.remove'), 'payNoKey', {v: 'dan'}) : '')),
        row(t('pay.seller'), t(b.managed ? 'pay.managed_text' : 'pay.own_text'), select(t(b.managed ? 'pay.stripe' : 'pay.you'), 'paySeller', 'sellerB', t('pay.seller'))),
        row(t('pay.page'), b.page || t('pay.page_none'), btn(t('pay.change'), 'payPage')),
        row(t('pay.address'), b.address || t('pay.no_address'))].join(''))])); });
  async function put(patch, signal) {
    const v = await call('PUT', '/billing', patch, signal), e = S.d.billing ??= {seq: 0};
    e.seq++; e.v = v; e.st = 'ok'; render(); toast(t('own.saved'));
  }
  const oneField = (icon, title, text, label, attrs, send) => layer(`${head(icon, title, text)}<label class="fl"><span class="lbl">${esc(label)}</span><span class="field"><input id="pf" ${attrs} autocapitalize="off" spellcheck="false" data-af></span></label><div class="dlg-actions"><button type="button" class="btn" data-x>${T('do.cancel')}</button><button type="button" class="btn pri" id="ok">${ic('key-round')}<span>${T('do.save')}</span></button></div>`, (d, close, signal) => {
    const i = $('#pf', d), ok = $('#ok', d);
    if (i.type === 'password') { ok.disabled = true; i.oninput = () => { ok.disabled = !i.value.trim(); }; }
    i.onkeydown = e => { if (e.key === 'Enter' && !ok.disabled) ok.click(); };
    ok.onclick = working(d, close, signal, () => send(i.value.trim(), signal));
  });

  // ---------- discounts ----------
  const iso = at => { const d = new Date(at); return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, '0')}-${String(d.getDate()).padStart(2, '0')}`; };
  const day = (s, end) => +new Date(s + (end ? 'T23:59:59' : 'T00:00:00'));
  const off = d => d.percent != null ? new Intl.NumberFormat(S.lang, {style: 'percent'}).format(d.percent / 100) : money(d.cents);
  const what = d => t('disc.what', {off: off(d), on: d.to ? d.to.map(nameOf).join(', ') : t('disc.everything')});
  const cut = (d, c) => d.percent != null ? Math.floor((c * (100 - d.percent) + 50) / 100) : Math.max(0, c - d.cents); // as the server does
  const prices = () => plans().flatMap(({id, published: p}) => !p?.on_sale || id === 'free' ? [] : (thing(p) ? ['once'] : ['year', 'month']).filter(e => p[e] != null).map(every => ({plan: id, every, cents: p[every]})));
  const covers = (d, p) => (!d.to || d.to.includes(p.plan)) && (p.every === 'once' || d[p.every]);
  const effect = p => `<li><span>${esc(nameOf(p.plan))}: <s>${esc(money(p.cents))}</s> ${esc(perText(p.after, p.every))}</span>${p.after === 0 ? `<small>${T('disc.free')}</small>` : ''}${p.was == null ? '' : p.after >= p.was ? `<small>${T('disc.no_offer', {price: money(p.was)})}</small>` : p.was < p.cents ? `<small>${T('disc.struck', {price: money(p.was)})}</small>` : ''}</li>`;
  const effects = L => `<ul class="hl num">${L.map(effect).join('')}</ul>`;
  const lasts = d => d.payments == null ? t('disc.always') : t('disc.payments', {n: d.payments});
  const pays = d => t(d.month && d.year ? 'disc.both' : d.month ? 'disc.monthly' : 'disc.yearly');
  function when(d) {
    if (d.state === 'stopped') return t('disc.stopped_at', {date: date(d.stopped)});
    if (d.state === 'over') return t('disc.over_at', {date: date(d.until)});
    if (d.state === 'out') return d.gone ? t('disc.out_at', {date: date(d.gone)}) : t('disc.no_uses');
    return [d.state === 'next' && t('disc.from_at', {date: date(d.from)}), d.until ? t('disc.until_at', {date: date(d.until)}) : d.state === 'on' && t('disc.no_end')].filter(Boolean).join(' ');
  }
  // One nobody could have seen in the last month: as the server says it.
  const deletable = d => { const end = Math.min(...[d.stopped, d.until, d.gone].filter(x => x != null)); return !d.held && (d.from > Date.now() || end < Date.now() - 31 * DAY); };
  const uses = d => d.max ? t('size.of', {a: num(d.uses), b: num(d.max)}) : d.uses ? t('disc.uses', {n: d.uses}) : t('disc.unused');
  const discounts = () => data('discounts')?.discounts || [];
  // On the row of a plan: the one it has now, before one with a code.
  function offChip(p) {
    const d = discounts().filter(d => d.state === 'on' && d.on.some(x => x.plan === p.id)).sort((a, b) => !!a.code - !!b.code)[0];
    return d ? chip('−' + off(d) + (d.code ? ' ' + t('disc.with_code') : ''), 'acc') : '';
  }

  // ---------- a plan as the website will tell it: its look is the website's ----------
  function onWeb(id, x, def) {
    const was = S.lang, L = [['Español'], ['English']];
    let card;
    S.lang = S.pvL ? 'en' : 'es';
    try {
      const deal = discounts().filter(d => d.state === 'on' && !d.code).flatMap(d => d.on).filter(o => o.plan === id);
      const price = [['once', x.once], ['year', x.year], ['month', x.month]].filter(([k, c]) => c != null && (k === 'once') === thing(x)).map(([k, c], i) => {
        const after = Math.min(c, ...deal.filter(o => o.every === k && o.cents === c).map(o => o.after)), text = perText(after, k) + (x.team ? ' ' + t('plan.per_seat') : '');
        return `<div class="${i ? 'note' : 'big'}">${after < c ? `<s>${esc(money(c))}</s> ` : ''}${esc(text)}</div>`; });
      card = `<div class="pcard ${x.on_sale || id === 'free' ? '' : 'off'}" lang="${S.lang}"><b class="n">${esc(planName(x.name))}</b>${planName(x.about) !== t('plan.unnamed') ? `<p>${esc(planName(x.about))}</p>` : ''}<div>${price.join('') || `<div class="big">${T(id === 'free' ? 'plan.web_free' : 'plan.no_price')}</div>`}</div><ul>${planLine(x, def).map(l => `<li>${ic('check', 14)}<span>${esc(l)}</span></li>`).join('')}</ul></div>`;
    } finally { S.lang = was; }
    return `<div class="side2"><h2 class="sec-l">${T('plan.web')}</h2>${seg('pvL', L, S.pvL)}${card}<div class="note">${T(x.on_sale || id === 'free' ? 'plan.web_text' : 'plan.web_off')}</div></div>`;
  }

  V.discounts = () => top(t('nav.plans'), btn(t('disc.new'), 'discNew', {icon: 'plus'})) + tabs(1) + guard('discounts', 3, ({discounts: D}) => {
    const now = D.filter(live), old = D.filter(d => !live(d)), draft = form && !form.id && touched();
    const one = d => { const subs = !d.to || d.to.some(i => !thing(plans().find(p => p.id === i)?.published || {}));
      return opens(d.id, S.openErr === d.id, 'percent', `<span>${esc(d.name)}</span>${chip(t('disc.' + d.state), STATES[d.state])}`, [what(d), when(d), d.code && t('disc.with_code')].filter(Boolean).join(' · '), `<span class="row-c row-v num">${esc(uses(d))}</span>`,
        `<div class="in"><dl class="kv">${live(d) ? `<dt>${T('disc.prices')}</dt><dd>${d.on.length ? effects(d.on) : T('disc.nothing')}</dd>` : ''}${d.code ? `<dt>${T('disc.code')}</dt><dd><code>${esc(d.code)}</code></dd>` : ''}${subs ? `<dt>${T('disc.lasts')}</dt><dd>${esc(lasts(d))}</dd><dt>${T('disc.paying')}</dt><dd>${esc(pays(d))}</dd>` : ''}</dl><div class="tools">${
          live(d) || d.state === 'out' ? btn(t('disc.edit'), 'discEdit', {v: 'sm', arg: d.id, icon: 'pencil'}) : ''}${btn(t('disc.copy'), 'discCopy', {v: 'sm', arg: d.id, icon: 'copy'})}${live(d) ? btn(t('disc.stop'), 'discStop', {v: 'sm', arg: d.id}) : ''}${deletable(d) ? btn(t('one.delete_do'), 'discDel', {v: 'sm dan', arg: d.id}) : ''}</div></div>`); };
    return (draft ? callout('info', 'pencil', t('disc.draft'), autoName(build(form)), btn(t('plan.discard'), 'discDrop') + link(t('disc.go_on'), '#/discount/new'), 'b-draft') : '')
      + (!D.length ? empty('percent', t('disc.none'), btn(t('disc.new'), 'discNew', {icon: 'plus'}))
        : (now.length ? sec(t('disc.now'), grp(now.map(one))) + (now.length > 1 ? `<div class="note">${T('disc.best')}</div>` : '') : '') + (old.length ? sec(t('disc.before'), grp(old.map(one))) : '')); });

  const blank = () => ({id: '', was: null, name: '', to: [], type: 'percent', value: '', code: null, from: '', until: '', max: '', month: true, year: true, lasts: 'first', n: '3'});
  const formOf = d => ({...blank(), name: d.name, to: d.to && [...d.to], type: d.percent != null ? 'percent' : 'cents', value: d.percent != null ? String(d.percent) : euros(d.cents), code: d.code, from: d.from > Date.now() ? iso(d.from) : '',
    until: d.until ? iso(d.until) : '', max: d.max ? String(d.max) : '', month: d.month, year: d.year, lasts: d.payments == null ? 'always' : d.payments === 1 ? 'first' : 'n', n: String(d.payments > 1 ? d.payments : 3)});
  const touched = () => JSON.stringify(form) !== JSON.stringify({...(form.was ? formOf(form.was) : blank()), id: form.id, was: form.was});
  const newCode = () => { const A = 'ABCDEFGHJKLMNPQRSTUVWXYZ23456789', r = crypto.getRandomValues(new Uint8Array(8)); return 'FOLIO-' + [...r].map(x => A[x % 32]).join(''); };
  // What goes to the server. What was not touched goes as it came: a day has many instants.
  function build(f) {
    const o = f.was, n = f.lasts === 'first' ? 1 : f.lasts === 'n' ? whole(f.n, 2, 99) ?? 0 : null, v = f.type === 'percent' ? whole(f.value, 1, 100) : cents(f.value, 1);
    const d = {name: f.name.trim(), to: f.to, percent: f.type === 'percent' ? v ?? null : null, cents: f.type === 'cents' ? v ?? null : null, code: f.code === null ? null : f.code.replace(/\s/g, '').toUpperCase(),
      from: o && (o.from <= Date.now() || f.from === iso(o.from)) ? o.from : !f.from || f.from === iso(Date.now()) ? 0 : day(f.from), until: !f.until ? null : o?.until && f.until === iso(o.until) ? o.until : day(f.until, 1),
      max: f.max.trim() ? whole(f.max, 1, 99999) ?? 0 : null, month: f.month, year: f.year, payments: n};
    if (o?.held) for (const k of ['to', 'percent', 'cents', 'code', 'from', 'month', 'year', 'payments']) d[k] = o[k];
    return d;
  }
  const autoName = d => d.name || (d.percent ?? d.cents) != null && (!d.to || d.to.length) && what(d).slice(0, 40).trim() || t('disc.new');
  // What is wrong, by field. An empty text: something is missing, and it is plain what.
  function errors(f, d) {
    const w = {}, today = iso(Date.now()), started = f.was && f.was.from <= Date.now();
    if (d.to && !d.to.length) w.to = '';
    if ((d.percent ?? d.cents) == null) w.value = f.value.trim() ? f.type === 'percent' ? 'disc.need_percent' : 'limit.number' : '';
    if (d.code !== null && !/^[A-Z0-9-]{4,32}$/.test(d.code)) w.code = d.code ? 'pay.bad_code' : '';
    else if (d.code && discounts().some(x => x.id !== f.id && x.code === d.code && live(x))) w.code = 'pay.code_taken';
    if (d.payments === 0) w.n = 'disc.need_n';
    if (!d.month && !d.year && subs(f)) w.every = 'disc.need_every';
    if (!started && f.from && f.from < today) w.from = 'disc.past';
    if (f.until && f.until < today) w.until = 'disc.past'; else if (d.until && d.until <= (d.from || Date.now())) w.until = 'pay.bad_until';
    if (d.max === 0) w.max = 'limit.number'; else if (d.max && f.was && d.max < f.was.uses) w.max = 'disc.used_more';
    return w;
  }
  const subs = f => !f.to || !f.to.length || f.to.some(i => !thing(plans().find(p => p.id === i)?.published || {}));

  V.discount = () => {
    const back = `<a class="back" href="#/discounts">${ic('chevron-left')}${T('disc.title')}</a>`, id = S.arg === 'new' ? '' : S.arg, o = discounts().find(d => d.id === id);
    if (!data('plans') || !data('discounts')) return back + (['plans', 'discounts'].some(k => S.d[k]?.st === 'error') ? failed() : skeleton(2) + skeleton(3));
    if (id && !o) return back + empty('percent', t('disc.gone'));
    if (o && !live(o) && o.state !== 'out') return back + empty('percent', t('disc.ended'), btn(t('disc.copy'), 'discCopy', {arg: id, icon: 'copy'}));
    if (!form || form.id !== id) { form = o ? {...formOf(o), id, was: o} : blank(); more = !!o; }
    const f = form, d = build(f), w = errors(f, d), held = !!o?.held, started = o && o.from <= Date.now();
    const pick = (label, arg, on, dis = held) => `<button type="button" class="btn sm" aria-pressed="${!!on}" data-act="discSet" data-arg="${esc(arg)}"${dis ? ' disabled' : ''}>${esc(label)}</button>`;
    const inp = (k, label, a = '', dis = held) => `<span class="field d-${k} ${w[k] ? 'bad' : ''}"><input id="d-${k}" data-d="${k}" value="${esc(f[k])}" aria-label="${T(label)}" autocomplete="off" ${a}${dis ? ' disabled' : ''}></span>`;
    const line = (label, inner, k) => `<div class="row">${label ? `<span class="lbl">${T(label)}</span>` : ''}<div class="tools">${inner}</div>${w[k] ? errLine(t(w[k])) : ''}</div>`;
    const all = plans().filter(p => p.id !== 'free' && (p.published?.on_sale || f.to?.includes(p.id))), base = f.from ? day(f.from) : Date.now(), after = n => iso(base + n * DAY), today = iso(Date.now());
    const L = 'value' in w ? [] : prices().filter(p => covers(d, p)).map(p => ({...p, after: cut(d, p.cents)}));
    const summary = [t(d.code === null ? 'disc.anybody' : 'disc.a_code'), subs(f) && d.payments !== 0 && lasts(d), d.max ? t('disc.max_n', {n: d.max}) : ''].filter(Boolean).join(' · ');
    return back + top(o ? o.name : t('disc.new'), btn(t(o ? 'disc.save' : 'disc.create'), 'discSave', {v: 'pri', dis: Object.keys(w).length > 0 || (!!o && !touched())}), o ? chip(t('disc.' + o.state), STATES[o.state]) + `<span>${T(held ? 'disc.held' : 'disc.unused')}</span>` : `<span>${T('disc.only_new')}</span>`)
      + sec(t('disc.for'), grp([line('', pick(t('disc.all'), 'to:', !f.to) + all.map(p => pick(planName(p.published.name), 'to:' + p.id, f.to?.includes(p.id))).join(''), 'to')]))
      + sec(t('disc.off'), grp([line('', inp('value', 'disc.off', `inputmode="decimal" placeholder="${f.type === 'percent' ? 20 : 5}"`) + pick('%', 'type:percent', f.type === 'percent') + pick('€', 'type:cents', f.type === 'cents'), 'value')]))
      + sec(t('disc.until'), grp([line('', pick(t('disc.no_date'), 'until:', !f.until, false) + pick(t('disc.week'), 'until:' + after(7), f.until === after(7), false) + pick(t('give.months', {n: 1}), 'until:' + after(30), f.until === after(30), false) + inp('until', 'disc.until', `type="date" min="${today}"`, false), 'until')]))
      + grp([opens('more', more, '', `<span>${T('disc.more')}</span>`, summary, '',
        line('disc.who', pick(t('disc.anybody'), 'code:0', f.code === null) + pick(t('disc.a_code'), 'code:1', f.code !== null) + (f.code === null ? '' : inp('code', 'disc.code', 'maxlength="32" autocapitalize="characters" spellcheck="false"') + btn(t('disc.make_code'), 'discCode', {v: 'sm', icon: 'refresh-cw', dis: held})), 'code')
        + (subs(f) ? line('disc.lasts', pick(t('disc.first'), 'lasts:first', f.lasts === 'first') + pick(t('disc.several'), 'lasts:n', f.lasts === 'n') + pick(t('disc.always'), 'lasts:always', f.lasts === 'always') + (f.lasts === 'n' ? inp('n', 'disc.how_many', 'inputmode="numeric" maxlength="2"') : ''), 'n')
          + line('disc.paying', pick(t('disc.month'), 'every:month', f.month) + pick(t('disc.year'), 'every:year', f.year), 'every') : '')
        + (started ? row(t('disc.started'), '', val(date(o.from))) : line('disc.starts', pick(t('disc.at_once'), 'from:', !f.from) + inp('from', 'disc.starts', `type="date" min="${today}"`), 'from'))
        + line('disc.max', inp('max', 'disc.max', `inputmode="numeric" maxlength="5" placeholder="${T('own.no_limit')}"`, false), 'max')
        + line('plan.name', inp('name', 'plan.name', `maxlength="40" placeholder="${esc(f.name.trim() ? '' : autoName(d))}"`, false), 'name'))])
      + sec(t('disc.prices'), grp([`<div class="row">${L.length ? effects(L) : `<span class="note">${T(prices().length || !f.value.trim() ? 'disc.prices_none' : 'disc.nothing')}</span>`}</div>`]));
  };

  // ---------- who pays, and licences ----------
  const mailOf = x => x.email || t('sub.deleted');
  const open = x => x.email ? '#/account/' + encodeURIComponent(x.account) : '';
  const subPrice = s => perText((s.status === 'active' || s.status === 'past_due' ? s.next_cents : s.cents) * (s.seats || 1), s.every);
  const subWhen = s => [s.seats ? t('plan.editors_n', {n: s.seats}) : '', s.status === 'cancelled' && s.student ? t('sub.no_student') : '',
    t('sub.when_' + s.status, {date: date(s.status === 'active' || s.status === 'past_due' ? s.renews : s.ends ?? s.renews)})].filter(Boolean).join(' · ');
  const subBadge = s => (s.status === 'active' ? '' : chip(t('sub.' + s.status), s.status === 'past_due' ? 'warn' : '')) + (s.discount && s.status !== 'ended' ? chip(s.discount, 'acc') : '');
  const total = L => { const n = {}; for (const s of L) n[s.plan] = (n[s.plan] || 0) + 1; return Object.entries(n).sort((a, b) => b[1] - a[1]); };

  V.subs = () => top(t('nav.subs'), '', testChip()) + guard('subs', 5, ({subscriptions: L, given: G, month_cents}) => {
    const hand = G.length ? sec(t('sub.given'), grp(G.map(g => row(mailOf(g), nameOf(g.plan), val(g.until ? t('disc.until_at', {date: date(g.until)}) : t('disc.no_end')), {href: open(g), icon: 'gift'})))) : '';
    if (!L.length) return empty('credit-card', t('sub.empty'), link(t('sub.see_plans'), '#/plans')) + hand;
    const f = SUBS[S.subF], list = f ? L.filter(s => s.status === f) : L, now = L.filter(s => s.status !== 'ended'), by = total(now), cat = i => 'c' + (i % 5 + 1);
    return grp([`<div class="row"><div class="row-h"><div class="row-t"><div class="row-title"><span>${T('sub.n', {n: now.length})}</span></div></div><span class="big">${esc(perText(month_cents, 'month'))}</span></div>${by.length ? `<div class="stack all" aria-hidden="true">${by.map(([, n], i) => `<i class="${cat(i)}" data-w="${(n / now.length * 100).toFixed(2)}"></i>`).join('')}</div><div class="legend">${by.map(([p, n], i) => `<div><span><i class="${cat(i)}"></i>${esc(nameOf(p))}</span><b>${num(n)}</b></div>`).join('')}</div>` : ''}</div>`])
      + seg('subF', SUBS.map(k => [t('sub.f_' + (k || 'all')), k ? L.filter(s => s.status === k).length : L.length]), S.subF)
      + (list.length ? grp(list.map(s => row(mailOf(s), `${nameOf(s.plan)} · ${subWhen(s)}`, val(subPrice(s)), {href: open(s), badgeH: subBadge(s)}))) : empty('credit-card', t('state.none_here'))) + hand; });

  const LIC = {unused: '', active: 'acc', moving: 'warn', refunded: 'dang'};
  const licMore = l => [l.status === 'active' ? l.server : '', l.status === 'active' && !l.fixed ? t('lic.until', {date: date(l.watched_until)}) : '', l.refunded && l.active ? l.fixed ? t('lic.keeps') : l.seen < l.refunded ? t('lic.will_stop') : '' : ''].filter(Boolean);
  const licRow = (l, title, href) => row(title, [editors(l), l.major + '.x', t(l.refunded ? 'lic.refunded_at' : 'lic.bought_at', {date: date(l.refunded || l.bought)}), ...licMore(l)].join(' · '), val(money(l.cents)), {href, icon: 'shield-check', badgeH: chip(t(l.status === 'active' && l.fixed ? 'lic.fixed' : 'lic.' + l.status), LIC[l.status])});
  V.licenses = () => top(t('nav.licenses'), '', testChip()) + guard('licenses', 4, ({licenses: L, key}) => {
    const sign = sec(t('lic.key'), grp([row(key, t('lic.key_text'), btn(t('own.copy'), 'oCopy', {arg: key}), {cls: 'key'})])), asked = L.filter(l => l.move_asked);
    if (!L.length) return empty('shield-check', t('lic.empty'), link(t('sub.see_plans'), '#/plans')) + sign;
    const back = L.filter(l => l.refunded), good = L.filter(l => !l.refunded), list = [L, good, back][S.licF];
    return (asked.length ? sec(t('lic.asked'), grp(asked.map(l => row(mailOf(l), [l.server, ago(l.move_asked)].filter(Boolean).join(' · '), btn(t('lic.keep'), 'licKeep', {arg: l.id, busy: S.busy.has('lic' + l.id)}) + btn(t('lic.free'), 'licFree', {v: 'pri', arg: l.id}), {icon: 'shield-check', id: 'ask-' + l.id})))) : '') + seg('licF', [[t('inv.all'), L.length], [t('lic.good'), good.length], [t('lic.f_refunded'), back.length]], S.licF) + (list.length ? grp(list.map(l => licRow(l, mailOf(l), open(l)))) : empty('shield-check', t('state.none_here'))) + sign; });

  const subOf = a => data('subs')?.subscriptions.find(s => s.account === a.id && s.status !== 'ended');
  const accRows = (a, offer) => { const s = subOf(a);
    return s ? [row(nameOf(s.plan), subWhen(s), val(subPrice(s)) + (s.at ? `<a class="btn" href="${esc(s.at)}" target="_blank" rel="noopener noreferrer">${ic('external-link')}<span>${T('sub.in_stripe')}</span></a>` : ''), {icon: 'credit-card', badgeH: subBadge(s)}), offer && row(t('sub.other'), '', btn(t('one.plan_give'), 'give'), {icon: 'gift'})] : []; };
  const accLicenses = a => { const L = data('licenses')?.licenses.filter(l => l.account === a.id) || []; return L.length ? sec(t('nav.licenses'), grp(L.map(l => licRow(l, nameOf(l.plan), '')))) : ''; };
  const sold = id => { const n = data('licenses')?.licenses.filter(l => l.plan === id).length; return n == null ? '' : n ? t('lic.sold', {n}) : t('lic.none_sold'); };
  const homeRow = () => { const d = data('subs'), n = data('licenses')?.licenses.filter(l => l.move_asked).length; return (n ? [row(t('lic.asked_n', {n}), '', '', {href: '#/licenses', icon: 'shield-check'})] : []).concat(d ? [row(t('nav.subs'), d.month_cents ? perText(d.month_cents, 'month') : '', val(num(d.subscriptions.filter(s => s.status !== 'ended').length)), {href: '#/subs', icon: 'credit-card'})] : []); };

  // ---------- schools nobody knew ----------
  V.students = () => top(t('nav.plans')) + tabs(2) + guard('schools', 2, ({schools: L}) => {
    const W = L.filter(s => s.ok === null), K = L.filter(s => s.ok !== null), b = s => S.busy.has('school' + s.domain);
    const ready = /^@?[^\s@]+\.[^\s@.]{2,}$/.test(school.trim());
    return sec(t('school.waiting'), W.length ? grp(W.map(s => row(s.domain, t('school.wait', {n: s.waiting}), btn(t('school.no'), 'schoolNo', {arg: s.domain, busy: b(s)}) + btn(t('school.yes'), 'schoolYes', {v: 'pri', arg: s.domain, busy: b(s)}), {id: s.domain, icon: 'graduation-cap'}))) : empty('circle-check', t('school.none')))
      + sec(t('school.known'), grp([`<div class="row"><div class="tools"><label class="field"><span class="sr">${T('school.domain')}</span><input id="schoolD" data-d="school" value="${esc(school)}" placeholder="${T('school.domain')}" maxlength="253" autocomplete="off" autocapitalize="off" spellcheck="false"></label>${btn(t('school.no'), 'schoolNo', {dis: !ready})}${btn(t('school.yes'), 'schoolYes', {dis: !ready})}</div></div>`,
        ...K.map(s => row(s.domain, s.ok ? t('school.students', {n: s.students}) : '', `<button type="button" class="ib" data-act="schoolDrop" data-arg="${esc(s.domain)}" aria-label="${T('school.drop', {domain: s.domain})}" title="${T('inv.remove')}">${ic('x')}</button>`, {id: s.domain, badgeH: chip(t(s.ok ? 'school.yes' : 'school.no'), s.ok ? 'acc' : '')}))])); });
  async function say(domain, ok, signal) {
    const typed = domain === undefined; if (typed) domain = school.trim();
    await call('PUT', '/schools', {domain, ok}, signal);
    if (typed) school = '';
    await load('schools'); toast(t(ok ? 'school.said_yes' : 'school.said_no', {domain}));
  }

  // ---------- actions ----------
  const byId = id => discounts().find(d => d.id === id);
  Object.assign(ACT, {
    payMore() { stripeOpen = !stripeOpen; render(); },
    payOn() { const b = data('billing'), on = !b.on;
      ask({icon: 'credit-card', key: 1, title: t(on ? 'pay.ask_on' : 'pay.ask_off'), text: t(!on ? 'pay.ask_off_text' : b.stripe === 'live' ? 'pay.ask_live' : 'pay.ask_test'), ok: t(on ? 'pay.turn_on' : 'pay.turn_off'), run: s => put({on}, s)}); },
    payKey: () => oneField('key-round', t('pay.key'), t('pay.key_text'), t('pay.key_label'), 'type="password" autocomplete="new-password"', (key, s) => put({key}, s)),
    payNoKey: () => ask({icon: 'trash-2', dang: 1, key: 1, title: t('pay.ask_remove'), text: t('pay.ask_off_text'), ok: t('keys.remove_go'), run: s => put({key: ''}, s)}),
    payPage: () => oneField('link', t('pay.page'), t('pay.page_text'), t('own.url'), `type="url" inputmode="url" autocomplete="off" value="${esc(data('billing').page)}"`, (page, s) => put({page}, s)),
    paySeller(_, b) { const now = data('billing').managed;
      showMenu(b, [[true, 'pay.stripe'], [false, 'pay.you']].map(([m, k]) => ({m, t: t(k), on: m === now})), ({m}) => { if (m !== now) run('pay', () => put({managed: m})); }); },

    discMore() { more = !more; render(); },
    discNew() { if (form?.id) form = null; go('discount/new'); },
    discDrop() { form = null; render(); },
    discEdit: id => go('discount/' + id),
    discCopy(id) { const d = byId(id); form = {...formOf(d), code: d.code && newCode(), from: '', until: d.until > Date.now() ? iso(d.until) : ''}; more = true; go('discount/new'); },
    discSet(a) { const [k, v] = [a.slice(0, a.indexOf(':')), a.slice(a.indexOf(':') + 1)], f = form;
      if (k === 'to') f.to = !v ? f.to ? null : [] : f.to?.includes(v) ? f.to.filter(x => x !== v) : [...(f.to || []), v];
      else if (k === 'code') { if ((v === '1') !== (f.code !== null)) f.code = v === '1' ? '' : null; } else if (k === 'every') f[v] = !f[v]; else f[k] = v;
      render(); if (k === 'code' && v === '1') $('#d-code')?.focus(); },
    discCode() { form.code = newCode(); render(); },
    discSave() { const f = form, d = build(f); d.name = autoName(d);
      const L = prices().filter(p => covers(d, p)).map(p => ({...p, after: cut(d, p.cents)}));
      ask({icon: 'percent', key: 1, title: t(f.id ? 'disc.ask_save' : 'disc.ask_new', {name: d.name}), text: [what(d), d.until && t('disc.until_at', {date: date(d.until, 1)})].filter(Boolean).join(' · '), ok: t(f.id ? 'do.save' : 'disc.do_create'), bodyH: L.length ? `<div class="grp scroll"><div class="row">${effects(L)}</div></div>` : '',
        run: async s => { await call(f.id ? 'PUT' : 'POST', '/discounts' + (f.id ? '/' + encodeURIComponent(f.id) : ''), d, s, f.id ? 'held' : ''); form = null; await load('discounts'); go('discounts'); toast(t(f.id ? 'own.saved' : 'disc.created')); }}); },
    discStop(id) { ask({icon: 'ban', title: t('disc.ask_stop', {name: byId(id).name}), text: t('disc.stop_text'), ok: t('disc.do_stop'), run: async s => { await call('POST', `/discounts/${encodeURIComponent(id)}/stop`, {}, s); await load('discounts'); toast(t('disc.stop_done')); }}); },
    discDel(id) { ask({icon: 'trash-2', dang: 1, title: t('plan.delete', {name: byId(id).name}), text: t('plan.delete_text'), ok: t('one.delete'),
      run: async s => { await call('DELETE', '/discounts/' + encodeURIComponent(id), {}, s, 'offered'); if (form?.id === id) form = null; await fold(id); await load('discounts'); toast(t('disc.deleted')); }}); },

    licKeep: id => run('lic' + id, async () => { await api('POST', `/licenses/${encodeURIComponent(id)}/keep`, {}); await load('licenses'); }),
    licFree(id) { const l = data('licenses').licenses.find(x => x.id === id);
      ask({icon: 'shield-check', key: 1, title: t('lic.free_ask', {email: mailOf(l)}), text: t(l.fixed ? 'lic.free_fixed' : 'lic.free_text'), ok: t('lic.free'), run: async s => { await call('POST', `/licenses/${encodeURIComponent(id)}/free`, {}, s); await load('licenses'); toast(t('lic.freed')); }}); },

    schoolYes: domain => run('school' + (domain ?? ''), () => say(domain, true)),
    schoolNo: domain => ask({icon: 'graduation-cap', title: t('school.ask_no', {domain: domain ?? school.trim()}), text: t('school.ask_no_text'), ok: t('school.no'), run: s => say(domain, false, s)}),
    schoolDrop: domain => run('school' + domain, async () => { await api('DELETE', '/schools/' + encodeURIComponent(domain)); await fold(domain); await load('schools'); toast(t('school.dropped')); }),
  });
  function typed(i) {
    if (i.dataset.d === 'school') school = i.value; else if (form) form[i.dataset.d] = i.value;
    render();
  }
  // A field already typed in does not follow its attribute.
  function after(v) { for (const i of $$('[data-d]', v)) { const x = i.dataset.d === 'school' ? school : form?.[i.dataset.d] ?? ''; if (i.value !== x && !(i.validity.badInput)) i.value = x; } }

  return {oneField, TABS, tabs, till, offChip, onWeb, sold, subOf, accRows, accLicenses, homeRow, waiting, typed, after,
    needs: {plans: ['plans', 'licenses', 'overview', 'billing', 'schools', 'discounts'], plan: ['plans', 'licenses', 'overview', 'schools'], discounts: ['discounts', 'plans', 'overview', 'schools'], discount: ['discounts', 'plans', 'overview', 'schools'], students: ['schools', 'discounts', 'overview'], subs: ['subs', 'plans', 'billing', 'overview'], licenses: ['licenses', 'plans', 'billing', 'overview']},
    navOn: {plan: 'plans', discounts: 'plans', discount: 'plans', students: 'plans'}, titles: {discounts: 'disc.title', discount: 'disc.one', students: 'school.title'}};
})();
