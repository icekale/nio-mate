import assert from "node:assert/strict";
import fs from "node:fs";
import http from "node:http";
import os from "node:os";
import path from "node:path";
import test from "node:test";
import { readBodyLimited, BodyTooLarge } from "./http-body";

test("普通请求体按原样读出", async () => {
  const server = http.createServer((req, res) => {
    void readBodyLimited(req, 1024).then((body) => {
      res.writeHead(200);
      res.end(body);
    });
  });
  await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
  const address = server.address();
  assert(address && typeof address === "object");
  try {
    const res = await fetch(`http://127.0.0.1:${address.port}/`, { method: "POST", body: "hello" });
    assert.equal(res.status, 200);
    assert.equal(await res.text(), "hello");
  } finally {
    await new Promise<void>((resolve, reject) => server.close((e) => (e ? reject(e) : resolve())));
  }
});

test("超过上限的请求体抛出 BodyTooLarge，而不是无限累积", async () => {
  const server = http.createServer((req, res) => {
    void readBodyLimited(req, 1024).then(
      () => {
        res.writeHead(200);
        res.end("ok");
      },
      (err) => {
        res.writeHead(err instanceof BodyTooLarge ? 413 : 500);
        res.end(err instanceof BodyTooLarge ? "too_large" : "error");
      },
    );
  });
  await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
  const address = server.address();
  assert(address && typeof address === "object");
  try {
    const res = await fetch(`http://127.0.0.1:${address.port}/`, {
      method: "POST",
      body: "x".repeat(4096),
    });
    assert.equal(res.status, 413);
  } finally {
    await new Promise<void>((resolve, reject) => server.close((e) => (e ? reject(e) : resolve())));
  }
});

test("声明超大 Content-Length 时直接拒绝，不读请求体", async () => {
  const server = http.createServer((req, res) => {
    void readBodyLimited(req, 1024).then(
      () => {
        res.writeHead(200);
        res.end("ok");
      },
      (err) => {
        res.writeHead(err instanceof BodyTooLarge ? 413 : 500);
        res.end("done");
      },
    );
  });
  await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
  const address = server.address();
  assert(address && typeof address === "object");
  try {
    const result = await new Promise<number>((resolve, reject) => {
      const req = http.request(
        {
          host: "127.0.0.1",
          port: address.port,
          path: "/",
          method: "PUT",
          headers: { "Content-Length": 50_000 },
        },
        (res) => {
          res.resume();
          res.on("end", () => resolve(res.statusCode ?? 0));
        },
      );
      req.on("error", (err) => {
        // 服务器提前拒绝后可能重置连接，此时仍应视为已拒绝
        if ((err as NodeJS.ErrnoException).code === "ECONNRESET") resolve(413);
        else reject(err);
      });
      req.write("x".repeat(1024));
      setTimeout(() => req.end(), 50);
    });
    assert.equal(result, 413);
  } finally {
    await new Promise<void>((resolve, reject) => server.close((e) => (e ? reject(e) : resolve())));
  }
});

test("配置接口拒绝超大请求体", async () => {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), "nio-config-test-"));
  const envFile = path.join(root, "config.env");
  fs.writeFileSync(envFile, "NIO_VEHICLE_POLL_DAY_SEC=1800\n", "utf8");
  process.env.NIO_ENV_FILE = envFile;

  const { handleConfigRequest } = await import("./env-config-api");
  const server = http.createServer((req, res) => {
    const pathname = new URL(req.url ?? "/", "http://127.0.0.1").pathname;
    void handleConfigRequest(req, res, pathname, req.method ?? "GET");
  });
  await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
  const address = server.address();
  assert(address && typeof address === "object");
  const base = `http://127.0.0.1:${address.port}`;
  try {
    const res = await fetch(`${base}/config/vehicle`, {
      method: "PUT",
      headers: { "Content-Type": "application/json", Origin: base },
      body: JSON.stringify({ NIO_VEHICLE_API_URL: "x".repeat(2 * 1024 * 1024) }),
    });
    assert.equal(res.status, 413);
    assert.equal(fs.readFileSync(envFile, "utf8"), "NIO_VEHICLE_POLL_DAY_SEC=1800\n");
  } finally {
    await new Promise<void>((resolve, reject) => server.close((e) => (e ? reject(e) : resolve())));
    fs.rmSync(root, { recursive: true, force: true });
    delete process.env.NIO_ENV_FILE;
  }
});

test("卡片布局接口拒绝超大请求体", async () => {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), "nio-layout-test-"));
  const layoutFile = path.join(root, "card-layout.json");
  const { handleCardLayoutRequest } = await import("./card-layout-api");
  const server = http.createServer((req, res) => {
    void handleCardLayoutRequest(req, res, req.method ?? "GET", layoutFile);
  });
  await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
  const address = server.address();
  assert(address && typeof address === "object");
  try {
    const res = await fetch(`http://127.0.0.1:${address.port}/api/card-layout`, {
      method: "PUT",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ order: "x".repeat(2 * 1024 * 1024) }),
    });
    assert.equal(res.status, 413);
    assert.equal(fs.existsSync(layoutFile), false);
  } finally {
    await new Promise<void>((resolve, reject) => server.close((e) => (e ? reject(e) : resolve())));
    fs.rmSync(root, { recursive: true, force: true });
  }
});
