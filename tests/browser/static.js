// Serves a built app's folder on 127.0.0.1, for tests. Usage: node static.js <folder> <port> [path]
// With a path like /modeline, the folder is served under it, the way GitHub Pages serves a repo's site.
const http = require('node:http'), fs = require('node:fs'), path = require('node:path');
const [root, port, under = ''] = [path.resolve(process.argv[2]), Number(process.argv[3]), process.argv[4]];
const types = { '.html': 'text/html', '.js': 'text/javascript', '.wasm': 'application/wasm', '.css': 'text/css', '.png': 'image/png', '.svg': 'image/svg+xml', '.webmanifest': 'application/manifest+json' };
http.createServer((req, res) => {
  const asked = new URL(req.url, 'http://x').pathname;
  const file = path.join(root, path.normalize(asked.slice(under.length) + (asked.endsWith('/') ? 'index.html' : '')));
  if (!asked.startsWith(under + '/') || !file.startsWith(root) || !fs.existsSync(file) || fs.statSync(file).isDirectory()) { res.writeHead(404); return res.end(); }
  res.writeHead(200, { 'content-type': types[path.extname(file)] || 'application/octet-stream', 'cache-control': 'no-store' });
  fs.createReadStream(file).pipe(res);
}).listen(port, '127.0.0.1', () => console.log('serving ' + root + ' on ' + port));
