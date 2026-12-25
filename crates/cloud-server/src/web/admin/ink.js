// Quill Cloud: the choices people see, who answers behind each one, and the limits (docs/FOLIO_CLOUD_PANEL.md). It is
// the same in Folio's own server, where people have ink, and in the one somebody hosts, where there is none.
// Look: crates/ui/mockup/quill-cloud/. It builds on the globals of admin.js and keeps its rules (CSP, escaping).
"use strict";

Object.assign(ICONS, {
  'feather': '<path d="M12.67 19a2 2 0 0 0 1.416-.588l6.154-6.172a6 6 0 0 0-8.49-8.49L5.586 9.914A2 2 0 0 0 5 11.328V18a1 1 0 0 0 1 1z"/><path d="M16 8 2 22"/><path d="M17.5 15H9"/>',
  'arrow-up': '<path d="m5 12 7-7 7 7"/><path d="M12 19V5"/>',
});

const INK = (() => {
  // What is being written, of a provider or of a model: it goes with its screen.
  let form = null, was = '', S0 = '';
  // The models each provider says it has, once asked.
  const has = {};
  S.inkT = 0;

  Object.assign(SAID, {no_models: 'ink.no_models', no_answer: 'ink.no_answer', ink_key: 'ink.key_refused'}, Object.fromEntries(['name', 'address', 'key', 'no_key', 'cap', 'models', 'limits'].map(k => ['ink_' + k, 'ink.bad_' + k])));
  async function call(method, path, body, signal) {
    try { return await api(method, '/ink' + path, body, signal); } catch (e) {
      if (e.code === 'bad' && SAID['ink_' + e.detail]) e.code = 'ink_' + e.detail;
      if (e.code === 'key_refused') e.code = 'ink_key';
      throw e;
    }
  }
  async function put(method, path, body, signal) {
    const v = await call(method, path, body, signal), e = S.d.ink ??= {seq: 0};
    e.seq++; e.v = v; e.st = 'ok'; render(); return v;
  }

  const d = () => data('ink');
  const nameOf = m => m[S.lang]?.trim() || m.es || m.en;
  const provider = id => d().providers.find(p => p.id === id);
  const spent = micros => money(Math.round(micros / 10000)); // from millionths of a euro
  const price = micros => new Intl.NumberFormat(S.lang, {maximumFractionDigits: 4, minimumFractionDigits: 2}).format(micros / 1e6);
  const typedPrice = micros => micros == null ? '' : plain(micros / 1e6).replace('.', S.lang === 'es' ? ',' : '.');
  // What is typed, in millionths: `null` if nothing is, `undefined` if it is no price.
  const micros = s => { s = String(s).trim().replace(',', '.'); return !s ? null : /^\d{1,3}(\.\d{1,6})?$/.test(s) ? Math.round(+s * 1e6) : undefined; };
  const place = p => t('ink.at_' + p);
  const switchH = (on, act, arg, label, busy) => `<button type="button" class="sw ${on ? 'on' : ''}" role="switch" aria-checked="${!!on}" aria-label="${esc(label)}" data-act="${act}" data-arg="${esc(arg)}"${busy ? ' aria-disabled="true"' : ''}><i></i></button>`;
  const back = () => `<a class="back" href="#/ink">${ic('chevron-left')}${T(own() ? 'ink.own' : 'nav.ink')}</a>`;

  // ---------- what there is ----------
  const share = (m, r) => { const all = m.routes.reduce((n, r) => n + r.weight, 0); return all ? r.weight / all : 0; };
  function routeRow(m, r, i, first) {
    const p = provider(r.provider), full = p?.cap != null && p.spent >= p.cap * 10000, out = r.rests != null || full || !p?.ready;
    const why = full ? t('ink.at_cap') : r.rests != null ? t('ink.rests', {n: r.rests}) : r.model;
    const state = m.share ? `<div class="bar" aria-hidden="true"><i data-w="${(share(m, r) * 100).toFixed(1)}"></i></div><span class="num">${new Intl.NumberFormat(S.lang, {style: 'percent'}).format(share(m, r))}</span>` : `<span class="row-v">${out ? '—' : T(i === first ? 'ink.in_use' : 'ink.spare')}</span>`;
    return `<div class="row route ${out ? 'out' : ''}" data-row="${esc(m.id + i)}"><i class="led" aria-hidden="true"></i><b>${esc(p?.name || '?')}</b><span class="note">${esc(why)}</span>${state}</div>`;
  }
  function modelCard(m, says, to) {
    const works = r => { const p = provider(r.provider); return p?.ready && r.rests == null && !(p.cap != null && p.spent >= p.cap * 10000); }, first = m.routes.findIndex(works);
    const cost = says ?? (own() ? '' : t('ink.per_1000', {in: price(m.routes[0].price_in), out: price(m.routes[0].price_out)}));
    const mode = `<div class="seg" data-seg="ink-${esc(m.id)}" role="group" aria-label="${T('ink.mode')}"><span class="thumb"></span>${[false, true].map(on => `<button type="button" class="${on === m.share ? 'on' : ''}" aria-pressed="${on === m.share}" data-act="inkShare" data-arg="${esc(m.id)}:${on ? 1 : 0}">${T(on ? 'ink.share' : 'ink.order')}</button>`).join('')}</div>`;
    return `<div class="grp" data-row="m${esc(m.id)}"><div class="row"><div class="row-h"><div class="row-t"><div class="row-title"><span>${esc(nameOf(m.name))}</span></div><div class="row-d">${esc([nameOf(m.about), cost].filter(Boolean).join(' · '))}</div></div>${m.routes.length > 1 ? mode : ''}${btn(t('ink.edit'), 'inkGo', {arg: to || 'model-' + m.id})}</div></div>${m.routes.map((r, i) => routeRow(m, r, i, first)).join('')}</div>`;
  }
  // Who hears and who draws: of a choice, only who does it.
  const TOOLS = {voice: 'hears', picture: 'draws'};
  const canDo = (id, p) => d().kinds.some(k => k.kind === p.kind && k[TOOLS[id]]);
  function toolTab(id) {
    const m = d()[id];
    if (!m.routes.length) return empty('feather', t(d().providers.some(p => canDo(id, p)) ? 'ink.no_' + id : 'ink.nobody_' + id), d().providers.some(p => canDo(id, p)) ? btn(t('ink.choose'), 'inkGo', {arg: 'tool-' + id}) : newBtn());
    return modelCard({...m, id, name: {es: t('ink.' + id), en: t('ink.' + id)}, about: {es: '', en: ''}}, own() ? '' : t('ink.each_' + id, {n: price(Math.max(...m.routes.map(r => r.each)) * 1000)}), 'tool-' + id) + `<div class="note">${T('ink.text_' + id)}</div>`;
  }
  const TABS = {
    1: () => toolTab('voice'), 2: () => toolTab('picture'),
    0: () => !d().providers.length ? empty('feather', t('ink.empty'), newBtn()) : !d().models.length ? empty('feather', t('ink.no_choices'), btn(t('ink.new_model'), 'inkGo', {arg: 'model-new', icon: 'plus'}))
      : d().models.map(modelCard).join(''),
    3: () => !d().providers.length ? empty('feather', t('ink.empty'), newBtn()) : grp(d().providers.map(p => {
      const rests = p.keys.filter(k => k.rests != null).length;
      return row(p.name, [place(p.place), p.keeps_nothing && t('ink.keeps_nothing'), p.cap != null ? t('ink.spent_of', {a: spent(p.spent), b: money(p.cap)}) : p.spent ? spent(p.spent) : '', p.keys.length > 1 && t('ink.keys_n', {n: p.keys.length}), rests && t('ink.keys_rest', {n: rests})].filter(Boolean).join(' · '),
        btn(t('ink.edit'), 'inkGo', {arg: 'provider-' + p.id}), {id: p.id, badgeH: p.ready ? '' : chip(t('ink.no_key'), 'warn')}); })) + `<div class="note">${T(own() ? 'ink.any' : 'ink.asks_again')}</div>`,
    4: () => { const v = d(), over = v.cap != null && v.spent >= v.cap * 10000, P = data('plans')?.plans || [];
      const month = `<div class="row"><div class="row-h"><div class="row-t"><div class="row-title"><span>${T('ink.this_month')}</span></div><div class="row-d">${T(own() ? 'ink.cap_own' : 'ink.cap_text')}</div></div><span class="row-v num">${esc(v.cap != null ? t('size.of', {a: spent(v.spent), b: money(v.cap)}) : spent(v.spent))}</span>${btn(t(v.cap != null ? 'pay.change' : 'ink.set_cap'), 'inkCap')}</div>${v.cap != null ? bar(v.spent / (v.cap * 10000), over ? 'dang' : v.spent >= v.cap * 8000 ? 'warn' : '') : ''}</div>`;
      const each = row(t(own() ? 'ink.day_own' : 'ink.day'), v.day == null ? t('own.no_limit') : t(own() ? 'ink.answers_day' : 'ink.drops_day', {n: v.day}), btn(t('pay.change'), 'inkDay'));
      const pics = v.picture.routes.length ? row(t('ink.pictures_day'), v.pictures_day == null ? t('own.no_limit') : String(v.pictures_day), btn(t('pay.change'), 'inkPics')) : '';
      if (own()) return grp([month, each, pics].filter(Boolean));
      const now = p => planNow(p), at = p => '#/plan/' + encodeURIComponent(p.id), packs = P.filter(p => now(p).pack);
      return grp([month, each, pics].filter(Boolean)) + sec(t('ink.by_plan'), grp(P.filter(p => !thing(now(p))).map(p => row(planName(now(p).name), now(p).team ? t('ink.each_editor') : '', val(t('ink.drops', {n: now(p).drops || 0})), {href: at(p)}))))
        + sec(t('ink.packs'), packs.length ? grp(packs.map(p => row(planName(now(p).name), [t('ink.drops', {n: now(p).pack}), t('ink.costs_you', {price: money(Math.ceil(now(p).pack / 10))})].join(' · '), val(now(p).once == null ? t('plan.no_price') : money(now(p).once)), {href: at(p), badgeH: p.draft ? chip(t('plan.draft'), 'warn') : ''}))) : empty('feather', t('ink.no_packs'), btn(t('ink.new_pack'), 'newPlan', {arg: 'pack', icon: 'plus'}))); },
  };
  const newBtn = () => btn(t('ink.new_provider'), 'inkNew', {icon: 'plus'});

  // ---------- a provider ----------
  const kindOf = k => d().kinds.find(x => x.kind === k) || {name: '', url: '', needs_key: false};
  const inp = (k, v, label, a = '', bad) => `<span class="field ${bad ? 'bad' : ''}"><input data-k="${esc(k)}" id="k-${esc(k)}" value="${esc(v)}" aria-label="${T(label)}" autocomplete="off" autocapitalize="off" spellcheck="false" ${a}></span>`;
  const fl = (label, inner) => `<label class="fl"><span class="lbl">${T(label)}</span>${inner}</label>`;
  function providerForm(id, kind) {
    const p = id && provider(id), k = kindOf(p ? p.kind : kind);
    return p ? {id, kind: p.kind, name: p.name, url: p.url, place: p.place, keeps_nothing: p.keeps_nothing, cap: euros(p.cap), keep: p.keys.map(x => x.id), keys: ''}
      : {id: '', kind, name: k.name, url: '', place: k.place, keeps_nothing: false, cap: '', keep: [], keys: ''};
  }
  const providerOf = f => ({name: f.name.trim(), kind: f.kind, url: f.url.trim(), place: f.place, keeps_nothing: f.keeps_nothing, cap: cents(f.cap, 1) ?? null, keep: f.keep, keys: f.keys.trim() ? [f.keys.trim()] : []});
  function providerPage() {
    const f = form, k = kindOf(f.kind), o = f.id && provider(f.id), moved = o && f.url.trim() !== o.url && o.keys.length > 0;
    const noKey = k.needs_key && !f.keys.trim() && (moved || !f.keep.length), badCap = cents(f.cap, 1) === undefined, noUrl = !k.url && !f.url.trim();
    const pick = p => `<button type="button" class="btn sm" aria-pressed="${f.place === p}" data-act="inkPlace" data-arg="${p}">${esc(place(p))}</button>`;
    const kept = moved ? [] : (o?.keys || []).filter(x => f.keep.includes(x.id));
    return back() + top_(o ? o.name : t('ink.new_of', {name: k.name || t('ink.compat')}), btn(t('do.save'), 'inkSaveP', {v: 'pri', busy: S.busy.has('ink'), dis: !f.name.trim() || noKey || badCap || noUrl || (!!o && JSON.stringify(f) === was)}))
      + `<div class="grp"><div class="row"><div class="two">${fl('plan.name', inp('name', f.name, 'plan.name', 'maxlength="40"'))}${fl('own.url', inp('url', f.url, 'own.url', `maxlength="300" inputmode="url" placeholder="${esc(k.url || 'http' + '://192.168.1.40:1234/v1')}"`))}</div></div>`
      + `<div class="row"><span class="lbl">${T('ink.where')}</span><div class="tools">${['home', 'eu', 'other'].map(pick).join('')}</div></div>`
      + row(t('ink.keeps_nothing'), t('ink.keeps_text'), switchH(f.keeps_nothing, 'inkKeeps', '', t('ink.keeps_nothing'))) + '</div>'
      + sec(t('ink.keys'), grp([...kept.map(x => row('····' + x.end, x.rests != null ? t('ink.rests', {n: x.rests}) : '', btn(t('inv.remove'), 'inkKeyOut', {arg: x.id}), {id: 'k' + x.id})),
        `<div class="row">${fl(kept.length ? 'ink.another_key' : k.needs_key ? 'ink.key' : 'ink.key_maybe', inp('keys', f.keys, 'ink.key', 'type="password" maxlength="500" autocomplete="new-password"'))}<div class="note">${T(moved ? 'ink.moved' : 'ink.keys_text')}</div></div>`]))
      + sec(t('ink.cap_month'), grp([`<div class="row">${inp('cap', f.cap, 'ink.cap_month', `inputmode="decimal" placeholder="${T('own.no_limit')}"`, badCap)}</div>`]))
      + (o ? sec(t('ink.its_models'), grp([row(has[f.id] ? t('ink.models_n', {n: has[f.id].length}) : t('ink.try_text'), (has[f.id] || []).slice(0, 12).join(', '), btn(t('ink.try'), 'inkTry', {arg: f.id, busy: S.busy.has('try'), dis: JSON.stringify(f) !== was}))]))
        + grp([row(t('one.delete'), t('ink.delete_text'), btn(t('one.delete_do'), 'inkDropP', {v: 'dan'}))]) : '');
  }

  // ---------- a choice ----------
  const line = p => ({provider: p, model: '', in: '', cached: '', out: '', weight: '1'});
  function modelForm(id) {
    const m = id && d().models.find(m => m.id === id);
    return m ? {id, es: m.name.es, en: m.name.en, aboutEs: m.about.es, aboutEn: m.about.en, sees: m.sees, share: m.share, context: String(m.context), routes: m.routes.map(r => ({provider: r.provider, model: r.model, in: typedPrice(r.price_in), cached: typedPrice(r.price_cached), out: typedPrice(r.price_out), weight: String(r.weight)}))}
      : {id: '', es: '', en: '', aboutEs: '', aboutEn: '', sees: false, share: false, context: '', routes: [line(d().providers[0]?.id)]};
  }
  const free = r => provider(r.provider)?.place === 'home';
  const modelOf = f => ({id: f.id, name: {es: f.es.trim(), en: f.en.trim()}, about: {es: f.aboutEs.trim(), en: f.aboutEn.trim()}, share: f.share, sees: f.sees, context: /^\d{4,8}$/.test(f.context.trim()) ? +f.context : 0,
    routes: f.routes.map(r => ({provider: r.provider, model: r.model.trim(), weight: whole(r.weight, 0, 1000) ?? 0, price_in: micros(r.in) ?? 0, price_cached: micros(r.cached) ?? null, price_out: micros(r.out) ?? 0}))});
  const need = (r, k) => micros(r[k]) === undefined || (k !== 'cached' && micros(r[k]) === null && !free(r) && !own());
  function modelPage() {
    const f = form, o = f.id && d().models.find(m => m.id === f.id), v = modelOf(f), ctx = v.context >= 1000 && v.context <= 1e7;
    const bad = !v.name.es || !v.name.en || !ctx || !f.routes.length || f.routes.some(r => !r.model.trim() || ['in', 'cached', 'out'].some(k => need(r, k)) || (f.share && whole(r.weight, 0, 1000) === null)) || (f.share && !v.routes.some(r => r.weight));
    const one = (r, i) => `<div class="row" data-row="r${i}"><div class="tools">${select(provider(r.provider)?.name || '?', 'inkWho', 'inkWho' + i, t('ink.provider')).replace('data-act="inkWho"', `data-act="inkWho" data-arg="${i}"`)}${inp(i + '.model', r.model, 'ink.model', `maxlength="120" list="l${i}" placeholder="${T('ink.model')}"`)}<datalist id="l${i}">${(has[r.provider] || []).map(m => `<option value="${esc(m)}"></option>`).join('')}</datalist>
      ${i ? `<button type="button" class="ib" data-act="inkUp" data-arg="${i}" aria-label="${T('ink.up')}" title="${T('ink.up')}">${ic('arrow-up')}</button>` : ''}${f.routes.length > 1 ? `<button type="button" class="ib" data-act="inkOut" data-arg="${i}" aria-label="${T('inv.remove')}" title="${T('inv.remove')}">${ic('x')}</button>` : ''}</div>
      <div class="four">${[['in', 'ink.price_in'], ['cached', 'ink.price_cached'], ['out', 'ink.price_out']].map(([k, l]) => fl(l, inp(`${i}.${k}`, r[k], l, `inputmode="decimal" placeholder="${k === 'cached' ? T('ink.same') : '0'}"`, r[k].trim() && need(r, k)))).join('')}${f.share ? fl('ink.weight', inp(i + '.weight', r.weight, 'ink.weight', 'inputmode="numeric" maxlength="4"')) : ''}</div></div>`;
    return back() + top_(o ? nameOf(o.name) : t('ink.new_model'), btn(t('do.save'), 'inkSaveM', {v: 'pri', busy: S.busy.has('ink'), dis: bad || (!!o && JSON.stringify(f) === was)}))
      + sec(t('plan.name'), `<div class="grp"><div class="row"><div class="two">${fl('plan.es', inp('es', f.es, 'plan.es', `maxlength="30" placeholder="Rápida"`))}${fl('plan.en', inp('en', f.en, 'plan.en', `maxlength="30" placeholder="Fast"`))}</div></div></div>`)
      + sec(t('plan.about'), `<div class="grp"><div class="row"><div class="two">${fl('plan.es', inp('aboutEs', f.aboutEs, 'plan.es', 'maxlength="80"'))}${fl('plan.en', inp('aboutEn', f.aboutEn, 'plan.en', 'maxlength="80"'))}</div></div></div>`)
      + sec(t('ink.who'), grp([...f.routes.map(one), `<div class="row"><div class="tools">${btn(t('ink.add_route'), 'inkAdd', {v: 'sm', icon: 'plus'})}</div><div class="note">${T('ink.prices_text')}</div></div>`]))
      + grp([row(t('ink.share'), t('ink.share_text'), switchH(f.share, 'inkFlag', 'share', t('ink.share'))), row(t('ink.sees'), '', switchH(f.sees, 'inkFlag', 'sees', t('ink.sees'))),
        `<div class="row"><div class="two">${fl('ink.context', inp('context', f.context, 'ink.context', 'inputmode="numeric" maxlength="8" placeholder="128000"', f.context.trim() && !ctx))}</div></div>`])
      + (o ? grp([row(t('one.delete'), '', btn(t('one.delete_do'), 'inkDropM', {v: 'dan'}))]) : '');
  }

  // ---------- who hears, who draws ----------
  const toolLine = p => ({provider: p, model: '', each: '', weight: '1'});
  function toolForm(id) {
    const m = d()[id], p = d().providers.find(p => canDo(id, p));
    return {tool: id, share: m.share, routes: m.routes.length ? m.routes.map(r => ({provider: r.provider, model: r.model, each: typedPrice(r.each), weight: String(r.weight)})) : [toolLine(p?.id)]};
  }
  const toolOf = f => ({share: f.share, routes: f.routes.map(r => ({provider: r.provider, model: r.model.trim(), weight: whole(r.weight, 0, 1000) ?? 0, each: micros(r.each) ?? 0}))});
  function toolPage() {
    const f = form, id = f.tool, o = d()[id], v = toolOf(f), wrong = r => micros(r.each) === undefined || (micros(r.each) === null && !free(r) && !own());
    const bad = f.routes.some(r => !provider(r.provider) || !r.model.trim() || wrong(r)) || (f.share && !v.routes.some(r => r.weight));
    const one = (r, i) => `<div class="row" data-row="r${i}"><div class="tools">${select(provider(r.provider)?.name || '?', 'inkWho', 'inkWho' + i, t('ink.provider')).replace('data-act="inkWho"', `data-act="inkWho" data-arg="${i}"`)}${inp(i + '.model', r.model, 'ink.model', `maxlength="120" placeholder="${T('ink.model')}"`)}
      ${i ? `<button type="button" class="ib" data-act="inkUp" data-arg="${i}" aria-label="${T('ink.up')}" title="${T('ink.up')}">${ic('arrow-up')}</button>` : ''}${f.routes.length > 1 ? `<button type="button" class="ib" data-act="inkOut" data-arg="${i}" aria-label="${T('inv.remove')}" title="${T('inv.remove')}">${ic('x')}</button>` : ''}</div>
      <div class="four">${fl('ink.price_' + id, inp(i + '.each', r.each, 'ink.price_' + id, 'inputmode="decimal" placeholder="0"', r.each.trim() && wrong(r)))}${f.share ? fl('ink.weight', inp(i + '.weight', r.weight, 'ink.weight', 'inputmode="numeric" maxlength="4"')) : ''}</div></div>`;
    return back() + top_(t('ink.' + id), btn(t('do.save'), 'inkSaveT', {v: 'pri', busy: S.busy.has('ink'), dis: bad || (o.routes.length > 0 && JSON.stringify(f) === was)}))
      + sec(t('ink.who'), grp([...f.routes.map(one), `<div class="row"><div class="tools">${btn(t('ink.add_route'), 'inkAdd', {v: 'sm', icon: 'plus'})}</div><div class="note">${T('ink.help_' + id)}</div></div>`]))
      + grp([row(t('ink.share'), t('ink.share_text'), switchH(f.share, 'inkFlag', 'share', t('ink.share')))])
      + (o.routes.length ? grp([row(t('one.delete'), '', btn(t('one.delete_do'), 'inkDropT', {v: 'dan'}))]) : '');
  }

  V.ink = () => {
    if (!d()) return top_(t(own() ? 'ink.own' : 'nav.ink')) + (S.d.ink?.st === 'error' ? failed() : skeleton(4));
    const [what, id = ''] = S.arg ? [S.arg.slice(0, S.arg.indexOf('-')), S.arg.slice(S.arg.indexOf('-') + 1)] : [''];
    if (what && S0 !== S.arg && !(what === 'tool' && !TOOLS[id])) {
      form = what === 'tool' ? toolForm(id) : what === 'model' ? modelForm(id === 'new' ? '' : id) : providerForm(what === 'provider' ? id : '', id);
      was = JSON.stringify(form); S0 = S.arg;
      if (what === 'model') for (const p of d().providers) ask1(p.id);
    }
    if (!what) S0 = '';
    const gone = what === 'tool' ? !TOOLS[id] : what === 'model' && id !== 'new' && !d().models.some(m => m.id === id) || what === 'provider' && !provider(id);
    if (gone) return back() + empty('feather', t('ink.gone'));
    if (what) return what === 'tool' ? toolPage() : what === 'model' ? modelPage() : providerPage();
    const v = d(), right = v.models.length || v.voice.routes.length || v.picture.routes.length || v.on ? `<span class="note">${T(v.on ? 'ink.on' : 'ink.off')}</span>` + switchH(v.on, 'inkOn', '', t('ink.on'), S.busy.has('ink')) : '';
    const more = S.inkT === 0 && v.models.length ? btn(t('ink.new_model'), 'inkGo', {arg: 'model-new', icon: 'plus'}) : S.inkT === 3 && v.providers.length ? newBtn() : '';
    return top_(t(own() ? 'ink.own' : 'nav.ink'), right) + `<div class="bar2">${seg('inkT', [[t('ink.models')], [t('ink.voice')], [t('ink.picture')], [t('ink.providers')], [t(own() ? 'ink.limits' : 'ink.ink')]], S.inkT)}${more}</div>` + TABS[S.inkT]();
  };

  // ---------- actions ----------
  async function ask1(id) { // quietly: only to help who writes
    if (has[id]) return;
    try { has[id] = (await call('GET', `/providers/${encodeURIComponent(id)}/models`)).models || []; if (S.route === 'ink') render(); } catch { /* it is typed by hand */ }
  }
  const number = (icon, title, text, label, now, attrs, send) => BILL.oneField(icon, title, text, label, `${attrs} autocomplete="off" value="${esc(now ?? '')}" placeholder="${T('own.no_limit')}"`, send);
  const limits = (patch, s) => { const v = d(); return put('PUT', '', {on: v.on, cap: v.cap, day: v.day, pictures_day: v.pictures_day, ...patch}, s).then(() => toast(t('own.saved'))); };
  const models = (f, s) => put('PUT', '/models', f(d().models.map(({routes, ...m}) => ({...m, routes: routes.map(({rests, ...r}) => r)}))), s);
  const swap = (i, j) => { const R = form.routes; [R[i], R[j]] = [R[j], R[i]]; };
  Object.assign(ACT, {
    inkGo: a => go('ink/' + a),
    inkOn() { const on = !d().on; ask({icon: 'feather', key: 1, title: t(on ? 'ink.ask_on' : 'ink.ask_off'), text: t(!on ? 'ink.ask_off_text' : own() ? 'ink.ask_on_own' : 'ink.ask_on_text'), ok: t(on ? 'pay.turn_on' : 'pay.turn_off'), run: s => limits({on}, s)}); },
    inkShare(a) { const [id, on] = a.split(':'), share = on === '1', m = d().models.find(m => m.id === id);
      if (m.share !== share) run('ink', () => models(L => L.map(m => m.id === id ? {...m, share, routes: share && !m.routes.some(r => r.weight) ? m.routes.map(r => ({...r, weight: 1})) : m.routes} : m))); },
    inkCap: () => number('credit-card', t('ink.cap_month'), t(own() ? 'ink.cap_own' : 'ink.cap_text'), t('ink.euros'), euros(d().cap), 'inputmode="decimal"', (v, s) => { const c = cents(v, 1); if (c === undefined) throw new Fail('ink_cap'); return limits({cap: c}, s); }),
    inkDay: () => number('users', t(own() ? 'ink.day_own' : 'ink.day'), t(own() ? 'ink.day_own_text' : 'ink.day_text'), t(own() ? 'ink.answers' : 'ink.drops_word'), d().day, 'inputmode="numeric" maxlength="5"', (v, s) => { const n = v ? whole(v, 1, 99999) : null; if (v && n === null) throw new Fail('ink_limits'); return limits({day: n}, s); }),
    inkPics: () => number('users', t('ink.pictures_day'), t('ink.pictures_text'), t('ink.picture'), d().pictures_day, 'inputmode="numeric" maxlength="5"', (v, s) => { const n = v ? whole(v, 1, 99999) : null; if (v && n === null) throw new Fail('ink_limits'); return limits({pictures_day: n}, s); }),
    inkNew(_, b) { showMenu(b, d().kinds.map(k => ({k: k.kind, t: k.name || t('ink.compat')})), i => go('ink/new-' + i.k)); },
    inkPlace(p) { form.place = p; render(); },
    inkKeeps() { form.keeps_nothing = !form.keeps_nothing; render(); },
    inkKeyOut(id) { form.keep = form.keep.filter(k => k !== id); render(); },
    inkSaveP: () => run('ink', async () => {
      const f = form, v = await put(f.id ? 'PUT' : 'POST', '/providers' + (f.id ? '/' + encodeURIComponent(f.id) : ''), providerOf(f)), id = f.id || v.providers.at(-1).id;
      delete has[id]; toast(t('own.saved')); S0 = '';
      if (S.route === 'ink') { S.inkT = 3; go('ink/provider-' + id); if (S.arg === 'provider-' + id) render(); }
      ACT.inkTry(id); }),
    inkTry: id => run('try', async () => { has[id] = (await call('GET', `/providers/${encodeURIComponent(id)}/models`)).models || []; }),
    inkDropP() { const p = provider(form.id); ask({icon: 'trash-2', dang: 1, key: 1, title: t('plan.delete', {name: p.name}), text: t('ink.delete_text'), ok: t('one.delete'), run: async s => { await put('DELETE', '/providers/' + encodeURIComponent(p.id), {}, s); go('ink'); toast(t('ink.deleted')); }}); },
    inkFlag(k) { form[k] = !form[k]; render(); },
    inkWho(i, b) { showMenu(b, d().providers.filter(p => !form.tool || canDo(form.tool, p)).map(p => ({id: p.id, t: p.name, on: p.id === form.routes[i].provider})), x => { form.routes[i].provider = x.id; ask1(x.id); render(); }); },
    inkAdd() { if (form.tool) form.routes.push(toolLine(form.routes.at(-1).provider)); else form.routes.push(line(d().providers.find(p => !form.routes.some(r => r.provider === p.id))?.id || d().providers[0].id)); render(); },
    inkOut(i) { form.routes.splice(+i, 1); render(); },
    inkUp(i) { swap(+i, +i - 1); render(); },
    inkSaveM: () => run('ink', async () => { const f = form, m = modelOf(f); await models(L => f.id ? L.map(x => x.id === f.id ? m : x) : [...L, m]); S.inkT = 0; go('ink'); toast(t('own.saved')); }),
    inkSaveT: () => run('ink', async () => { const id = form.tool; await put('PUT', '/tools/' + id, toolOf(form)); S.inkT = id === 'voice' ? 1 : 2; go('ink'); toast(t('own.saved')); }),
    inkDropT() { const id = form.tool; ask({icon: 'trash-2', dang: 1, key: 1, title: t('plan.delete', {name: t('ink.' + id)}), text: t('plan.delete_text'), ok: t('one.delete'), run: async s => { await put('PUT', '/tools/' + id, {share: false, routes: []}, s); go('ink'); toast(t('ink.deleted')); }}); },
    inkDropM() { const f = form; ask({icon: 'trash-2', dang: 1, key: 1, title: t('plan.delete', {name: nameOf(f)}), text: t('plan.delete_text'), ok: t('one.delete'), run: async s => { await models(L => L.filter(m => m.id !== f.id), s); go('ink'); toast(t('ink.deleted')); }}); },
  });
  const at = k => { const [i, f] = k.split('.'); return f ? [form.routes[i], f] : [form, k]; };
  function typed(i) { if (!form) return; const [o, k] = at(i.dataset.k); if (o) o[k] = i.value; render(); }
  // A field already typed in does not follow its attribute.
  function after(v) { for (const i of $$('[data-k]', v)) { const [o, k] = at(i.dataset.k); if (o && i.value !== o[k]) i.value = o[k]; } }
  const log = a => t({on: 'ink.log_on', off: 'ink.log_off', models: 'ink.log_models', provider: 'ink.log_provider', provider_gone: 'ink.log_gone'}[a.what] || 'log.other', a);
  return {typed, after, log, needs: () => own() ? ['ink', 'own'] : ['ink', 'plans', 'overview']};
})();
