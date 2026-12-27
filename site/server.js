// Production entry: adapter-node's handler behind the security headers.
// Prerendered pages are served before SvelteKit's hooks run, so headers for
// every response have to be added here.
import { createServer } from 'node:http';
import { handler } from './build/handler.js';
import { extraType, port, securityHeaders } from './server/headers.js';

const host = process.env.HOST || '127.0.0.1';
const listenPort = port(process.env.PORT, 4310);
const headers = securityHeaders();

const server = createServer((req, res) => {
	for (const [name, value] of headers) res.setHeader(name, value);
	const type = extraType(req.url);
	if (type) res.setHeader('Content-Type', type);
	handler(req, res, () => {
		res.statusCode = 404;
		res.end('Not found');
	});
});

server.listen(listenPort, host, () => console.log(`assh.space on http://${host}:${listenPort}`));

for (const signal of ['SIGTERM', 'SIGINT']) {
	process.on(signal, () => server.close(() => process.exit(0)));
}
