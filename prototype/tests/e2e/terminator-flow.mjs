// Headless browser flow for the test SSL terminator (Epic 3, ticket E3-02).
// Opens the webmail login page through the terminator and dumps what the browser sees:
// final URL, title, cookies (with flags), console messages and page errors.
import { createRequire } from 'module';
const require = createRequire(import.meta.url);
const { chromium } = require('playwright');

const base = 'https://terminator/';
const browser = await chromium.launch();
const context = await browser.newContext({ ignoreHTTPSErrors: true });
const page = await context.newPage();
const consoleMessages = [];
page.on('console', (msg) => consoleMessages.push({ type: msg.type(), text: msg.text() }));
page.on('pageerror', (err) => consoleMessages.push({ type: 'pageerror', text: String(err) }));
page.on('requestfailed', (req) =>
  consoleMessages.push({ type: 'requestfailed', text: `${req.method()} ${req.url()} ${req.failure()?.errorText}` }),
);

const response = await page.goto(base, { waitUntil: 'domcontentloaded' });
await page.waitForTimeout(3000);
const info = {
  finalUrl: page.url(),
  title: await page.title(),
  status: response?.status(),
  cookies: await context.cookies(),
  consoleMessages,
};
console.log(JSON.stringify(info, null, 2));
await browser.close();
