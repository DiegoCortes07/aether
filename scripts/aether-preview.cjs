// Design preview for AETHER's sky: serves scripts/aether-preview.html on http://localhost:8123 with ui/aether-render.js.
// Dev tool only (the page is not bundled with the app). Query: ?style=poster|dither|real|neon &state=<entity state> &bare=1
const http = require('http'), fs = require('fs'), path = require('path');
const ui = path.resolve(__dirname, '..', 'ui');
const page = path.join(__dirname, 'aether-preview.html');
const types = { '.html': 'text/html; charset=utf-8', '.js': 'text/javascript; charset=utf-8', '.css': 'text/css' };
http.createServer((req, res) => {
  const name = decodeURIComponent(req.url.split('?')[0]).replace(/^\/+/, '');
  const file = name === '' ? page : path.resolve(ui, name);
  if (file !== page && (!file.startsWith(ui + path.sep) || !fs.existsSync(file) || !fs.statSync(file).isFile())) { res.writeHead(404); return res.end('not found'); }
  res.writeHead(200, { 'content-type': types[path.extname(file)] || 'application/octet-stream', 'cache-control': 'no-store' });
  fs.createReadStream(file).pipe(res);
}).listen(8123, '127.0.0.1', () => console.log('http://localhost:8123'));
