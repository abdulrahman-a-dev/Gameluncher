// Test server for the mockup: serves this folder and answers /yt?q=... with YouTube search results. Mockup only.
// Run: node serve.js   then open http://localhost:4174
const http = require('http'), fs = require('fs'), path = require('path');
const types = { '.html': 'text/html; charset=utf-8', '.js': 'text/javascript', '.jpg': 'image/jpeg', '.png': 'image/png', '.mp4': 'video/mp4', '.woff2': 'font/woff2', '.ttf': 'font/ttf' };

async function search(q) {
  const page = await (await fetch('https://www.youtube.com/results?hl=en&search_query=' + encodeURIComponent(q), { headers: { 'Accept-Language': 'en' }, signal: AbortSignal.timeout(15000) })).text();
  const json = page.match(/var ytInitialData = (\{.*?\});<\/script>/s);
  if (!json) throw new Error('YouTube changed its page');
  const out = [];
  (function walk(o) {
    if (!o || typeof o != 'object') return;
    const v = o.videoRenderer;
    if (v?.videoId && v.lengthText) out.push({ id: v.videoId, title: v.title?.runs?.map(r => r.text).join('') || '', by: v.ownerText?.runs?.[0]?.text || '', len: v.lengthText.simpleText, views: v.shortViewCountText?.simpleText || '' });
    Object.values(o).forEach(walk);
  })(JSON.parse(json[1]));
  return out;
}

http.createServer(async (req, res) => {
  const url = new URL(req.url, 'http://x');
  if (url.pathname == '/yt') {
    try {
      const out = await search(url.searchParams.get('q') || '');
      res.writeHead(200, { 'Content-Type': 'application/json' }).end(JSON.stringify(out));
    } catch (e) { res.writeHead(502).end(e.message); }
    return;
  }
  const file = path.join(__dirname, decodeURIComponent(url.pathname == '/' ? '/index.html' : url.pathname));
  if (!file.startsWith(__dirname + path.sep)) return res.writeHead(403).end();
  fs.readFile(file, (err, data) => err ? res.writeHead(404).end() : res.writeHead(200, { 'Content-Type': types[path.extname(file)] || 'application/octet-stream' }).end(data));
}).listen(4174, '127.0.0.1', () => console.log('http://localhost:4174'));
