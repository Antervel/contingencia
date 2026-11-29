// Headless browser flow for the test SSL terminator (Epic 3, tickets E3-02 / E3-07 / E3-09).
// Scenarios:
//   SCENARIO=send_ok : login -> compose -> fill -> Send -> poll result (E3-07)
//   SCENARIO=restart : login -> compose -> fill half-written message -> wait ->
//                      (external restart of the webmail container) -> poll state (E3-09)
// Driven by env: SCENARIO, RC_USER, RC_PASS, RC_TO, RC_SUBJECT, RC_BODY, IMAP_WAIT (seconds).
import { createRequire } from 'module';
const require = createRequire(import.meta.url);
const { chromium } = require('playwright');

const base = 'https://terminator/';
const scenario = process.env.SCENARIO || 'send_ok';
const RC_USER = process.env.RC_USER || 'alice@client.test';
const RC_PASS = process.env.RC_PASS || 'alice-pass';
const RC_TO = process.env.RC_TO || 'friend@outside.test';
const RC_SUBJECT = process.env.RC_SUBJECT || 'E3-07 browser send test';
const RC_BODY = process.env.RC_BODY || 'hello from browser';
const IMAP_WAIT = parseInt(process.env.IMAP_WAIT || '0', 10);
const ATTACH = process.env.ATTACH || '';

const results = [];
const log = (name, obj) => { results.push({ name, ...obj }); console.log(`RESULT ${name} ${JSON.stringify(obj)}`); };
const visibleText = async () => {
  try { return await page.evaluate(() => (document.body ? document.body.innerText : '')); }
  catch (e) { return '<navigation in progress>'; }
};

const browser = await chromium.launch();
const context = await browser.newContext({ ignoreHTTPSErrors: true });
const page = await context.newPage();
const consoleMessages = [];
page.on('console', (msg) => consoleMessages.push({ type: msg.type(), text: msg.text() }));
page.on('pageerror', (err) => consoleMessages.push({ type: 'pageerror', text: String(err) }));
page.on('requestfailed', (req) =>
  consoleMessages.push({ type: 'requestfailed', text: `${req.method()} ${req.url()} ${req.failure()?.errorText}` }),
);

await page.goto(base, { waitUntil: 'domcontentloaded' });
await page.waitForTimeout(3000);
log('after_goto', { url: page.url(), title: await page.title(), status: '200' });

await page.fill('#rcmloginuser', RC_USER);
await page.fill('#rcmloginpwd', RC_PASS);
await page.click('#rcmloginsubmit');
await page.waitForURL(/rc=|\?\_task=mail/, { timeout: 20000 }).catch(() => {});
await page.waitForTimeout(4000);
log('after_login', { url: page.url(), text: (await visibleText()).slice(0, 800) });

const gotoCompose = async () => {
  await page.goto(`${base}?_task=mail&_action=compose`, { waitUntil: 'domcontentloaded' });
  await page.waitForTimeout(3000);
};

const fillCompose = async () => {
  try { await page.selectOption('#_from', { label: RC_USER }); } catch (e) { console.log('select _from failed', String(e)); }
  try { await page.fill('#_to', RC_TO); } catch (e) { console.log('fill _to failed', String(e)); }
  try { await page.fill('#compose-subject', RC_SUBJECT); } catch (e) { console.log('fill _subject failed', String(e)); }
  try { await page.fill('#composebody', RC_BODY); } catch (e) { console.log('fill body failed', String(e)); }
  if (ATTACH) { try { await page.setInputFiles('#uploadformInput', ATTACH); } catch (e) { console.log('attach failed', String(e)); } }
  await page.waitForTimeout(1500);
};

if (scenario === 'restart') {
  await gotoCompose();
  await fillCompose();
  log('after_compose', { url: page.url(), text: (await visibleText()).slice(0, 1500) });

  const waitSec = IMAP_WAIT || 60;
  console.log(`waiting ${waitSec}s for external webmail restart...`);
  await page.waitForTimeout(waitSec * 1000);

  log('after_restart_wait', { url: page.url(), text: (await visibleText()).slice(0, 1500) });

  try {
    await page.fill('#composebody', RC_BODY + ' after-restart');
    await page.click('#rcmbtn112');
    let sentOk = false; let errorText = null; let seconds = 0;
    const start = Date.now();
    while (Date.now() - start < 25000) {
      await page.waitForTimeout(1000);
      const t = await visibleText();
      if (t.includes('Message sent successfully')) { sentOk = true; break; }
      if (t.includes('SMTP Error') || t.includes('Error') || t.includes('error') || t.includes('failed') || t.includes('Failed') || t.includes('too large') || t.includes('exceeds') || t.includes('message size')) {
        errorText = t.slice(0, 1500); break;
      }
    }
    seconds = Math.round((Date.now() - start) / 1000);
    log('after_restart_send', { sentOk, errorText, seconds, url: page.url() });
  } catch (e) {
    log('after_restart_send', { sentOk: false, errorText: String(e), seconds: 0, url: page.url() });
  }
  log('final', { url: page.url(), text: (await visibleText()).slice(0, 2000) });
} else {
  await gotoCompose();
  await fillCompose();
  await page.waitForTimeout(2000);
  log('after_compose', { url: page.url(), text: (await visibleText()).slice(0, 1200) });

  await page.click('#rcmbtn112');
  let sentOk = false; let errorText = null; let seconds = 0;
  const start = Date.now();
  while (Date.now() - start < 30000) {
    await page.waitForTimeout(1000);
    const t = await visibleText();
    if (t.includes('Message sent successfully')) { sentOk = true; break; }
    if (t.includes('SMTP Error') || t.includes('Error') || t.includes('error') || t.includes('failed') || t.includes('Failed') || t.includes('too large') || t.includes('exceeds') || t.includes('message size')) {
      errorText = t.slice(0, 2000); break;
    }
  }
  seconds = Math.round((Date.now() - start) / 1000);
  log('after_send', { sentOk, errorText, seconds, url: page.url() });

  await page.waitForTimeout(6000);
  log('final', { url: page.url(), text: (await visibleText()).slice(0, 2000) });
}

await browser.close();
