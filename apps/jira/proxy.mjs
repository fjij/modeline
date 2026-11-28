#!/usr/bin/env node
// A local proxy for the Jira app. Jira Cloud's REST API sends no CORS headers for a page on localhost, so the
// page calls this instead: it forwards REST calls to your Jira site and adds your API token. It forwards the
// platform API, and the parts of Jira Software's that sprints need.
//
// It holds your token, so it only listens on 127.0.0.1 and only answers the app's own page (by Origin).
// Needs Node 18 or later, and nothing else. See README.md.

import http from 'node:http';

const site = (process.env.JIRA_SITE || '').replace(/\/+$/, '');
const email = process.env.JIRA_EMAIL || '';
const token = process.env.JIRA_API_TOKEN || '';
const port = Number(process.env.JIRA_PROXY_PORT || 8084);
const origins = (process.env.JIRA_PROXY_ORIGINS || 'http://127.0.0.1:8083,http://localhost:8083').split(',').map((o) => o.trim());

if (!site || !email || !token) {
  console.error('Set JIRA_SITE (like https://your-site.atlassian.net), JIRA_EMAIL and JIRA_API_TOKEN.');
  process.exit(1);
}

const auth = 'Basic ' + Buffer.from(`${email}:${token}`).toString('base64');
const hosts = [`127.0.0.1:${port}`, `localhost:${port}`];
// The paths the app calls: issues, searches and the like, a board's sprints, and moving issues between sprints.
const paths = ['/rest/api/3/', '/rest/agile/1.0/board/', '/rest/agile/1.0/sprint/', '/rest/agile/1.0/backlog/issue'];

const server = http.createServer(async (req, res) => {
  const origin = req.headers.origin;
  const allowed = origins.includes(origin);
  const cors = allowed
    ? {
        'access-control-allow-origin': origin,
        'access-control-allow-methods': 'GET, POST, PUT, DELETE',
        'access-control-allow-headers': 'content-type, accept',
        'access-control-max-age': '600',
        vary: 'Origin',
      }
    : {};
  const answer = (status, type, body) => {
    res.writeHead(status, { ...cors, ...(type ? { 'content-type': type } : {}) });
    res.end(body);
  };
  // Jira reports errors this way, so the app shows these like any other.
  const refuse = (status, message) => answer(status, 'application/json', JSON.stringify({ errorMessages: [message] }));

  // Another site's page, or a name that only resolves here, gets nothing.
  if (!allowed || !hosts.includes(req.headers.host)) return refuse(403, 'The proxy only answers the Jira app.');
  if (req.method === 'OPTIONS') return answer(204);
  // The path is checked as the site will read it: resolved, so `..` and its encodings can't climb out.
  let path;
  try {
    const url = new URL(req.url, 'http://proxy.invalid');
    path = url.pathname + url.search;
  } catch {
    return refuse(400, 'The proxy could not read that address.');
  }
  const decoded = decodeURIComponent(path.split('?')[0].replace(/%(?![0-9a-f]{2})/gi, '%25'));
  if (!paths.some((allowed) => path.startsWith(allowed)) || decoded.includes('..')) return refuse(404, 'The proxy only forwards what the Jira app calls.');

  try {
    // A client that goes away mid-request ends the read with an error, which mustn't end the proxy.
    const chunks = [];
    for await (const chunk of req) chunks.push(chunk);
    const body = Buffer.concat(chunks);
    const upstream = await fetch(site + path, {
      method: req.method,
      headers: { authorization: auth, accept: 'application/json', ...(body.length ? { 'content-type': 'application/json' } : {}) },
      body: body.length ? body : undefined,
    });
    console.log(`${req.method} ${req.url.split('?')[0]} ${upstream.status}`);
    answer(upstream.status, upstream.headers.get('content-type') || 'application/json', Buffer.from(await upstream.arrayBuffer()));
  } catch (e) {
    if (!res.headersSent && !res.destroyed) refuse(502, `The proxy can't reach ${site}: ${e.message}`);
  }
});

server.listen(port, '127.0.0.1', () => console.log(`Forwarding http://127.0.0.1:${port}/rest/ to ${site} for ${origins.join(', ')}`));
