// Only run in the disposable Windows smoke-test job, against its own WebView2.
import assert from 'node:assert/strict';
import { existsSync, readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { setTimeout as sleep } from 'node:timers/promises';
import { once } from 'node:events';

assert.equal(process.env.RUNNER_ENVIRONMENT, 'github-hosted');
const ini = join(process.env.USERPROFILE, '.wslconfig');
const yaml = join(process.env.LOCALAPPDATA, 'wslc', 'settings.yaml');
async function until(probe, description) {
  for (let i = 0; i < 100; i++) {
    const result = await probe();
    if (result) return result;
    await sleep(150);
  }
  throw Error(`Timed out waiting for ${description}`);
}
let diagnosis;
const page = await until(async () => {
  try {
    const res = await fetch('http://127.0.0.1:19222/json/list');
    const targets = await res.json();
    const info = JSON.stringify(targets.map(t => [t.type, t.url.split('?')[0]]));
    if (info !== diagnosis) console.log('WebView2 targets:', diagnosis = info);
    return targets.find(p => p.webSocketDebuggerUrl && /^https?:\/\/tauri\.localhost(?:\/|$)/.test(p.url));
  } catch (err) {
    const info = String(err.cause?.code || err.message);
    if (info !== diagnosis) console.log('WebView2 connection:', diagnosis = info);
    return false;
  }
}, 'the packaged WebView2 page');
const socket = new WebSocket(page.webSocketDebuggerUrl);
await once(socket, 'open');
let sequence = 0;
async function evaluate(expression) {
  const id = ++sequence;
  const response = once(socket, 'message', { signal: AbortSignal.timeout(5000) });
  socket.send(JSON.stringify({ id, method: 'Runtime.evaluate', params: { expression, returnByValue: true } }));
  const [message] = await response;
  const data = JSON.parse(message.data);
  assert.equal(data.id, id);
  assert.ok(!data.error && !data.result.exceptionDetails, `Evaluation failed: ${expression}`);
  return data.result.result.value;
}
const wait = expr => until(() => evaluate(expr), expr);
const click = label => wait(`(() => {
  const button = [...document.querySelectorAll('button:not(:disabled)')].find(b => b.textContent.trim() === ${JSON.stringify(label)});
  if (!button) return false;
  button.click(); return true;
})()`);
async function edit(text) {
  await evaluate(`(() => {
    const box = document.querySelector('#wsl');
    Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, 'value').set.call(box, ${JSON.stringify(text)});
    box.dispatchEvent(new Event('input', { bubbles: true }));
  })()`);
}
try {
  await wait(`!!document.querySelector('[aria-label="WSL Idle State"]') && !document.body.innerText.includes('Load Sample Snapshot')`);
  console.log('Native dashboard is idle');
  if (process.argv[2] === 'edit') {
    assert.ok(!existsSync(ini) && !existsSync(yaml));
    await click('Configuration');
    await wait(`!!document.querySelector('#wsl:enabled') && !!document.querySelector('#wslc:enabled')`);
    await edit('[wsl2]\nmemory=2GB\n');
    await click('Create file');
    await wait(`document.body.innerText.includes('Saved')`);
    assert.match(readFileSync(ini, 'utf8'), /memory=2GB/);
    assert.ok(!existsSync(yaml));
    await click('Close');
    await wait(`!document.querySelector('dialog[open]')`);
    const fixture = '\uFEFF# preserve\r\n[wsl2]\r\nswap=0\r\nmemory=2GB\r\n';
    writeFileSync(ini, fixture);
    await click('Configuration');
    await wait(`document.querySelector('#wsl:enabled')?.value.includes('swap=0')`);
    await edit('# preserve\n[wsl2]\nswap=0\nmemory=3GB\n');
    await click('Save');
    await wait(`document.body.innerText.includes('Saved')`);
    assert.equal(readFileSync(ini, 'utf8'), fixture.replace('2GB','3GB'));
    await edit('[wsl2]\nmemory=4GB\n');
    writeFileSync(ini, '# external\r\n');
    await click('Save');
    await wait(`document.body.innerText.includes('changed on disk')`);
    assert.equal(readFileSync(ini, 'utf8'), '# external\r\n');
    await click('Reload'); await click('Cancel');
    await click('Close'); await click('Keep editing');
    assert.match(await evaluate(`document.querySelector('#wsl').value`), /memory=4GB/);
    await click('Close'); await click('Discard and close');
    await wait(`!document.querySelector('dialog[open]')`);
    assert.ok(!existsSync(yaml));
    console.log('Offline create, BOM/CRLF, conflict and discard checks passed');
  }
} finally { socket.close(); }
