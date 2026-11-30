// Loopback-only test origin and protocol fixtures; never used by the application.
import { spawnSync } from "node:child_process";
import { readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import https from "node:https";
import http from "node:http";
import net from "node:net";
const dir = process.argv[2];
if (!dir) throw new Error("fixture directory required");
const config = join(dir, "openssl.cnf");
writeFileSync(config, "[req]\ndistinguished_name=dn\nx509_extensions=ext\nprompt=no\n[dn]\nCN=localhost\n[ext]\nsubjectAltName=DNS:localhost\nbasicConstraints=critical,CA:TRUE\nkeyUsage=critical,digitalSignature,keyEncipherment,keyCertSign\n");
const key = join(dir, "key.pem"), cert = join(dir, "cert.pem");
const generated = spawnSync("/usr/bin/openssl", ["req", "-x509", "-newkey", "rsa:2048", "-nodes", "-days", "1", "-config", config, "-keyout", key, "-out", cert], { timeout: 10000, encoding: "utf8" });
if (generated.status !== 0) throw new Error("fixture certificate generation failed: " + generated.stderr);
const listen = server => new Promise((resolve, reject) => {
  server.once("error", reject);
  server.listen(0, "127.0.0.1", () => resolve(server.address().port));
});
const origin = https.createServer({ key: readFileSync(key), cert: readFileSync(cert) }, (req, res) => {
  if (req.url !== "/trace") { res.writeHead(404); res.end(); return; }
  res.writeHead(200, { "Content-Type": "text/plain" });
  res.end("ip=192.0.2.44\nloc=US\n");
});
const originPort = await listen(origin);
function relay(client, initial, ready) {
  const upstream = net.connect(originPort, "127.0.0.1");
  upstream.once("connect", () => { ready(); if (initial.length) upstream.write(initial); client.pipe(upstream); upstream.pipe(client); client.resume(); });
  upstream.on("error", () => client.destroy());
  client.on("error", () => upstream.destroy());
  client.on("close", () => upstream.destroy());
}
const httpProxy = http.createServer((_req, res) => { res.writeHead(405); res.end(); });
httpProxy.on("connect", (req, client, head) => {
  if (req.url !== "localhost:" + originPort) { client.end("HTTP/1.1 403 Forbidden\r\n\r\n"); return; }
  client.pause();
  relay(client, head, () => client.write("HTTP/1.1 200 Connection Established\r\n\r\n"));
});
const httpPort = await listen(httpProxy);
const socksProxy = net.createServer(client => {
  let pending = Buffer.alloc(0), stage = 0;
  client.on("error", () => client.destroy());
  function data(chunk) {
    pending = Buffer.concat([pending, chunk]);
    if (stage === 0) {
      if (pending.length < 2 || pending.length < 2 + pending[1]) return;
      if (pending[0] !== 5 || !pending.subarray(2, 2 + pending[1]).includes(0)) { client.destroy(); return; }
      pending = pending.subarray(2 + pending[1]); stage = 1; client.write(Buffer.from([5, 0]));
    }
    if (stage !== 1 || pending.length < 5) return;
    if (pending[0] !== 5 || pending[1] !== 1 || pending[3] !== 3) { client.destroy(); return; }
    const length = pending[4], end = 5 + length;
    if (pending.length < end + 2) return;
    if (pending.subarray(5, end).toString() !== "localhost" || pending.readUInt16BE(end) !== originPort) { client.destroy(); return; }
    client.removeListener("data", data); client.pause(); stage = 2;
    relay(client, pending.subarray(end + 2), () => client.write(Buffer.from([5, 0, 0, 1, 127, 0, 0, 1, 0, 0])));
  }
  client.on("data", data);
});
const socksPort = await listen(socksProxy);
console.log(JSON.stringify({origin: originPort, http: httpPort, socks: socksPort}));
