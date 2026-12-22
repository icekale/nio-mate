import { createCipheriv, createDecipheriv, randomBytes } from 'node:crypto';
import { existsSync, readFileSync, renameSync, rmSync, writeFileSync } from 'node:fs';
import type { BrowserContext } from 'playwright-core';
import type { SavedLogin, WebLogin } from '../../scripts/nio-session.js';

export type SiteState = Awaited<ReturnType<BrowserContext['storageState']>>;
export interface SiteLogin { login: WebLogin; state: SiteState }
export interface SavedAccount {
  login: SavedLogin;
  state: SiteState;
  checkedAt: number | null;
  rotatedAt: number | null;
  extendedAt: number | null;
  nextAt: number;
  result: 'initial' | 'rotated' | 'extended' | 'unchanged' | 'retry' | 'reauth';
}

// The encrypted session and key live on separate volumes. Never regenerate a lost key over existing data.
export class AccountStore {
  private readonly key: Buffer;
  constructor(private readonly file: string, keyFile: string) {
    if (!existsSync(keyFile) && !existsSync(file)) {
      writeFileSync(keyFile, randomBytes(32), { flag: 'wx', mode: 0o600 });
    }
    this.key = readFileSync(keyFile);
    if (this.key.length !== 32) throw new Error('无效的会话密钥');
  }

  read(): SavedAccount | null {
    if (!existsSync(this.file)) return null;
    const body = readFileSync(this.file);
    const cipher = createDecipheriv('aes-256-gcm', this.key, body.subarray(0, 12));
    cipher.setAuthTag(body.subarray(12, 28));
    const data = Buffer.concat([cipher.update(body.subarray(28)), cipher.final()]);
    return JSON.parse(data.toString('utf8'));
  }

  write(account: SavedAccount | null) {
    if (!account) {
      rmSync(this.file, { force: true });
      return;
    }
    const iv = randomBytes(12);
    const cipher = createCipheriv('aes-256-gcm', this.key, iv);
    const data = Buffer.concat([cipher.update(JSON.stringify(account)), cipher.final()]);
    const temp = this.file + '.tmp';
    writeFileSync(temp, Buffer.concat([iv, cipher.getAuthTag(), data]), { mode: 0o600, flush: true });
    renameSync(temp, this.file);
  }
}
