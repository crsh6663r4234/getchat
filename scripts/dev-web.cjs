// Serves the Muhabbet client (crates/desktop/ui) in a browser and proxies the
// server routes to a running Muhabbet server, so the page origin is the server.
//   node scripts/dev-web.cjs <port> <serverBase>
//   node scripts/dev-web.cjs 5173 http://127.0.0.1:38241
// Node built-ins only. For local development, not for production.
const http = require('node:http');
const https = require('node:https');
const net = require('node:net');
const tls = require('node:tls');
const fs = require('node:fs');
const path = require('node:path');

const port = Number(process.argv[2] || 5173);
const upstream = new URL(process.argv[3] || 'http://127.0.0.1:38241');
const secure = upstream.protocol === 'https:';
const upstreamPort = Number(upstream.port || (secure ? 443 : 80));
const ui = path.resolve(__dirname, '../crates/desktop/ui');
const PROXIED = /^\/(?:api(?:\/|$)|uploads\/|ws(?:\?|$)|health(?:\?|$))/;
const TYPES = { '.html': 'text/html; charset=utf-8', '.js': 'text/javascript; charset=utf-8', '.css': 'text/css; charset=utf-8',
  '.svg': 'image/svg+xml', '.png': 'image/png', '.ico': 'image/x-icon', '.json': 'application/json', '.woff2': 'font/woff2' };

function forwardHeaders(req) {
  const headers = { ...req.headers, host: upstream.host };
  const peer = req.socket.remoteAddress || '';
  headers['x-forwarded-for'] = headers['x-forwarded-for'] ? `${headers['x-forwarded-for']}, ${peer}` : peer;
  return headers;
}

function proxy(req, res) {
  const out = (secure ? https : http).request({
    host: upstream.hostname, port: upstreamPort, method: req.method, path: req.url, headers: forwardHeaders(req),
  }, (answer) => { res.writeHead(answer.statusCode, answer.headers); answer.pipe(res); });
  out.on('error', (err) => {
    if (!res.headersSent) res.writeHead(502, { 'Content-Type': 'application/json; charset=utf-8' });
    res.end(JSON.stringify({ error: 'Sunucuya ulaşılamadı.' }));
    console.warn('proxy error', req.method, req.url, err.message);
  });
  req.pipe(out);
}

function serveFile(req, res) {
  let rel;
  try { rel = decodeURIComponent(new URL(req.url, 'http://x').pathname); } catch { res.writeHead(400).end(); return; }
  if (rel === '/') rel = '/index.html';
  const file = path.resolve(ui, '.' + rel);
  if (!file.startsWith(ui + path.sep)) { res.writeHead(403).end(); return; }
  fs.readFile(file, (err, data) => {
    if (err) { res.writeHead(404, { 'Content-Type': 'text/plain; charset=utf-8' }).end('Bulunamadı.'); return; }
    res.writeHead(200, { 'Content-Type': TYPES[path.extname(file)] || 'application/octet-stream', 'Cache-Control': 'no-store' });
    res.end(data);
  });
}

const server = http.createServer((req, res) => (PROXIED.test(req.url) ? proxy(req, res) : serveFile(req, res)));

// WebSocket: the upgrade request is replayed to the server and both sockets are piped.
server.on('upgrade', (req, socket, head) => {
  if (!PROXIED.test(req.url)) { socket.destroy(); return; }
  const connectOpts = { host: upstream.hostname, port: upstreamPort, servername: upstream.hostname };
  const target = secure ? tls.connect(connectOpts) : net.connect(connectOpts);
  target.on(secure ? 'secureConnect' : 'connect', () => {
    const headers = forwardHeaders(req);
    let raw = `${req.method} ${req.url} HTTP/1.1\r\n`;
    for (const [k, v] of Object.entries(headers)) for (const value of [].concat(v)) raw += `${k}: ${value}\r\n`;
    target.write(raw + '\r\n');
    if (head?.length) target.write(head);
    target.pipe(socket); socket.pipe(target);
  });
  const end = () => { socket.destroy(); target.destroy(); };
  target.on('error', end); socket.on('error', end);
  target.on('close', end); socket.on('close', end);
});

server.listen(port, '127.0.0.1', () => console.log(`Muhabbet: http://127.0.0.1:${port}  (sunucu: ${upstream.origin})`));
