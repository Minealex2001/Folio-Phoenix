// A browser and a computer with the same notebook, against a real server:
// node sync.cjs <folder with check.js…> <folio-cloud> <peer>
const { chromium } = require('playwright');
const { spawn } = require('child_process');
const http = require('http'), net = require('net'), fs = require('fs'), os = require('os'), path = require('path'), crypto = require('crypto'), readline = require('readline');
const [dir, serverExe, peerExe] = process.argv.slice(2);
const types = { '.html': 'text/html', '.js': 'text/javascript', '.wasm': 'application/wasm' };
const data = fs.mkdtempSync(path.join(os.tmpdir(), 'folio-web-check-'));
const children = [];
const log = []; // the browser's, shown if something fails
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const lines = (exe, args, env = {}) => {
  const c = spawn(exe, args, { stdio: ['pipe', 'pipe', 'inherit'], env: { ...process.env, ...env } });
  children.push(c);
  const all = [], waiting = [];
  readline.createInterface({ input: c.stdout }).on('line', (l) => (waiting.length ? waiting.shift()(l) : all.push(l)));
  c.on('exit', (n) => waiting.forEach((w) => w(`{"error":"${path.basename(exe)} ended: ${n}"}`)));
  return { next: () => (all.length ? Promise.resolve(all.shift()) : new Promise((r) => waiting.push(r))), say: (o) => c.stdin.write(JSON.stringify(o) + '\n') };
};

(async () => {
  const server = lines(serverExe, ['--dev', '--listen', '127.0.0.1:0', '--data-dir', data]);
  let port = 0;
  while (!port) port = Number(/listening on .*:(\d+)/.exec(await server.next())?.[1] || 0);

  // The page and the server at one address, as they will be. `cut`: the browser has no connection.
  let cut = false;
  const sockets = new Set();
  const front = http.createServer((q, r) => {
    const f = path.join(dir, path.basename(q.url === '/' ? 'index.html' : q.url));
    if (q.method === 'GET' && types[path.extname(f)] && fs.existsSync(f)) return r.writeHead(200, { 'content-type': types[path.extname(f)] }).end(fs.readFileSync(f));
    if (cut) return q.socket.destroy();
    q.pipe(http.request({ port, host: '127.0.0.1', path: q.url, method: q.method, headers: q.headers }, (a) => { r.writeHead(a.statusCode, a.headers); a.pipe(r); }).on('error', () => r.destroy()));
  });
  front.on('upgrade', (q, s, head) => {
    if (cut) return s.destroy();
    const up = net.connect(port, '127.0.0.1', () => {
      up.write(`${q.method} ${q.url} HTTP/1.1\r\n` + Object.entries(q.headers).map(([k, v]) => `${k}: ${v}\r\n`).join('') + '\r\n');
      up.write(head);
      s.pipe(up).pipe(s);
    });
    sockets.add(s);
    for (const [a, b] of [[s, up], [up, s]]) a.on('error', () => b.destroy()).on('close', () => { b.destroy(); sockets.delete(s); });
  });
  await new Promise((r) => front.listen(0, '127.0.0.1', r));
  const base = `http://127.0.0.1:${front.address().port}`;

  const password = crypto.randomBytes(12).toString('hex'), email = 'someone@example.test';
  const peer = lines(peerExe, [`http://127.0.0.1:${port}`, email], { FOLIO_CHECK_PASSWORD: password });
  const computer = async (o) => {
    peer.say(o);
    const a = JSON.parse(await peer.next());
    if (a.error) throw new Error(a.error);
    return a;
  };
  const ready = JSON.parse(await peer.next());
  if (!ready.ready) throw new Error(ready.error);

  const b = await chromium.launch();
  const page = await b.newPage();
  page.on('pageerror', (e) => console.log('page:', e.message));
  page.on('console', (m) => log.push(m.text()));
  await page.goto(base);
  const order = async (o) => {
    const r = await page.evaluate((o) => new Promise((done) => {
      const w = (window.w ??= new Worker('worker.js', { type: 'module' }));
      w.onerror = (e) => done({ error: e.message || 'the worker did not start' });
      w.onmessage = (m) => done(m.data);
      w.postMessage({ order: o });
    }), o);
    if (r.error) throw new Error(r.error);
    return r.ok;
  };
  const same = async (what, blocks) => {
    const t = Date.now();
    for (let last; ; await sleep(20)) {
      const [x, y] = [await computer({ dump: true }), await order({ dump: true })];
      last = JSON.stringify([x.blocks, y]);
      if (y.picture && JSON.stringify(x.blocks) === JSON.stringify(y.blocks) && Object.entries(blocks).every(([k, v]) => x.blocks[k] === v)) break;
      if (Date.now() - t > 20000) throw new Error(`${what}: not the same: ${last}`);
    }
    console.log(`${what}: the same in ${Date.now() - t} ms`);
  };

  const first = ready.ready;
  let t = Date.now();
  await order({ enter: [base, email, password] });
  console.log(`signed in and with the notebook in ${Date.now() - t} ms`);
  await same('what there was, and its picture', { [first]: 'from the computer' });
  await order({ edit: [first, 'from the browser'] });
  await same('browser to computer', { [first]: 'from the browser' });
  await computer({ edit: [first, 'and back'] });
  await same('computer to browser', { [first]: 'and back' });

  // Both write while the browser has no connection.
  cut = true;
  sockets.forEach((s) => s.destroy());
  await order({ add: ['w1', 'written with no connection'] });
  await computer({ add: ['c1', 'meanwhile, here'] });
  await computer({ edit: [first, 'changed here'] });
  await sleep(1500);
  if ((await computer({ dump: true })).blocks.w1) throw new Error('the connection was not cut');
  await order({ add: ['w2', 'more'] });
  cut = false;
  await same('after a cut', { [first]: 'changed here', w1: 'written with no connection', c1: 'meanwhile, here', w2: 'more' });

  // The tab is closed and opened again: what it had is there, and what it missed comes.
  await order({ add: ['w3', 'last words'] });
  await page.reload();
  await computer({ add: ['c2', 'while it was closed'] });
  for (let i = 0; ; i++) {
    try { await order({ enter: [base, email, password] }); break; } catch (e) {
      if (i === 20 || !/browser's storage/.test(e.message)) throw e;
      await sleep(100);
    }
  }
  await same('after closing the tab', { w3: 'last words', c2: 'while it was closed' });
  await b.close();
  console.log('ok');
})().then(() => 0, (e) => { console.error(log.slice(-40).join('\n')); console.error('FAILED', e.message); return 1; }).then((n) => {
  children.forEach((c) => c.kill());
  fs.rmSync(data, { recursive: true, force: true });
  process.exit(n);
});
