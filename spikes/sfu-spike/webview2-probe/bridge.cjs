// WebView2 probe bridge (throwaway). Node built-ins only.
// Serves ./web on 127.0.0.1:<port> and relays POST /offer to the SFU's TCP signalling port.
// The page never talks to the SFU directly.
//   node bridge.cjs [--port 8080] [--sig 38243] [--out <dir>]
'use strict';
const http = require('http');
const net = require('net');
const fs = require('fs');
const path = require('path');

const arg = (k, d) => { const i = process.argv.indexOf(k); return i > 0 ? process.argv[i + 1] : d; };
const PORT = Number(arg('--port', 8080));
const SIG = Number(arg('--sig', 38243));
const OUT = arg('--out', path.join(__dirname, 'out'));
const WEB = path.join(__dirname, 'web');
fs.mkdirSync(OUT, { recursive: true });
const logFile = path.join(OUT, 'bridge.log');

function log(line) {
  const l = `${new Date().toISOString()} ${line}`;
  console.log(l);
  fs.appendFileSync(logFile, l + '\n');
}

function relay(body) {
  return new Promise((resolve, reject) => {
    const s = net.connect(SIG, '127.0.0.1');
    let buf = '';
    s.setEncoding('utf8');
    s.on('connect', () => s.write(JSON.stringify(body) + '\n'));
    s.on('data', (d) => {
      buf += d;
      const i = buf.indexOf('\n');
      if (i >= 0) { s.destroy(); resolve(JSON.parse(buf.slice(0, i))); }
    });
    s.on('error', reject);
    s.on('close', () => { if (!buf.includes('\n')) reject(new Error('signalling closed without answer')); });
  });
}

function readBody(req) {
  return new Promise((resolve) => { let b = ''; req.on('data', (c) => (b += c)); req.on('end', () => resolve(b)); });
}

const types = { '.html': 'text/html; charset=utf-8', '.js': 'text/javascript; charset=utf-8' };

http.createServer(async (req, res) => {
  try {
    if (req.method === 'POST' && req.url === '/offer') {
      const body = JSON.parse(await readBody(req));
      const t0 = Date.now();
      fs.writeFileSync(path.join(OUT, `${body.name}-offer.sdp`), body.sdp);
      const answer = await relay({ role: body.role, name: body.name, sdp: body.sdp });
      fs.writeFileSync(path.join(OUT, `${body.name}-answer.sdp`), answer.sdp);
      log(`OFFER ${body.role} ${body.name} relayed, answer in ${Date.now() - t0}ms`);
      res.writeHead(200, { 'content-type': 'application/json' });
      return res.end(JSON.stringify(answer));
    }
    if (req.method === 'POST' && req.url === '/log') {
      const b = await readBody(req);
      log(`PAGE ${b}`);
      res.writeHead(204);
      return res.end();
    }
    const file = path.join(WEB, path.normalize(decodeURIComponent(req.url.split('?')[0])).replace(/^([\\/]\.\.)+/, ''));
    if (!file.startsWith(WEB) || !fs.existsSync(file) || fs.statSync(file).isDirectory()) {
      res.writeHead(404);
      return res.end('not found');
    }
    res.writeHead(200, { 'content-type': types[path.extname(file)] || 'application/octet-stream', 'cache-control': 'no-store' });
    fs.createReadStream(file).pipe(res);
  } catch (e) {
    log(`ERROR ${req.method} ${req.url}: ${e.message}`);
    res.writeHead(500);
    res.end(String(e.message));
  }
}).listen(PORT, '127.0.0.1', () => log(`BRIDGE http://127.0.0.1:${PORT}/  -> SFU signalling 127.0.0.1:${SIG}  out=${OUT}`));
