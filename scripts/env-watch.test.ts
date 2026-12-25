import assert from "node:assert/strict";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import test from "node:test";
import { reloadEnvFile, startEnvWatcher } from "./env-watch.js";

test("env watcher reloads config.env on change and stops cleanly", async () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "env-watch-"));
  const file = path.join(dir, "config.env");
  const key = "NIO_TEST_ENV_WATCH_KEY";
  delete process.env[key];
  fs.writeFileSync(file, `${key}=first\n`);
  const watcher = startEnvWatcher(file, 20);
  try {
    assert.equal(process.env[key], undefined);
    await new Promise((r) => setTimeout(r, 30));
    fs.writeFileSync(file, `${key}=second-value\n`);
    const deadline = Date.now() + 2000;
    while (process.env[key] !== "second-value" && Date.now() < deadline) {
      await new Promise((r) => setTimeout(r, 10));
    }
    assert.equal(process.env[key], "second-value");
  } finally {
    watcher.stop();
    delete process.env[key];
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test("reloadEnvFile applies config.env changes synchronously for quick-auth handoff", () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "env-reload-"));
  const file = path.join(dir, "config.env");
  const key = "NIO_TEST_ENV_RELOAD_KEY";
  delete process.env[key];
  try {
    fs.writeFileSync(file, `${key}=before\n`);
    assert.equal(process.env[key], undefined);
    fs.writeFileSync(file, `${key}=after-token\n`);
    reloadEnvFile(file);
    assert.equal(process.env[key], "after-token");
  } finally {
    delete process.env[key];
    fs.rmSync(dir, { recursive: true, force: true });
  }
});
