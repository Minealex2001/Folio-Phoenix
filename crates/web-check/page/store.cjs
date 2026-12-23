// The store in Chromium: node store.cjs <folder with check.js, check_bg.wasm, index.html, worker.js>
const { chromium } = require('playwright');
const http = require('http'), fs = require('fs'), path = require('path'), crypto = require('crypto');
const dir = process.argv[2];
const types = { '.html': 'text/html', '.js': 'text/javascript', '.wasm': 'application/wasm' };
const server = http.createServer((q, r) => {
  const f = path.join(dir, path.basename(q.url === '/' ? 'index.html' : q.url));
  if (!fs.existsSync(f)) return r.writeHead(404).end();
  r.writeHead(200, { 'content-type': types[path.extname(f)] || 'text/plain' }).end(fs.readFileSync(f));
});
const fail = (why) => { throw new Error(why); };

(async () => {
  await new Promise((r) => server.listen(0, '127.0.0.1', r));
  const url = `http://127.0.0.1:${server.address().port}/`;
  const browser = await chromium.launch();
  const context = await browser.newContext();
  const open = async () => {
    const page = await context.newPage();
    page.on('pageerror', (e) => console.log('page:', e.message));
    await page.goto(url);
    return page;
  };
  const password = crypto.randomBytes(12).toString('hex');
  // One step, in a worker of its own. `kill`: end the worker after that many ticks and answer the last one.
  const step = (page, name, kill = 0) => page.evaluate(([name, password, kill]) => new Promise((done) => {
    const w = new Worker('worker.js', { type: 'module' });
    const end = (v) => { w.terminate(); done(v); };
    w.onerror = (e) => end({ error: e.message || 'the worker did not start' });
    w.onmessage = ({ data }) => {
      if (data.tick === undefined) end(data);
      else if (kill && data.tick >= kill) end({ ok: data.tick });
    };
    w.postMessage([name, password]);
  }), [name, password, kill]);
  const must = async (page, name, kill) => {
    // The browser takes a moment to let go of the files of a worker that has ended.
    for (let i = 0; ; i++) {
      const r = await step(page, name, kill);
      if (!r.error) { console.log(`${name}: ${r.ok}`); return r.ok; }
      if (i === 20 || !/browser's storage/.test(r.error)) fail(`${name}: ${r.error}`);
      await page.waitForTimeout(100);
    }
  };

  let page = await open();
  await must(page, 'make');
  await page.reload();
  await must(page, 'again');

  // Killed while it writes: everything it said was written is there.
  for (const n of [3, 40, 95]) {
    const last = await must(page, 'write', n);
    const got = Number(await must(page, 'after'));
    if (got < last) fail(`it said ${last} and kept ${got}`);
  }

  // Two tabs: the second one is told, and nothing breaks.
  const busy = page.evaluate((password) => new Promise((done) => {
    const w = (window.busy = new Worker('worker.js', { type: 'module' }));
    w.onmessage = ({ data }) => done(data);
    w.postMessage(['write', password]);
  }), password);
  if ((await busy).error) fail((await busy).error);
  const second = await open();
  const r = await step(second, 'again');
  if (!/browser's storage/.test(r.error || '')) fail(`a second tab: ${JSON.stringify(r)}`);
  console.log('second tab:', r.error.split('\n')[0]);
  await page.close();
  await must(second, 'after');

  // What is on the disk says nothing.
  const seen = await second.evaluate(async (password) => {
    const words = ['zanahoria', 'berenjena', 'calabac', 'tick ', password];
    let files = 0, bytes = 0;
    const found = [];
    const walk = async (d) => {
      for await (const h of d.values()) {
        if (h.kind === 'directory') { await walk(h); continue; }
        const t = await (await h.getFile()).text();
        files++, bytes += t.length;
        found.push(...words.filter((w) => t.includes(w)));
      }
    };
    await walk(await navigator.storage.getDirectory());
    return { files, bytes, found };
  }, password);
  if (seen.bytes < 1e6 || seen.found.length) fail(`on the disk: ${JSON.stringify(seen).replaceAll(password, 'the password')}`);
  console.log(`nothing readable in ${seen.files} files`);
  await browser.close();
  server.close();
  console.log('ok');
})().catch((e) => { console.error('FAILED', e.message); process.exit(1); });
