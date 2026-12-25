import init, { step, order } from './check.js';
onmessage = async (m) => {
  try {
    await init();
    if (m.data.order) postMessage({ ok: JSON.parse(await order(JSON.stringify(m.data.order))) });
    else postMessage({ ok: await step(...m.data, (n) => postMessage({ tick: n })) });
  } catch (e) {
    postMessage({ error: String(e?.stack || e) });
  }
};
