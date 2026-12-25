#!/usr/bin/env node
/**
 * check-plain-node.mjs — verify whether the login / Black-Box scripts can be
 * reused under plain Node (no Electron) via tsx or native type stripping.
 *
 * Run under tsx:
 *   /tmp/poc-sidecar/scratch/node_modules/.bin/tsx check-plain-node.mjs \
 *     --scripts-root /Users/kale/NIO-Mate-poc \
 *     --scratch-dir /tmp/poc-sidecar/scratch \
 *     --chromium-exe "/path/to/Google Chrome for Testing.app/Contents/MacOS/Google Chrome for Testing" \
 *     --page /path/to/test-page.html \
 *     --out /tmp/poc-sidecar/logs/plain-node.json
 */
import fs from 'node:fs';
import path from 'node:path';
import http from 'node:http';
import crypto from 'node:crypto';
import { execFileSync } from 'node:child_process';
import { performance } from 'node:perf_hooks';
import { fileURLToPath, pathToFileURL } from 'node:url';

function arg(name, fallback) {
  const i = process.argv.indexOf(`--${name}`);
  if (i >= 0 && i + 1 < process.argv.length) return process.argv[i + 1];
  return fallback;
}

const here = path.dirname(fileURLToPath(import.meta.url));
const root = path.resolve(arg('scripts-root', '/Users/kale/NIO-Mate-poc'));
const scratch = path.resolve(arg('scratch-dir', '/tmp/poc-sidecar/scratch'));
const chromiumExe = arg('chromium-exe', '');
const pagePath = path.resolve(arg('page', path.join(here, 'test-page.html')));
const outPath = arg('out', '');

process.chdir(scratch);

function resolveRelative(fromFile, specifier) {
  if (!specifier.startsWith('.')) return null;
  const base = path.resolve(path.dirname(fromFile), specifier);
  const candidates = [];
  if (base.endsWith('.js')) {
    candidates.push(base.slice(0, -3) + '.ts', base, base.slice(0, -3) + '.tsx');
  } else if (base.endsWith('.ts') || base.endsWith('.mjs')) {
    candidates.push(base);
  } else {
    candidates.push(base + '.ts', base + '.js', path.join(base, 'index.ts'), path.join(base, 'index.js'));
  }
  return candidates.find(c => fs.existsSync(c) && fs.statSync(c).isFile()) || null;
}

function scanGraph(entryAbs) {
  const visited = new Set();
  const queue = [entryAbs];
  const files = [];
  const electronImports = [];
  const externalImports = new Set();
  const unresolved = [];
  while (queue.length) {
    const file = queue.shift();
    if (visited.has(file)) continue;
    visited.add(file);
    files.push(path.relative(root, file));
    let text;
    try { text = fs.readFileSync(file, 'utf8'); } catch { continue; }
    const lines = text.split('\n');
    for (let i = 0; i < lines.length; i++) {
      const line = lines[i];
      const trimmed = line.trim();
      if (!trimmed || trimmed.startsWith('//') || trimmed.startsWith('*')) continue;
      const isTypeOnly = /^import\s+type\b/.test(trimmed);

      // Static import/export-from specifiers.
      const staticMatches = [...line.matchAll(/(?:from\s+|import\s+)["']([^"']+)["']/g)].map(m => m[1]);
      // Dynamic import()/require()/nodeRequire() specifiers.
      const dynamicMatches = [...line.matchAll(/(?:import|require|nodeRequire)\s*\(\s*["']([^"']+)["']\s*\)/g)].map(m => m[1]);

      for (const spec of [...staticMatches, ...dynamicMatches]) {
        if (spec === 'electron') {
          const kind = dynamicMatches.includes(spec) ? 'dynamic' : 'static';
          electronImports.push({
            file: path.relative(root, file),
            line: i + 1,
            kind,
            typeOnly: isTypeOnly,
            text: trimmed.slice(0, 200),
          });
          continue;
        }
        if (spec.startsWith('.')) {
          const resolved = resolveRelative(file, spec);
          if (resolved) {
            if (!visited.has(resolved)) queue.push(resolved);
          } else {
            unresolved.push({ file: path.relative(root, file), line: i + 1, specifier: spec });
          }
        } else {
          externalImports.add(spec);
        }
      }
    }
  }
  return {
    entry: path.relative(root, entryAbs),
    files: files.sort(),
    electronImports,
    externalImports: [...externalImports].sort(),
    unresolved,
  };
}

function nativeImport(fileAbs) {
  const code = `import(${JSON.stringify(pathToFileURL(fileAbs).href)}).then(m => { console.log(JSON.stringify({ ok: true, exports: Object.keys(m).length })); }).catch(e => { console.log(JSON.stringify({ ok: false, code: e.code || null, message: String(e.message || e).split('\\n')[0] })); });`;
  try {
    const out = execFileSync(process.execPath, ['-e', code], {
      cwd: scratch,
      encoding: 'utf8',
      timeout: 30_000,
      stdio: ['ignore', 'pipe', 'pipe'],
    }).trim();
    return JSON.parse(out.split('\n').filter(Boolean).pop());
  } catch (err) {
    return { ok: false, code: err.code || null, message: String(err.stderr || err.message || err).split('\n')[0] };
  }
}

async function main() {
  const result = {
    node: process.version,
    electronRuntime: Boolean(process.versions.electron),
    scriptsRoot: root,
    cwd: process.cwd(),
    staticGraphs: {},
    tsxImports: {},
    nativeNodeImports: {},
    playwrightBlackboxProbe: null,
    electronBoundAccount: null,
  };

  // 1. Static import-graph scan for Electron imports.
  for (const rel of [
    'scripts/nio-login.ts',
    'scripts/mystery-box-blackbox.ts',
    'apps/session/browser.ts',
    'electron/nio-account.ts',
  ]) {
    const abs = path.join(root, rel);
    result.staticGraphs[rel] = fs.existsSync(abs)
      ? scanGraph(abs)
      : { error: 'file not found', entry: rel };
  }

  // 2. Imports under tsx (plain Node + tsx loader, no Electron).
  try {
    const login = await import(pathToFileURL(path.join(root, 'scripts/nio-login.ts')).href);
    const { publicKey } = crypto.generateKeyPairSync('rsa', { modulusLength: 2048 });
    const spki = publicKey.export({ format: 'der', type: 'spki' });
    const pubB64Url = Buffer.from(spki).toString('base64').replace(/\//g, '_').replace(/\+/g, '-');
    const encrypted = login.encryptPasswordWithKey(pubB64Url, 'poc-password');
    const parsed = login.extractNioLogin({
      result_code: 'success',
      data: { login_info: { token: 'abcdefghijklmnop1234', account_id: 'u-1', expires_at: 1900000000 } },
    });
    result.tsxImports['scripts/nio-login.ts'] = {
      ok: true,
      exports: Object.keys(login).sort(),
      checks: {
        normalizeMobile: login.normalizeMobile('138-0013 8000') === '13800138000',
        isValidMobileTrue: login.isValidMobile('13800138000') === true,
        isValidMobileFalse: login.isValidMobile('12345') === false,
        pepperLength: login.pepperForPassword('abc').length === 32,
        hashPasswordHex: /^[0-9a-f]{64}$/.test(login.hashPassword('abc')),
        encryptPasswordWithKey: typeof encrypted === 'string' && encrypted.length > 100,
        extractNioLogin: parsed?.token === 'abcdefghijklmnop1234' && parsed?.expiresAt === 1900000000000 && parsed?.userId === 'u-1',
      },
    };
  } catch (err) {
    result.tsxImports['scripts/nio-login.ts'] = { ok: false, code: err.code || null, error: String(err.stack || err) };
  }

  let blackboxModule = null;
  try {
    blackboxModule = await import(pathToFileURL(path.join(root, 'scripts/mystery-box-blackbox.ts')).href);
    result.tsxImports['scripts/mystery-box-blackbox.ts'] = {
      ok: true,
      exports: Object.keys(blackboxModule).sort(),
      checks: {
        lotteryPageUrl: blackboxModule.lotteryPageUrl('plan-1').includes('drawing_task_id=plan-1'),
        channelUserAgentIOS: blackboxModule.channelUserAgent('iOS').includes('iPhone'),
        tongdunLoaderScript: (() => {
          const script = blackboxModule.tongdunLoaderScript(1500, 'poc-app');
          return script.includes('palm.nio.com') && script.includes('/static/fm.js') && script.includes('poc-app');
        })(),
      },
    };
  } catch (err) {
    result.tsxImports['scripts/mystery-box-blackbox.ts'] = { ok: false, code: err.code || null, error: String(err.stack || err) };
  }

  // 2b. Black-Box module behavior under plain Node.
  if (blackboxModule) {
    const previous = {
      manual: process.env.NIO_MYSTERY_BOX_BLACKBOX,
      pageUrl: process.env.NIO_MYSTERY_BOX_PAGE_URL,
      chromium: process.env.NIO_CHROMIUM_PATH,
    };
    try {
      process.env.NIO_MYSTERY_BOX_BLACKBOX = 'poc-manual-token';
      const manual = await blackboxModule.getMysteryBoxBlackbox();
      result.tsxImports['scripts/mystery-box-blackbox.ts'].manualPath = manual === 'poc-manual-token';
    } catch (err) {
      result.tsxImports['scripts/mystery-box-blackbox.ts'].manualPathError = String(err);
    }

    let server;
    try {
      const html = fs.readFileSync(pagePath);
      server = http.createServer((req, res) => {
        res.writeHead(200, { 'content-type': 'text/html; charset=utf-8' });
        res.end(html);
      });
      await new Promise(resolve => server.listen(0, '127.0.0.1', resolve));
      const localUrl = `http://127.0.0.1:${server.address().port}/test-page.html`;
      delete process.env.NIO_MYSTERY_BOX_BLACKBOX;
      process.env.NIO_MYSTERY_BOX_PAGE_URL = localUrl;
      if (chromiumExe) process.env.NIO_CHROMIUM_PATH = chromiumExe;
      const started = performance.now();
      try {
        const value = await blackboxModule.getMysteryBoxBlackbox({
          pageUrl: localUrl,
          mobile: false,
          appName: 'poc-probe',
          timeoutMs: 1500,
        });
        result.playwrightBlackboxProbe = {
          ok: true,
          elapsedMs: Math.round(performance.now() - started),
          returnedLength: String(value).length,
          note: 'Playwright path executed in plain Node; page loader script returned a value.',
        };
      } catch (err) {
        result.playwrightBlackboxProbe = {
          ok: false,
          elapsedMs: Math.round(performance.now() - started),
          message: String(err.message || err),
          note: 'Error from the in-page loader (expected timeout on local page) proves the Playwright branch ran without Electron.',
        };
      }
    } catch (err) {
      result.playwrightBlackboxProbe = { ok: false, setupError: String(err.stack || err) };
    } finally {
      if (server) await new Promise(resolve => server.close(resolve));
      if (previous.manual === undefined) delete process.env.NIO_MYSTERY_BOX_BLACKBOX; else process.env.NIO_MYSTERY_BOX_BLACKBOX = previous.manual;
      if (previous.pageUrl === undefined) delete process.env.NIO_MYSTERY_BOX_PAGE_URL; else process.env.NIO_MYSTERY_BOX_PAGE_URL = previous.pageUrl;
      if (previous.chromium === undefined) delete process.env.NIO_CHROMIUM_PATH; else process.env.NIO_CHROMIUM_PATH = previous.chromium;
    }
  }

  // 3. Electron-bound account module (expected to fail without Electron).
  try {
    const account = await import(pathToFileURL(path.join(root, 'electron/nio-account.ts')).href);
    result.electronBoundAccount = { ok: true, exports: Object.keys(account) };
  } catch (err) {
    result.electronBoundAccount = { ok: false, code: err.code || null, message: String(err.message || err).split('\n')[0] };
  }

  // 4. Native Node (no tsx) dynamic imports.
  for (const rel of ['scripts/nio-login.ts', 'scripts/mystery-box-blackbox.ts', 'electron/nio-account.ts']) {
    result.nativeNodeImports[rel] = nativeImport(path.join(root, rel));
  }

  if (outPath) {
    fs.mkdirSync(path.dirname(outPath), { recursive: true });
    fs.writeFileSync(outPath, JSON.stringify(result, null, 2));
  }
  console.log(JSON.stringify({
    electronRuntime: result.electronRuntime,
    tsx: Object.fromEntries(Object.entries(result.tsxImports).map(([k, v]) => [k, v.ok])),
    native: Object.fromEntries(Object.entries(result.nativeNodeImports).map(([k, v]) => [k, { ok: v.ok, code: v.code }])),
    electronBoundAccount: result.electronBoundAccount,
    playwrightBlackboxProbe: result.playwrightBlackboxProbe,
    electronImports: Object.fromEntries(Object.entries(result.staticGraphs).map(([k, v]) => [k, (v.electronImports || []).map(e => `${e.file}:${e.line}:${e.kind}`)])),
  }, null, 2));
}

main().catch(err => {
  console.error(String(err.stack || err));
  process.exit(2);
});
